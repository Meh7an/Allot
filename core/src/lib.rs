//! Pure decision logic: lease ledger, admission, heavy-command classification, history-based
//! estimates, and turning raw machine readings into snapshots.

pub mod admission;
pub mod ancestry;
pub mod automatic;
pub mod benchmark;
pub mod binding;
pub mod classifier;
pub mod explain;
pub mod gaps;
pub mod history;
pub mod idle;
pub mod kill;
pub mod ledger;
pub mod memory;
pub mod meter;
pub mod process;
pub mod resize;
pub mod sampler;
pub mod shell;
#[cfg(test)]
mod test_support;
pub mod unleased;
pub mod work;
