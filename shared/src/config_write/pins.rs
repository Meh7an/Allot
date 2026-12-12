//! `resize.pins` as a list of records written whole.

use toml_edit::{DocumentMut, TableLike, Value};

use super::{
    edit::NotATable,
    records::{self, Record},
};
use crate::config::ResizePin;

impl Record for ResizePin {
    const TABLE: &'static str = "resize";
    const KEY: &'static str = "pins";

    fn parse(table: &dyn TableLike) -> Option<Self> {
        let job = table.get("job")?.as_str()?.to_owned();
        let cores = table.get("cores")?;
        // Narrowed as serde reads the file: a pin's cores are an f32.
        let cores = cores
            .as_float()
            .or_else(|| cores.as_integer().map(|whole| whole as f64))? as f32;
        let ram_mb = match table.get("ram_mb") {
            Some(ram_mb) => Some(u64::try_from(ram_mb.as_integer()?).ok()?),
            None => None,
        };
        Some(Self { job, cores, ram_mb })
    }

    fn values(&self) -> Vec<(&'static str, Value)> {
        let mut values = vec![
            ("job", Value::from(self.job.as_str())),
            ("cores", Value::from(f64::from(self.cores))),
        ];
        // TOML integers are i64; a larger value is no machine's RAM.
        if let Some(ram_mb) = self.ram_mb {
            values.push((
                "ram_mb",
                Value::from(i64::try_from(ram_mb).unwrap_or(i64::MAX)),
            ));
        }
        values
    }
}

/// Writes `pins` as the whole `resize.pins` list; an empty list removes the key, as no pin is
/// the default.
///
/// # Errors
///
/// [`NotATable`] when `resize` is not a table, or `resize.pins` is neither tables nor an array.
pub(super) fn set(doc: &mut DocumentMut, pins: &[ResizePin]) -> Result<(), NotATable> {
    if pins.is_empty() {
        records::reset::<ResizePin>(doc);
        return Ok(());
    }
    records::set(doc, pins)
}
