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
        Some(Self { job, cores })
    }

    fn values(&self) -> Vec<(&'static str, Value)> {
        vec![
            ("job", Value::from(self.job.as_str())),
            ("cores", Value::from(f64::from(self.cores))),
        ]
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
