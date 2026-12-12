/// # Payments engine
///
/// A toy payments engine reading a series of transactions from a CSV, updates
/// client accounts, handles disputes and chargebacks, and then outputs the state
/// of clients accounts as CSV.
pub mod core;
pub mod csv;
pub mod engine;

pub mod peer {
    pub use rust_decimal::Decimal;
}

pub use core::{ClientId, Transaction, TxId};
pub use engine::{Engine, ProcessError, Processed};
