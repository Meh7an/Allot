//! Decides from a shell command line whether it is heavy and which lease class it needs.
//!
//! The line is split into simple commands the way bash or PowerShell would, approximately:
//! quotes and escapes are honored, and `&& || ; | &`, newlines, parentheses, braces, `$(`
//! and bash backticks all separate commands. Each simple command is unwrapped (`sudo`,
//! `time`, `env`, `npx`, `uv run`, `allot guard --lease N --`, ...), nested shells (`bash -c`,
//! `cmd /c`, `pwsh -Command`) are classified recursively, and the result is matched against the
//! configured rules.
//!
//! A bash heredoc body is text, not commands, unless its pipeline names a shell, which may run
//! it. Bash itself runs the `$(...)` and backticks in a body whose delimiter is not quoted.
//! Strings are text too, PowerShell here-strings included, but the `$(...)` in a double-quoted
//! one, and bash backticks, are commands.

use std::collections::HashSet;

pub use allot_shared::explain::Shell;
use allot_shared::{
    config::{ClassifierConfig, HeavyRule},
    types::{JobClass, LeaseId},
};

const PROGRAM_EXTENSIONS: [&str; 6] = [".exe", ".cmd", ".bat", ".com", ".ps1", ".sh"];
const PACKAGE_MANAGERS: [&str; 4] = ["npm", "pnpm", "yarn", "bun"];
const SCRIPT_RUNNERS: [&str; 4] = ["uv", "poetry", "pipenv", "pdm"];
/// Programs that run the script they read from stdin.
pub(crate) const SHELLS: [&str; 7] = ["bash", "sh", "zsh", "dash", "powershell", "pwsh", "cmd"];

// Nested shells deeper than this are not looked into; real commands never get close.
const MAX_NESTING: usize = 4;

/// The verdict for a command line.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Classification {
    /// Needs no lease.
    Light,
    /// Needs a lease of `class`.
    Heavy {
        /// Combined class of every heavy part: one class stays itself, CPU plus GPU is mixed.
        class: JobClass,
        /// The rule the first heavy part matched.
        matched_rule: HeavyRule,
        /// The first heavy simple command, words joined by spaces.
        command: String,
    },
}

/// How the rules treat one simple command.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CommandMatch {
    /// The rule at `rule_index` of the configured list matches, so it needs a lease.
    Heavy {
        /// Position of the first matching rule, from 0.
        rule_index: usize,
    },
    /// A rule matches, but `flag` is a light flag, so the command only prints and exits.
    PrintOnly {
        /// The first light flag among its arguments.
        flag: String,
    },
    /// No rule matches.
    NotHeavy,
}

/// One simple command of a line and how the rules treat it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimpleCommand {
    /// Its words joined by spaces, wrappers such as `sudo` included.
    pub command: String,
    /// How the rules treat it.
    pub matched: CommandMatch,
    /// The lease it runs under when it runs through `allot guard --lease N`.
    pub guard: Option<LeaseId>,
}

/// Classifies command lines against the rules of a [`ClassifierConfig`].
#[derive(Debug, Clone)]
pub struct Classifier {
    rules: Vec<CompiledRule>,
    light_flags: Vec<String>,
}

#[derive(Debug, Clone)]
struct CompiledRule {
    program: String,
    args: Vec<String>,
    rule: HeavyRule,
}

enum Unwrapped<'a> {
    Command(&'a [String]),
    Nested(String, Shell),
    Empty,
}

/// A simple command unwrapped, and the lease of the `allot guard` it runs through, if any.
struct Unwrapping<'a> {
    unwrapped: Unwrapped<'a>,
    guard: Option<LeaseId>,
}

/// How a line is run, which the lines nested in it start from.
#[derive(Debug, Clone, Copy)]
struct Scope {
    shell: Shell,
    depth: usize,
    guard: Option<LeaseId>,
    /// Whether what the line prints may be run by a shell, as in `bash -c "$(cat <<EOF ...)"`.
    feeds_shell: bool,
}

/// One simple command as [`split_commands`] finds it.
#[derive(Debug)]
struct SplitCommand {
    /// Its words with quotes removed.
    words: Vec<String>,
    /// The pipeline of the line it belongs to; everything in `(...)` or `{...}` shares one.
    pipeline: usize,
    /// The scripts of the command substitutions in its strings.
    substitutions: Vec<String>,
    heredocs: Vec<Heredoc>,
}

#[derive(Debug)]
struct Heredoc {
    body: String,
    /// Whether bash runs the command substitutions in the body, as the delimiter is unquoted.
    expands: bool,
}

/// A heredoc whose `<<` was read and whose body starts after the current line.
#[derive(Debug)]
struct PendingHeredoc {
    delimiter: Vec<char>,
    quoted: bool,
    /// `<<-`: tabs before the closing delimiter are ignored.
    strip_tabs: bool,
}

impl Classifier {
    /// Prepares the rules of `config` for matching.
    pub fn new(config: &ClassifierConfig) -> Self {
        let rules = config
            .rules
            .iter()
            .map(|rule| CompiledRule {
                program: rule.program.to_lowercase(),
                args: rule.args.iter().map(|arg| arg.to_lowercase()).collect(),
                rule: rule.clone(),
            })
            .collect();
        Self {
            rules,
            light_flags: config.light_flags.clone(),
        }
    }

    /// Classifies `line` as written for `shell`.
    pub fn classify(&self, line: &str, shell: Shell) -> Classification {
        self.classify_commands(&self.explain(line, shell))
    }

    /// Classifies a line from its simple `commands`, as [`Self::explain`] lists them; leaving
    /// some out classifies the rest.
    pub fn classify_commands(&self, commands: &[SimpleCommand]) -> Classification {
        let mut heavy = commands.iter().filter_map(|simple| match simple.matched {
            CommandMatch::Heavy { rule_index } => Some((&self.rules[rule_index].rule, simple)),
            _ => None,
        });
        let Some((first, first_command)) = heavy.next() else {
            return Classification::Light;
        };
        let class = heavy.map(|(rule, _)| rule.class).fold(first.class, combine);
        Classification::Heavy {
            class,
            matched_rule: first.clone(),
            command: first_command.command.clone(),
        }
    }

    /// Every simple command of `line` as written for `shell`, in order, with the commands of
    /// nested shells in place of the shell, and how the rules treat each.
    pub fn explain(&self, line: &str, shell: Shell) -> Vec<SimpleCommand> {
        let mut commands = Vec::new();
        let scope = Scope {
            shell,
            depth: 0,
            guard: None,
            feeds_shell: false,
        };
        self.collect(line, scope, &mut commands);
        commands
    }

    fn collect(&self, line: &str, scope: Scope, commands: &mut Vec<SimpleCommand>) {
        if scope.depth > MAX_NESTING {
            return;
        }
        let split = split_commands(line, scope.shell);
        let shell_pipelines = shell_pipelines(&split);
        // What the outer shell runs is outside the `allot guard` of the command it is part of.
        let nested = Scope {
            depth: scope.depth + 1,
            ..scope
        };
        for part in &split {
            let unwrapping = unwrap(&part.words);
            let guard = unwrapping.guard.or(scope.guard);
            match unwrapping.unwrapped {
                Unwrapped::Nested(script, shell) => {
                    let nested = Scope {
                        shell,
                        guard,
                        ..nested
                    };
                    self.collect(&script, nested, commands);
                }
                Unwrapped::Command(command) => commands.push(SimpleCommand {
                    command: part.words.join(" "),
                    matched: self.match_command(command),
                    guard,
                }),
                Unwrapped::Empty => {}
            }
            let feeds_shell = scope.feeds_shell || shell_pipelines.contains(&part.pipeline);
            let substituted = Scope {
                feeds_shell,
                ..nested
            };
            for script in &part.substitutions {
                self.collect(script, substituted, commands);
            }
            for heredoc in &part.heredocs {
                if feeds_shell {
                    let script = Scope {
                        feeds_shell: false,
                        ..nested
                    };
                    self.collect(&heredoc.body, script, commands);
                } else if heredoc.expands {
                    let body: Vec<char> = heredoc.body.chars().collect();
                    for script in substitutions(&body, scope.shell) {
                        self.collect(&script, substituted, commands);
                    }
                }
            }
        }
    }

    fn match_command(&self, command: &[String]) -> CommandMatch {
        let Some((first, args)) = command.split_first() else {
            return CommandMatch::NotHeavy;
        };
        let program = program_name(first);
        let lowered: Vec<String> = args.iter().map(|arg| arg.to_lowercase()).collect();
        let positional = first_positional(&program, &lowered);
        let Some(rule_index) = self.rules.iter().position(|rule| {
            glob(&rule.program, &program) && rule.matches_args(&lowered, positional)
        }) else {
            return CommandMatch::NotHeavy;
        };
        match args.iter().find(|arg| self.light_flags.contains(arg)) {
            Some(flag) => CommandMatch::PrintOnly { flag: flag.clone() },
            None => CommandMatch::Heavy { rule_index },
        }
    }
}

impl CompiledRule {
    fn matches_args(&self, args: &[String], positional: Option<&str>) -> bool {
        self.args.is_empty()
            || self.args.iter().any(|pattern| {
                if pattern.starts_with('-') {
                    args.iter().any(|arg| glob(pattern, arg))
                } else {
                    positional
                        .is_some_and(|arg| glob(pattern, arg) || glob(pattern, file_name(arg)))
                }
            })
    }
}

/// One line per rule, for documentation: `cargo build|test -> cpu_heavy`.
pub fn describe_rule(rule: &HeavyRule) -> String {
    let args = if rule.args.is_empty() {
        "(any arguments)".to_owned()
    } else {
        rule.args.join("|")
    };
    format!("{} {args} -> {}", rule.program, rule.class.as_str())
}

fn combine(a: JobClass, b: JobClass) -> JobClass {
    match (a, b) {
        _ if a == b => a,
        (JobClass::Light, other) | (other, JobClass::Light) => other,
        _ => JobClass::Mixed,
    }
}

/// The pipelines in which any word names a shell. The shell may be an argument, as in
/// `docker exec -i box bash`, so this holds more pipelines than those a shell reads.
fn shell_pipelines(split: &[SplitCommand]) -> HashSet<usize> {
    let names_shell = |word: &String| SHELLS.contains(&program_name(word).as_str());
    split
        .iter()
        .filter(|part| part.words.iter().any(names_shell))
        .map(|part| part.pipeline)
        .collect()
}

/// The character that makes the next one literal.
fn escape_of(shell: Shell) -> char {
    match shell {
        Shell::Bash => '\\',
        _ => '`',
    }
}

/// Splits `line` into simple commands, with bash heredoc bodies set apart from the words.
fn split_commands(line: &str, shell: Shell) -> Vec<SplitCommand> {
    let escape = escape_of(shell);
    let chars: Vec<char> = line.chars().collect();
    let mut commands: Vec<SplitCommand> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut scripts: Vec<String> = Vec::new();
    let mut index = 0;
    // Each with the position of its command in `commands`.
    let mut pending: Vec<(usize, PendingHeredoc)> = Vec::new();
    let mut pipeline = 0;
    let mut group_depth = 0_usize;
    // Whether the last separator was a pipe, so the next command continues its pipeline.
    let mut after_pipe = false;

    let flush_word = |words: &mut Vec<String>, word: &mut String, in_word: &mut bool| {
        if *in_word {
            words.push(std::mem::take(word));
            *in_word = false;
        }
    };
    let flush_command = |commands: &mut Vec<SplitCommand>,
                         words: &mut Vec<String>,
                         scripts: &mut Vec<String>,
                         pipeline: usize| {
        if !words.is_empty() {
            commands.push(SplitCommand {
                words: std::mem::take(words),
                pipeline,
                substitutions: std::mem::take(scripts),
                heredocs: Vec::new(),
            });
        }
    };

    while index < chars.len() {
        let current = chars[index];
        let next = chars.get(index + 1).copied();
        let previous = index.checked_sub(1).map(|at| chars[at]);
        match current {
            _ if current == escape => {
                match next {
                    // A line continuation joins the next line onto this command.
                    Some('\r') if chars.get(index + 2) == Some(&'\n') => index += 1,
                    Some('\n') => {}
                    Some(escaped) => {
                        word.push(escaped);
                        in_word = true;
                    }
                    None => {}
                }
                index += 2;
                continue;
            }
            '\'' => {
                index += 1;
                while index < chars.len() && chars[index] != '\'' {
                    word.push(chars[index]);
                    index += 1;
                }
                in_word = true;
            }
            '"' => {
                let end = closing_index(&chars, index + 1, '"', shell);
                let string = &chars[index + 1..end];
                scripts.extend(substitutions(string, shell));
                word.push_str(&unescape(string, escape));
                in_word = true;
                index = end;
            }
            '@' if shell != Shell::Bash => {
                in_word = true;
                if let Some((body, after)) = read_here_string(&chars, index) {
                    if next == Some('"') {
                        scripts.extend(substitutions(body, shell));
                    }
                    word.extend(body);
                    index = after;
                    continue;
                }
                word.push(current);
            }
            '#' if !in_word => {
                while index < chars.len() && chars[index] != '\n' {
                    index += 1;
                }
                continue;
            }
            ' ' | '\t' | '\r' => flush_word(&mut words, &mut word, &mut in_word),
            // `2>&1` and `&>` are redirects, not separators.
            '&' if previous == Some('>') || next == Some('>') => {
                word.push(current);
                in_word = true;
            }
            '<' if shell == Shell::Bash && next == Some('<') => {
                flush_word(&mut words, &mut word, &mut in_word);
                // `<<<` takes its text from the same line, so it has no body to skip.
                let is_here_string = chars.get(index + 2) == Some(&'<');
                let operator = if is_here_string { "<<<" } else { "<<" };
                index += operator.len();
                if !is_here_string {
                    let heredoc = PendingHeredoc::parse(&chars, index);
                    pending.extend(heredoc.map(|heredoc| (commands.len(), heredoc)));
                }
                word.push_str(operator);
                in_word = true;
                continue;
            }
            '$' if next == Some('(') => {
                flush_word(&mut words, &mut word, &mut in_word);
                flush_command(&mut commands, &mut words, &mut scripts, pipeline);
                group_depth += 1;
                index += 1;
            }
            '\n' | ';' | '|' | '&' | '(' | ')' | '{' | '}' | '`' => {
                flush_word(&mut words, &mut word, &mut in_word);
                let is_blank = words.is_empty();
                flush_command(&mut commands, &mut words, &mut scripts, pipeline);
                after_pipe = match current {
                    '|' => next != Some('|') && previous != Some('|'),
                    '&' => previous == Some('|'),
                    '\n' => after_pipe && is_blank,
                    _ => false,
                };
                match current {
                    '(' | '{' => group_depth += 1,
                    ')' | '}' => group_depth = group_depth.saturating_sub(1),
                    '\n' | ';' | '|' | '&' if !after_pipe && group_depth == 0 => pipeline += 1,
                    _ => {}
                }
                if current == '\n' && !pending.is_empty() {
                    index = read_bodies(&chars, index + 1, &mut pending, &mut commands);
                    continue;
                }
            }
            _ => {
                word.push(current);
                in_word = true;
            }
        }
        index += 1;
    }
    flush_word(&mut words, &mut word, &mut in_word);
    flush_command(&mut commands, &mut words, &mut scripts, pipeline);
    commands
}

/// `string` without its escape characters.
fn unescape(string: &[char], escape: char) -> String {
    let mut chars = string.iter().copied();
    let mut text = String::new();
    while let Some(current) = chars.next() {
        let escaped = if current == escape {
            chars.next()
        } else {
            None
        };
        text.push(escaped.unwrap_or(current));
    }
    text
}

/// The index of the `close` that ends what starts at `start`, a double-quoted string or a
/// `$(...)` script, or the end of `chars`. Strings, scripts, comments and heredocs inside it may
/// hold `close` themselves.
fn closing_index(chars: &[char], start: usize, close: char, shell: Shell) -> usize {
    let escape = escape_of(shell);
    // What closes each string and parenthesis still open, innermost last. A list, as a line may
    // nest deeper than calls can.
    let mut open = vec![close];
    let mut pending: Vec<PendingHeredoc> = Vec::new();
    let mut index = start;
    while let (Some(&current), Some(&innermost)) = (chars.get(index), open.last()) {
        let next = chars.get(index + 1).copied();
        let length_until = |end: char| chars[index + 1..].iter().take_while(|&&c| c != end).count();
        match current {
            _ if current == escape => index += 1,
            '$' if next == Some('(') => {
                open.push(')');
                index += 1;
            }
            _ if current == innermost => {
                open.pop();
                if open.is_empty() {
                    return index;
                }
            }
            _ if innermost == '"' => {}
            '"' => open.push('"'),
            '(' => open.push(')'),
            '\'' => index += length_until('\'') + 1,
            '#' if index == start || matches!(chars[index - 1], ' ' | '\t' | '\n' | ';' | '(') => {
                index += length_until('\n');
            }
            '<' if shell == Shell::Bash && next == Some('<') => {
                index += 1;
                if chars.get(index + 1) == Some(&'<') {
                    index += 1;
                } else {
                    pending.extend(PendingHeredoc::parse(chars, index + 1));
                }
            }
            '\n' => {
                for heredoc in pending.drain(..) {
                    let Some((_, after)) = heredoc.read_body(chars, index + 1) else {
                        break;
                    };
                    index = after - 1;
                }
            }
            _ => {}
        }
        index += 1;
    }
    chars.len()
}

/// The text of the PowerShell here-string whose `@` is at `at` and the index after its closing
/// `'@` or `"@`, which must start a line; `None` when there is no here-string there.
fn read_here_string(chars: &[char], at: usize) -> Option<(&[char], usize)> {
    let quote = *chars.get(at + 1).filter(|c| matches!(c, '\'' | '"'))?;
    let newline = at + chars[at..].iter().position(|&c| c == '\n')?;
    if !chars[at + 2..newline].iter().all(|c| c.is_whitespace()) {
        return None;
    }
    let length = chars[newline..]
        .windows(3)
        .position(|window| window == ['\n', quote, '@'])?;
    // An empty here-string closes on the line after it opens, so it has no text between.
    let body = &chars[newline + 1..(newline + length).max(newline + 1)];
    Some((body, newline + length + 3))
}

impl PendingHeredoc {
    /// Reads the delimiter after a `<<` that ends before `at`; `None` when there is none.
    fn parse(chars: &[char], mut at: usize) -> Option<Self> {
        let strip_tabs = chars.get(at) == Some(&'-');
        if strip_tabs {
            at += 1;
        }
        while matches!(chars.get(at), Some(' ' | '\t')) {
            at += 1;
        }
        let mut delimiter = Vec::new();
        let mut quoted = false;
        while let Some(&current) = chars.get(at) {
            at += 1;
            match current {
                '\'' | '"' => {
                    quoted = true;
                    let inner = chars[at..].iter().take_while(|&&c| c != current);
                    let before = delimiter.len();
                    delimiter.extend(inner);
                    at += delimiter.len() - before + 1;
                }
                '\\' => {
                    quoted = true;
                    delimiter.extend(chars.get(at));
                    at += 1;
                }
                ' ' | '\t' | '\r' | '\n' | ';' | '|' | '&' | '(' | ')' | '<' | '>' | '`' => break,
                _ => delimiter.push(current),
            }
        }
        (quoted || !delimiter.is_empty()).then_some(Self {
            delimiter,
            quoted,
            strip_tabs,
        })
    }

    /// The body that starts at `start` and the index after its closing line, or `None` when no
    /// line closes it.
    fn read_body(&self, chars: &[char], start: usize) -> Option<(String, usize)> {
        let mut line_start = start;
        while line_start < chars.len() {
            let rest = &chars[line_start..];
            let length = rest.iter().position(|&c| c == '\n').unwrap_or(rest.len());
            let line = &rest[..length];
            let line = line.strip_suffix(&['\r']).unwrap_or(line);
            let tabs = line.iter().take_while(|&&c| c == '\t').count();
            let line = if self.strip_tabs { &line[tabs..] } else { line };
            let next_line = line_start + length + 1;
            if line == self.delimiter {
                return Some((chars[start..line_start].iter().collect(), next_line));
            }
            line_start = next_line;
        }
        None
    }
}

/// Moves the bodies of the `pending` heredocs, which start at `start`, to their commands, and
/// returns where the line goes on. What follows a heredoc that no line closes is left to be
/// read as commands: the `<<` may be a shift, as in `$((1 << 3))`.
fn read_bodies(
    chars: &[char],
    start: usize,
    pending: &mut Vec<(usize, PendingHeredoc)>,
    commands: &mut [SplitCommand],
) -> usize {
    let mut at = start;
    for (command, heredoc) in pending.drain(..) {
        let Some((body, after)) = heredoc.read_body(chars, at) else {
            break;
        };
        at = after;
        if let Some(command) = commands.get_mut(command) {
            command.heredocs.push(Heredoc {
                body,
                expands: !heredoc.quoted,
            });
        }
    }
    at
}

/// The scripts of the `$(...)` and bash backtick substitutions in `text`, where quotes are plain
/// text. One that is never closed runs to the end.
fn substitutions(text: &[char], shell: Shell) -> Vec<String> {
    let escape = escape_of(shell);
    let mut scripts = Vec::new();
    let mut index = 0;
    while index < text.len() {
        let (start, end) = match text[index] {
            current if current == escape => {
                index += 2;
                continue;
            }
            '`' => (index + 1, backtick_end(text, index + 1)),
            '$' if text.get(index + 1) == Some(&'(') => {
                (index + 2, closing_index(text, index + 2, ')', shell))
            }
            _ => {
                index += 1;
                continue;
            }
        };
        scripts.push(text[start..end].iter().collect());
        index = end + 1;
    }
    scripts
}

/// The index of the next unescaped backtick from `start`, or the end of `chars`.
fn backtick_end(chars: &[char], start: usize) -> usize {
    let mut index = start;
    while index < chars.len() {
        match chars[index] {
            '`' => return index,
            '\\' => index += 2,
            _ => index += 1,
        }
    }
    chars.len()
}

/// Strips environment assignments and wrapper programs, or finds the script of a nested
/// shell, noting the lease of an `allot guard` among the wrappers.
fn unwrap(words: &[String]) -> Unwrapping<'_> {
    let mut guard = None;
    let unwrapped = unwrap_noting(words, &mut guard);
    Unwrapping { unwrapped, guard }
}

fn unwrap_noting<'a>(words: &'a [String], guard: &mut Option<LeaseId>) -> Unwrapped<'a> {
    let mut rest = skip_while(words, is_assignment);
    loop {
        let Some((first, args)) = rest.split_first() else {
            return Unwrapped::Empty;
        };
        let program = program_name(first);
        let subcommand = args.first().map(|arg| arg.to_lowercase());
        let subcommand = subcommand.as_deref();
        rest = match program.as_str() {
            "allot" if subcommand == Some("guard") => {
                let Some(end) = args.iter().position(|arg| arg == "--") else {
                    return Unwrapped::Command(rest);
                };
                *guard = guard.or_else(|| guard_lease(&args[1..end]));
                &args[end + 1..]
            }
            "sudo" | "time" | "nohup" | "exec" | "command" | "builtin" | "call" | "npx" => {
                skip_flags(args)
            }
            "nice" | "timeout" => skip_while(skip_flags(args), starts_with_digit),
            "env" => skip_while(skip_flags(args), is_assignment),
            manager
                if PACKAGE_MANAGERS.contains(&manager)
                    && matches!(subcommand, Some("exec" | "dlx" | "x")) =>
            {
                skip_while(skip_flags(&args[1..]), |arg| arg == "--")
            }
            runner if SCRIPT_RUNNERS.contains(&runner) && subcommand == Some("run") => {
                skip_flags(&args[1..])
            }
            "bash" | "sh" | "zsh" | "dash" => {
                return match args.iter().position(|arg| arg == "-c") {
                    Some(at) => match args.get(at + 1) {
                        Some(script) => Unwrapped::Nested(script.clone(), Shell::Bash),
                        None => Unwrapped::Empty,
                    },
                    None => Unwrapped::Command(rest),
                };
            }
            "cmd" => {
                let script_flag = |arg: &String| matches!(arg.to_lowercase().as_str(), "/c" | "/k");
                return nested_after(rest, args, script_flag, Shell::PowerShell);
            }
            "powershell" | "pwsh" => {
                let command_flag = |arg: &String| {
                    let arg = arg.to_lowercase();
                    arg.len() >= 2 && "-command".starts_with(&arg)
                };
                return nested_after(rest, args, command_flag, Shell::PowerShell);
            }
            _ => return Unwrapped::Command(rest),
        };
    }
}

/// The words after the first `flag` in `args`, joined into a script for `shell`; the
/// command itself when no such flag is present.
fn nested_after<'a>(
    command: &'a [String],
    args: &[String],
    flag: impl Fn(&String) -> bool,
    shell: Shell,
) -> Unwrapped<'a> {
    match args.iter().position(flag) {
        Some(at) => Unwrapped::Nested(args[at + 1..].join(" "), shell),
        None => Unwrapped::Command(command),
    }
}

/// The lease of `allot guard`'s options, `--lease N` or `--lease=N`.
fn guard_lease(options: &[String]) -> Option<LeaseId> {
    let value = options.iter().enumerate().find_map(|(at, option)| {
        if option == "--lease" {
            options.get(at + 1).map(String::as_str)
        } else {
            option.strip_prefix("--lease=")
        }
    })?;
    value.parse().ok().map(LeaseId)
}

fn skip_while(words: &[String], skip: impl Fn(&str) -> bool) -> &[String] {
    let skipped = words.iter().take_while(|word| skip(word)).count();
    &words[skipped..]
}

fn skip_flags(words: &[String]) -> &[String] {
    skip_while(words, |word| word.starts_with('-'))
}

fn starts_with_digit(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_digit())
}

/// `NAME=value`, as in `RUST_LOG=debug cargo run`.
fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// The first argument not starting with `-` or `+`. For package managers, `run` and
/// `run-script` are skipped so `pnpm run build` reads like `pnpm build`.
fn first_positional<'a>(program: &str, args: &'a [String]) -> Option<&'a str> {
    let mut positional = args
        .iter()
        .filter(|arg| !arg.starts_with('-') && !arg.starts_with('+'))
        .map(String::as_str);
    let first = positional.next()?;
    if PACKAGE_MANAGERS.contains(&program) && matches!(first, "run" | "run-script") {
        return positional.next();
    }
    Some(first)
}

/// Lowercase file name of a program path without its extension: `C:\bin\Cargo.EXE` is
/// `cargo`.
pub(crate) fn program_name(word: &str) -> String {
    let name = file_name(word).to_lowercase();
    PROGRAM_EXTENSIONS
        .iter()
        .find_map(|extension| name.strip_suffix(extension).filter(|stem| !stem.is_empty()))
        .map_or_else(|| name.clone(), str::to_owned)
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Matches `text` against `pattern`, where `*` stands for any run of characters.
fn glob(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0, 0);
    let mut backtrack: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && pattern[p] == '*' {
            backtrack = Some((p, t));
            p += 1;
        } else if p < pattern.len() && pattern[p] == text[t] {
            p += 1;
            t += 1;
        } else if let Some((star, matched)) = backtrack {
            p = star + 1;
            t = matched + 1;
            backtrack = Some((star, matched + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    use JobClass::{CpuHeavy, GpuHeavy, Mixed};
    use Shell::{Bash, PowerShell};

    fn classifier() -> Classifier {
        Classifier::new(&ClassifierConfig::default())
    }

    fn heavy_class(verdict: &Classification) -> Option<JobClass> {
        match verdict {
            Classification::Heavy { class, .. } => Some(*class),
            _ => None,
        }
    }

    fn class_of(line: &str, shell: Shell) -> Option<JobClass> {
        heavy_class(&classifier().classify(line, shell))
    }

    const CPU: Option<JobClass> = Some(CpuHeavy);
    const GPU: Option<JobClass> = Some(GpuHeavy);
    const MIXED: Option<JobClass> = Some(Mixed);
    const LIGHT: Option<JobClass> = None;

    const BASH_CASES: &[(&str, Option<JobClass>)] = &[
        ("cargo build", CPU),
        ("cargo build --release", CPU),
        ("cargo +nightly test -p allot-core", CPU),
        ("cd core && cargo test", CPU),
        ("cargo check", LIGHT),
        ("cargo clippy --all-targets -- -D warnings", LIGHT),
        ("cargo fmt --check", LIGHT),
        ("cargo build --help", LIGHT),
        ("cargo --version", LIGHT),
        ("RUST_LOG=debug cargo run --bin allotd", CPU),
        ("FOO=1 BAR=2 cargo bench", CPU),
        ("env RUSTFLAGS=-Ctarget-cpu=native cargo build", CPU),
        ("time cargo test 2>&1 | tail -5", CPU),
        ("timeout 600 cargo test --workspace", CPU),
        ("nice -n 10 cargo build", CPU),
        ("sudo time cargo build", CPU),
        ("git status && git diff", LIGHT),
        ("echo \"cargo build\"", LIGHT),
        ("git commit -m 'run cargo build later'", LIGHT),
        ("ls -la; cargo build; echo done", CPU),
        ("(cd sampler && cargo build)", CPU),
        ("bash -c \"cd core && cargo test\"", CPU),
        ("sh -c 'pnpm build'", CPU),
        ("pnpm build", CPU),
        ("pnpm run build", CPU),
        ("pnpm test -- --watch=false", CPU),
        ("pnpm test:engines --reporter=verbose", CPU),
        ("pnpm run test:unit", CPU),
        ("pnpm build:css", CPU),
        ("pnpm typecheck", LIGHT),
        ("pnpm install", LIGHT),
        ("pnpm run lint", LIGHT),
        ("npx pnpm build", CPU),
        ("cmake --build build --config Release", CPU),
        ("cmake -S . -B build", LIGHT),
        ("python train.py --epochs 3", GPU),
        ("python3 -u scripts/train_gpt.py", GPU),
        ("uv run python train_lora.py", GPU),
        ("python -m pytest", LIGHT),
        ("cargo build # then test", CPU),
        ("# cargo build", LIGHT),
        ("cargo build && python train.py", MIXED),
        ("echo $(cargo build 2>&1)", CPU),
        ("echo `cargo build`", CPU),
        ("cargo build \\\n  --release", CPU),
        ("cargo build > build.log 2>&1 &", CPU),
        ("/c/Users/me/.cargo/bin/cargo.exe build", CPU),
        ("command -v cargo", LIGHT),
        ("powershell -c cargo bench", CPU),
    ];

    const POWERSHELL_CASES: &[(&str, Option<JobClass>)] = &[
        ("cargo build --release", CPU),
        ("Set-Location core; cargo test", CPU),
        ("& \"C:\\CMake\\bin\\cmake.exe\" --build out", CPU),
        ("$env:RUST_LOG = \"debug\"; cargo run", CPU),
        ("Get-ChildItem | Select-Object Name", LIGHT),
        ("Measure-Command { cargo build }", CPU),
        ("cmd /c \"cd core && cargo build\"", CPU),
        ("pwsh -NoProfile -Command \"cargo test\"", CPU),
        ("msbuild App.sln /m /p:Configuration=Release", CPU),
        ("MSBuild.exe /?", LIGHT),
        ("C:\\Python312\\python.exe train.py", GPU),
        ("Write-Output \"cargo build\"", LIGHT),
        ("cargo test `\n  --workspace", CPU),
        ("py -3.12 train.py", GPU),
        ("git log --oneline -5", LIGHT),
        ("cargo build 2>&1 | Out-File build.log", CPU),
        ("if ($?) { pnpm test }", CPU),
        ("", LIGHT),
    ];

    const HEREDOC_CASES: &[(&str, Option<JobClass>)] = &[
        // Text for a file or a command's stdin.
        ("cat > a.md <<'EOF'\ncargo test\nEOF", LIGHT),
        ("cat > a.md <<\"EOF\"\ncargo test\nEOF", LIGHT),
        ("cat > a.md <<\\EOF\ncargo test\nEOF", LIGHT),
        ("cat > a.md <<EOF\ncargo test\nEOF", LIGHT),
        ("cat > a.md << EOF\ncargo test\nEOF\n", LIGHT),
        ("cat<<EOF >a.md\ncargo test\nEOF", LIGHT),
        ("cat > a.md <<-EOF\n\tcargo test\n\t\tEOF", LIGHT),
        ("cat > a.md <<'EOF'\r\ncargo test\r\nEOF\r\n", LIGHT),
        ("cat > a.md <<'END OF IT'\ncargo test\nEND OF IT", LIGHT),
        ("cat > a.md <<''\ncargo test\n\necho done", LIGHT),
        ("cat > a.md <<'EOF'\nit's \"odd\ncargo test\nEOF\nls", LIGHT),
        (
            "tee a b <<'A' >c <<'B'\ncargo test\nA\ncargo test\nB\nls",
            LIGHT,
        ),
        (
            "while read -r l; do echo; done <<'EOF'\ncargo test\nEOF",
            LIGHT,
        ),
        // A script written here and run by a later command is not followed.
        ("cat > a.sh <<'EOF'\ncargo test\nEOF\nbash a.sh", LIGHT),
        ("cat > a.sh <<'EOF' && bash a.sh\ncargo test\nEOF", LIGHT),
        // The rest of the line is still read as commands.
        ("cat > a.md <<'EOF' && cargo test\ntext\nEOF", CPU),
        ("cat > a.md <<'EOF'\ntext\nEOF\ncargo test", CPU),
        ("cat > a.md <<-EOF\n\ttext\n\tEOF\ncargo test", CPU),
        ("cat > a.md <<EOF\n\tEOF\nEOF\ncargo test", CPU),
        // A shell in the pipeline runs the body.
        ("bash <<EOF\ncargo test\nEOF", CPU),
        ("bash<<EOF\ncargo test\nEOF", CPU),
        ("sh -s -- arg <<'EOF'\ncargo test\nEOF", CPU),
        ("sudo -u me /bin/bash <<-'EOF'\n\tcargo test\n\tEOF", CPU),
        ("docker exec -i box bash <<'EOF'\ncargo test\nEOF", CPU),
        ("cat <<'EOF' | bash\ncargo test\nEOF", CPU),
        ("cat <<'EOF' |& tee log | sh\ncargo test\nEOF", CPU),
        ("cat <<'EOF' |\ncargo test\nEOF\n\nbash", CPU),
        ("cat <<'EOF' | (cd core && bash)\ncargo test\nEOF", CPU),
        ("{ echo; bash; } <<'EOF'\ncargo test\nEOF", CPU),
        ("bash <<'A'\ncat > b <<'B'\ncargo test\nB\nA", LIGHT),
        ("bash <<'A'\nbash <<'B'\ncargo test\nB\nA", CPU),
        // Bash runs the substitutions of an unquoted body.
        ("cat > a.md <<EOF\nnow $(cargo test) end\nEOF", CPU),
        ("cat > a.md <<EOF\nnow `cargo test` end\nEOF", CPU),
        (
            "cat > a.md <<EOF\n$(echo \")\" $(date) && cargo test)\nEOF",
            CPU,
        ),
        ("cat > a.md <<EOF\n$(date)\ncargo test\nEOF", LIGHT),
        (
            "cat > a.md <<EOF\n\\$(cargo test) \\`cargo test\\`\nEOF",
            LIGHT,
        ),
        ("cat > a.md <<'EOF'\n$(cargo test) `cargo test`\nEOF", LIGHT),
        // A heredoc in a double-quoted substitution may hold double quotes.
        (
            "git commit -m \"$(cat <<'EOF'\n5\" wide\ncargo test\nEOF\n)\"",
            LIGHT,
        ),
        (
            "git commit -m \"$(cat <<\"EOF\"\n5\" wide\ncargo test\nEOF\n)\"",
            LIGHT,
        ),
        (
            "git commit -m \"$(cat <<-EOF\n\t5\" wide\n\tcargo test\n\tEOF\n)\" && ls",
            LIGHT,
        ),
        (
            "git commit -m \"$(cat <<'EOF'\n5\" wide\nEOF\n)\" && cargo test",
            CPU,
        ),
        (
            "git commit -m \"$(cat <<'EOF'\n5\" wide\nEOF\n)\"\ncargo test",
            CPU,
        ),
        (
            "git commit -m \"$(cat \"$f\" <<'EOF'\n5\" wide\ncargo test\nEOF\n)\"",
            LIGHT,
        ),
        // A shell may run what the substitution prints.
        ("bash -c \"$(cat <<'EOF'\ncargo test\nEOF\n)\"", CPU),
        ("echo \"$(cat <<'EOF'\ncargo test\nEOF\n)\" | sh", CPU),
        (
            "bash -c \"$(echo \"$(cat <<'EOF'\ncargo test\nEOF\n)\")\"",
            CPU,
        ),
        ("bash -c 'cat > a.md <<EOF\ncargo test\nEOF'", LIGHT),
        ("echo \"a <<EOF\"\ncargo test\nEOF", CPU),
        ("echo \"$(date) <<EOF\"\ncargo test\nEOF", CPU),
        ("echo \"\\$(date <<EOF\"\ncargo test\nEOF", CPU),
        ("echo \"$(cat <<<EOF)\"\ncargo test\nEOF", CPU),
        ("echo \"$(cat <<EOF)\"\ncargo test", CPU),
        // Not heredocs, or never closed.
        ("cat <<< text\ncargo test", CPU),
        ("echo $((1 << 3))\ncargo test", CPU),
        ("echo '<<EOF'\ncargo test\nEOF", CPU),
        ("cat > a.md <<EOF\ncargo test", CPU),
    ];

    #[test]
    fn test_classify_heredocs_table() {
        for &(line, expected) in HEREDOC_CASES {
            assert_eq!(class_of(line, Bash), expected, "{line:?}");
        }
    }

    const QUOTED_SUBSTITUTION_CASES: &[(&str, Option<JobClass>)] = &[
        ("echo \"$(cargo test)\"", CPU),
        ("out=\"$(cd core && cargo test 2>&1 | tail -5)\"", CPU),
        ("echo \"ran: `cargo test`\"", CPU),
        ("echo \"a $(date) b $(cargo test) c\"", CPU),
        ("echo \"$(echo \"$(cargo test)\")\"", CPU),
        ("echo \"$(echo \")\" && cargo test)\"", CPU),
        ("echo \"$(echo ')' && (cargo test))\"", CPU),
        ("echo \"$(ls # it's \")\"\ncargo test)\"", CPU),
        ("echo \"$(date)\" && cargo test", CPU),
        ("echo \"$(date \"; cargo test", LIGHT),
        ("echo \"$(cargo build)\" \"$(python train.py)\"", MIXED),
        ("echo \"$(cargo test --help)\"", LIGHT),
        ("echo \"$(echo \"x; cargo test\")\"", LIGHT),
        ("echo \"\\$(cargo test) \\`cargo test\\`\"", LIGHT),
        ("echo '$(cargo test) `cargo test`'", LIGHT),
        ("echo \"$((1 + (2))) cargo test\"; ls", LIGHT),
        ("echo \"${x:-(} (cargo test)\"", LIGHT),
    ];

    #[test]
    fn test_classify_substitutions_in_double_quotes_table() {
        for &(line, expected) in QUOTED_SUBSTITUTION_CASES {
            assert_eq!(class_of(line, Bash), expected, "{line:?}");
        }
    }

    #[test]
    fn test_classify_powershell_substitutions_in_double_quotes() {
        for (line, expected) in [
            ("Write-Output \"$(cargo test)\"", CPU),
            ("Write-Output \"`$(cargo test)\"", LIGHT),
            ("Write-Output '$(cargo test)'", LIGHT),
            ("Write-Output \"run `\"cargo test`\" now\"", LIGHT),
            ("Set-Content a.md @\"\n$(cargo test)\n\"@", CPU),
            ("Set-Content a.md @'\n$(cargo test)\n'@", LIGHT),
        ] {
            assert_eq!(class_of(line, PowerShell), expected, "{line:?}");
        }
    }

    #[test]
    fn test_classify_deeply_nested_substitutions_never_overflow_the_stack() {
        for opening in ["\"$(", "$(", "\"`"] {
            classifier().classify(&opening.repeat(20_000), Bash);
        }
    }

    const HERE_STRING_CASES: &[(&str, Option<JobClass>)] = &[
        ("Set-Content a.md @'\nit's\ncargo test\n'@", LIGHT),
        ("Set-Content a.md @\"\n5\" wide\ncargo test\n\"@", LIGHT),
        ("$text=@'  \r\nit's\r\ncargo test\r\n'@\r\nls", LIGHT),
        ("@'\nit's '@ here\ncargo test\n'@ | Set-Content a.md", LIGHT),
        ("Set-Content a.md @'\n'@; ls", LIGHT),
        ("Set-Content a.md @'\nit's\n'@; cargo test", CPU),
        ("Set-Content a.md @'\nit's\n'@\ncargo test", CPU),
        // Not here-strings, or never closed.
        ("echo @'a'\ncargo test\n'@", CPU),
        ("echo @'\nit's\ncargo test", CPU),
    ];

    #[test]
    fn test_classify_powershell_here_strings_table() {
        for &(line, expected) in HERE_STRING_CASES {
            assert_eq!(class_of(line, PowerShell), expected, "{line:?}");
        }
    }

    #[test]
    fn test_classify_bash_has_no_here_strings() {
        let line = "echo @'\nit's\ncargo test\n'@";
        assert_eq!(class_of(line, Bash), CPU);
    }

    #[test]
    fn test_classify_powershell_has_no_heredocs() {
        let line = "1 <<EOF\ncargo test\nEOF";
        assert_eq!(class_of(line, PowerShell), CPU);
    }

    #[test]
    fn test_classify_odd_heredocs_never_panic() {
        for line in [
            "\"$(<<",
            "\"$(<<A\n",
            "\"$(<<A\nA",
            "\"$(<<A\nA\n",
            "\"$(",
            "<<",
            "<<-",
            "<<'",
            "<<\\",
            "cat <<\n",
            "cat <<''",
            "<<A\n",
            "<<A\nA",
            "cat <<A <<B\nA",
            "cat <<A\n$(\nA",
            "cat <<A\n`\nA",
            "cat <<A\n\\\nA",
            "cat <<A\n$(\\\nA",
            "cat <<A\n`\\\nA",
        ] {
            classifier().classify(line, Bash);
        }
        for line in ["@", "@'", "@'\n", "@'\n'", "@'\n'@", "@\"\n\"@"] {
            classifier().classify(line, PowerShell);
        }
    }

    #[test]
    fn test_classify_guard_does_not_cover_what_runs_outside_it() {
        let guarded = |line: &str| -> Vec<Option<LeaseId>> {
            let commands = classifier().explain(line, Bash);
            let heavy =
                |simple: &&SimpleCommand| matches!(simple.matched, CommandMatch::Heavy { .. });
            commands
                .iter()
                .filter(heavy)
                .map(|simple| simple.guard)
                .collect()
        };
        let piped = "allot guard --lease 5 -- cat <<'EOF' | bash\ncargo test\nEOF";
        assert_eq!(guarded(piped), [None]);
        let substituted = "allot guard --lease 5 -- cat <<EOF\n$(cargo test)\nEOF";
        assert_eq!(guarded(substituted), [None]);
        let quoted = "allot guard --lease 5 -- echo \"$(cargo test)\"";
        assert_eq!(guarded(quoted), [None]);
        let nested = "allot guard --lease 5 -- bash -c 'bash <<EOF\ncargo test\nEOF'";
        assert_eq!(guarded(nested), [Some(LeaseId(5))]);
    }

    #[test]
    fn test_classify_real_commands_table() {
        assert!(BASH_CASES.len() + POWERSHELL_CASES.len() >= 40);
        let tables = [(Bash, BASH_CASES), (PowerShell, POWERSHELL_CASES)];
        for (shell, cases) in tables {
            for &(line, expected) in cases {
                assert_eq!(class_of(line, shell), expected, "{shell:?}: {line:?}");
            }
        }
    }

    #[test]
    fn test_classify_reports_first_heavy_rule_and_command() {
        let verdict = classifier().classify("cd x && cargo test --workspace; pnpm build", Bash);
        let Classification::Heavy {
            class,
            matched_rule,
            command,
        } = verdict
        else {
            panic!("expected heavy, got {verdict:?}");
        };
        assert_eq!(class, CpuHeavy);
        assert_eq!(matched_rule.program, "cargo");
        assert_eq!(command, "cargo test --workspace");
    }

    #[test]
    fn test_classify_custom_rules_and_light_flags() {
        let config = ClassifierConfig {
            rules: vec![HeavyRule {
                program: "EldenRing".into(),
                args: vec![],
                class: GpuHeavy,
            }],
            light_flags: vec!["--dry-run".into()],
        };
        let classifier = Classifier::new(&config);
        let heavy = classifier.classify("& 'D:\\Games\\eldenring.exe'", PowerShell);
        assert_eq!(heavy_class(&heavy), GPU);
        let dry = classifier.classify("eldenring --dry-run", Bash);
        assert_eq!(dry, Classification::Light);
        let cargo = classifier.classify("cargo build", Bash);
        assert_eq!(cargo, Classification::Light);
    }

    #[test]
    fn test_classify_nesting_is_bounded() {
        let nested = |levels: usize| format!("{}cargo build", "cmd /c ".repeat(levels));
        let deepest = classifier().classify(&nested(MAX_NESTING), PowerShell);
        assert!(matches!(deepest, Classification::Heavy { .. }));
        let too_deep = classifier().classify(&nested(MAX_NESTING + 1), PowerShell);
        assert_eq!(too_deep, Classification::Light);
    }

    /// The words of each simple command of `line`.
    fn words_of(line: &str, shell: Shell) -> Vec<Vec<String>> {
        split_commands(line, shell)
            .into_iter()
            .map(|part| part.words)
            .collect()
    }

    #[test]
    fn test_split_commands_honors_quotes_and_escapes() {
        let bash = words_of("echo 'a;b' \"c\\\"d\" e\\ f; ls", Bash);
        assert_eq!(bash, [vec!["echo", "a;b", "c\"d", "e f"], vec!["ls"]]);
        let pwsh = words_of("Write-Host \"a`\"b\" C:\\x | sort", PowerShell);
        assert_eq!(pwsh, [vec!["Write-Host", "a\"b", "C:\\x"], vec!["sort"]]);
        let empty_quotes = words_of("printf '' x", Bash);
        assert_eq!(empty_quotes, [vec!["printf", "", "x"]]);
    }

    #[test]
    fn test_combine_classes() {
        assert_eq!(combine(CpuHeavy, CpuHeavy), CpuHeavy);
        assert_eq!(combine(CpuHeavy, GpuHeavy), Mixed);
        assert_eq!(combine(JobClass::Light, GpuHeavy), GpuHeavy);
        assert_eq!(combine(Mixed, CpuHeavy), Mixed);
    }

    #[test]
    fn test_glob_wildcards() {
        assert!(glob("train*.py", "train_gpt.py"));
        assert!(glob("python*", "python"));
        assert!(glob("*", ""));
        assert!(glob("a*b*c", "axxbyyc"));
        assert!(!glob("train*.py", "pretrain.py"));
        assert!(!glob("py", "python"));
    }

    #[test]
    fn test_program_name_strips_directory_and_extension() {
        assert_eq!(program_name("C:\\bin\\Cargo.EXE"), "cargo");
        assert_eq!(program_name("/usr/bin/python3"), "python3");
        assert_eq!(program_name("build.sh"), "build");
        assert_eq!(program_name(".exe"), ".exe");
    }

    #[test]
    fn test_describe_rule_lists_args_and_class() {
        let rules = ClassifierConfig::default().rules;
        assert_eq!(
            describe_rule(&rules[0]),
            "cargo build|test|run|bench -> cpu_heavy"
        );
        assert_eq!(
            describe_rule(&rules[2]),
            "msbuild (any arguments) -> cpu_heavy"
        );
    }

    #[test]
    fn test_explain_lists_every_simple_command_with_its_rule_index() {
        let commands = classifier().explain("cd core && sudo msbuild x.sln; cargo test", Bash);
        let found: Vec<(&str, &CommandMatch)> = commands
            .iter()
            .map(|simple| (simple.command.as_str(), &simple.matched))
            .collect();
        assert_eq!(
            found,
            [
                ("cd core", &CommandMatch::NotHeavy),
                ("sudo msbuild x.sln", &CommandMatch::Heavy { rule_index: 2 }),
                ("cargo test", &CommandMatch::Heavy { rule_index: 0 }),
            ]
        );
    }

    #[test]
    fn test_explain_print_only_only_when_a_rule_matches() {
        let commands = classifier().explain("cargo test -h; ls --help", Bash);
        let print_only = CommandMatch::PrintOnly { flag: "-h".into() };
        assert_eq!(commands[0].matched, print_only);
        assert_eq!(commands[1].matched, CommandMatch::NotHeavy);
    }

    #[test]
    fn test_explain_unwraps_allot_guard_and_notes_its_lease() {
        let line = "allot guard --lease 12 -- cargo build; allot.exe guard --lease=7 -- \
                    bash -c 'make && ls'; cargo test; allot guard --lease 3 cargo build";
        let commands = classifier().explain(line, Bash);
        let found: Vec<(&str, &CommandMatch, Option<LeaseId>)> = commands
            .iter()
            .map(|simple| (simple.command.as_str(), &simple.matched, simple.guard))
            .collect();
        assert_eq!(
            found,
            [
                (
                    "allot guard --lease 12 -- cargo build",
                    &CommandMatch::Heavy { rule_index: 0 },
                    Some(LeaseId(12))
                ),
                ("make", &CommandMatch::NotHeavy, Some(LeaseId(7))),
                ("ls", &CommandMatch::NotHeavy, Some(LeaseId(7))),
                ("cargo test", &CommandMatch::Heavy { rule_index: 0 }, None),
                (
                    "allot guard --lease 3 cargo build",
                    &CommandMatch::NotHeavy,
                    None
                ),
            ]
        );
    }

    #[test]
    fn test_classify_commands_classifies_only_the_commands_given() {
        let classifier = classifier();
        let commands = classifier.explain("allot guard --lease 2 -- cargo build; ls", Bash);
        assert!(matches!(
            classifier.classify_commands(&commands),
            Classification::Heavy { .. }
        ));
        let unguarded: Vec<SimpleCommand> = commands
            .into_iter()
            .filter(|simple| simple.guard.is_none())
            .collect();
        assert_eq!(
            classifier.classify_commands(&unguarded),
            Classification::Light
        );
    }

    #[test]
    fn test_explain_nested_shell_lists_its_commands_in_place() {
        let commands = classifier().explain("bash -c 'cargo fmt && cargo build'", PowerShell);
        let texts: Vec<&str> = commands.iter().map(|c| c.command.as_str()).collect();
        assert_eq!(texts, ["cargo fmt", "cargo build"]);
        assert_eq!(commands[1].matched, CommandMatch::Heavy { rule_index: 0 });
    }
}
