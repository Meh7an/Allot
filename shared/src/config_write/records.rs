//! Whole-list writes of lists of records, such as `classifier.rules` and `resize.pins`.
//!
//! A record that is still in the new list keeps its table as the user wrote it, comments
//! included; a new record is written plainly; a dropped record goes with its comments. The
//! list keeps the form the user chose: `[[table.key]]` tables or an inline array.

use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, TableLike, Value};

use super::edit::{self, NotATable};

/// A record of a list written whole.
pub(super) trait Record: PartialEq + Sized {
    /// The table that holds the list, such as `classifier`.
    const TABLE: &'static str;
    /// The list's key in that table, such as `rules`.
    const KEY: &'static str;

    /// The record a table or inline table of the file holds, if it holds a valid one.
    fn parse(table: &dyn TableLike) -> Option<Self>;

    /// The record's keys and values in the order users write them.
    fn values(&self) -> Vec<(&'static str, Value)>;

    /// The record as a table of its own.
    fn table(&self) -> Table {
        let mut table = Table::new();
        for (key, value) in self.values() {
            table.insert(key, Item::Value(value));
        }
        table
    }

    /// The record as an inline table.
    fn inline(&self) -> InlineTable {
        self.values().into_iter().collect()
    }
}

/// Writes `records` as the whole list. An empty list is written as `key = []`, since for a
/// list with built-in records leaving the key out would bring them back.
///
/// # Errors
///
/// [`NotATable`] when the list's table is not a table, or the list is neither tables nor an
/// array.
pub(super) fn set<T: Record>(doc: &mut DocumentMut, records: &[T]) -> Result<(), NotATable> {
    if records.is_empty() {
        return set_empty::<T>(doc);
    }
    let end = edit::next_position(doc);
    let parent = parent::<T>(doc, end)?;
    let parent_position = parent.position();
    match parent.get_mut(T::KEY) {
        Some(Item::ArrayOfTables(tables)) => rewrite_tables(tables, records, end),
        Some(Item::Value(Value::Array(array))) => rewrite_inline(array, records),
        Some(_) => return Err(not_a_list::<T>()),
        None => {
            let mut tables = ArrayOfTables::new();
            rewrite_tables(&mut tables, records, parent_position.unwrap_or(end));
            parent.insert(T::KEY, Item::ArrayOfTables(tables));
        }
    }
    Ok(())
}

/// Removes the list, so its default applies again.
pub(super) fn reset<T: Record>(doc: &mut DocumentMut) -> bool {
    edit::remove(doc, &[T::TABLE, T::KEY])
}

fn not_a_list<T: Record>() -> NotATable {
    NotATable {
        path: format!("{}.{}", T::TABLE, T::KEY),
    }
}

/// The table that holds the list, created at `end` when missing.
fn parent<T: Record>(doc: &mut DocumentMut, end: isize) -> Result<&mut Table, NotATable> {
    doc.as_table_mut()
        .entry(T::TABLE)
        .or_insert_with(|| {
            let mut table = Table::new();
            table.set_implicit(true);
            table.set_position(Some(end));
            Item::Table(table)
        })
        .as_table_mut()
        .ok_or_else(|| NotATable {
            path: T::TABLE.to_owned(),
        })
}

fn set_empty<T: Record>(doc: &mut DocumentMut) -> Result<(), NotATable> {
    let end = edit::next_position(doc);
    let parent = parent::<T>(doc, end)?;
    let first_record = parent
        .get(T::KEY)
        .and_then(Item::as_array_of_tables)
        .and_then(|tables| tables.iter().find_map(Table::position));
    if parent.is_implicit() {
        // An implicit table has no header, and `key = []` needs one to sit under.
        parent.set_implicit(false);
        parent.set_position(first_record.or(Some(end)));
    }
    match parent.get_mut(T::KEY) {
        Some(Item::Value(Value::Array(array))) => array.clear(),
        Some(Item::Value(_)) => return Err(not_a_list::<T>()),
        _ => {
            parent.remove(T::KEY);
            parent.insert(T::KEY, Item::Value(Value::Array(Array::new())));
        }
    }
    Ok(())
}

/// Rewrites `[[table.key]]`. Every table gets one position, the first old table's (or
/// `fallback`), so they print together in list order: the printer sorts tables by position
/// and keeps the list order among equal ones.
fn rewrite_tables<T: Record>(tables: &mut ArrayOfTables, records: &[T], fallback: isize) {
    let position = tables.iter().find_map(Table::position).unwrap_or(fallback);
    let mut old: Vec<Option<Table>> = tables.iter().cloned().map(Some).collect();
    tables.clear();
    for record in records {
        let mut table = take_matching(&mut old, record, |table| T::parse(table))
            .unwrap_or_else(|| record.table());
        table.set_position(Some(position));
        tables.push(table);
    }
}

/// One entry of an inline list with the text around it split by owner.
///
/// `toml_edit` gives everything between a comma and the next entry to the next entry, so in
/// `{ .. },  # note` the note belongs to the entry below. Users mean the entry on the same
/// line, so the text up to the first line break goes with the entry before it.
#[derive(Debug)]
struct Entry {
    value: Value,
    /// From the first line break up to the entry: comment lines above it and its indent.
    lead: String,
    /// The rest of the entry's line after its comma, such as `  # make -j everything`.
    tail: String,
}

/// Splits `raw` at its first line break: what stays on the line above, and the rest.
fn split_line(raw: &str) -> (&str, &str) {
    match raw.find('\n') {
        Some(at) => raw.split_at(at),
        None => ("", raw),
    }
}

fn raw_prefix(value: &Value) -> &str {
    value
        .decor()
        .prefix()
        .and_then(|raw| raw.as_str())
        .unwrap_or("")
}

/// Rewrites `key = [ ... ]`. Kept entries take their comments along, and new entries take
/// the indent of the first old one, so a list written one entry per line stays that way.
fn rewrite_inline<T: Record>(array: &mut Array, records: &[T]) {
    let trailing = array.trailing().as_str().unwrap_or("").to_owned();
    let values: Vec<Value> = array.iter().cloned().collect();
    let opening = values
        .first()
        .map_or("", |first| split_line(raw_prefix(first)).0)
        .to_owned();
    let indent = values.first().and_then(|first| {
        let lead = split_line(raw_prefix(first)).1;
        lead.rfind('\n').map(|at| lead[at..].to_owned())
    });
    let mut old: Vec<Option<Entry>> = values
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let next = values.get(index + 1).map_or(trailing.as_str(), raw_prefix);
            Some(Entry {
                value: value.clone(),
                lead: split_line(raw_prefix(value)).1.to_owned(),
                tail: split_line(next).0.to_owned(),
            })
        })
        .collect();

    array.clear();
    let mut above = opening;
    for record in records {
        let entry = take_matching(&mut old, record, |entry| {
            entry
                .value
                .as_inline_table()
                .and_then(|table| T::parse(table))
        })
        .unwrap_or_else(|| Entry {
            value: Value::InlineTable(record.inline()),
            lead: indent.clone().unwrap_or_else(|| " ".to_owned()),
            tail: String::new(),
        });
        let mut value = entry.value;
        value
            .decor_mut()
            .set_prefix(format!("{above}{}", entry.lead));
        array.push_formatted(value);
        above = entry.tail;
    }
    array.set_trailing(format!("{above}{}", split_line(&trailing).1));
}

/// Takes the first unused old entry that reads as `record`.
fn take_matching<E, T: Record>(
    old: &mut [Option<E>],
    record: &T,
    read: impl Fn(&E) -> Option<T>,
) -> Option<E> {
    let index = old
        .iter()
        .position(|entry| entry.as_ref().and_then(&read).as_ref() == Some(record))?;
    old[index].take()
}
