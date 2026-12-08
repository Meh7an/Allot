//! `classifier.rules` as a list of records written whole.

use toml_edit::{Array, TableLike, Value};

use super::records::Record;
use crate::{config::HeavyRule, types::JobClass};

impl Record for HeavyRule {
    const TABLE: &'static str = "classifier";
    const KEY: &'static str = "rules";

    fn parse(table: &dyn TableLike) -> Option<Self> {
        let program = table.get("program")?.as_str()?.to_owned();
        let args = match table.get("args") {
            Some(args) => args
                .as_array()?
                .iter()
                .map(|arg| arg.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()?,
            None => Vec::new(),
        };
        let class_name = table.get("class")?.as_str()?;
        let class = JobClass::ALL
            .into_iter()
            .find(|class| class.as_str() == class_name)?;
        Some(Self {
            program,
            args,
            class,
        })
    }

    /// A rule's keys in the order users write them; `args` is left out when empty.
    fn values(&self) -> Vec<(&'static str, Value)> {
        let mut values = vec![("program", Value::from(self.program.as_str()))];
        if !self.args.is_empty() {
            let args: Array = self.args.iter().map(String::as_str).collect();
            values.push(("args", Value::Array(args)));
        }
        values.push(("class", Value::from(self.class.as_str())));
        values
    }
}
