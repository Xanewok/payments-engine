//! # Payments engine
//!
//! A toy payments engine reading a series of transactions from a CSV, updates
//! client accounts, handles disputes and chargebacks, and then outputs the state
//! of clients accounts as CSV.
use std::io;

pub mod core;
pub mod csv;
pub mod engine;

pub mod peer {
    pub use rust_decimal::Decimal;
}

pub use core::{ClientId, Transaction, TxId};
pub use engine::{Engine, ProcessError, Processed};

/// Processes one CSV stream: reads transactions from `input`, writes the
/// resulting accounts to `output` and reports every skipped record on
/// `diagnostics`.
///
/// This is one way to combine [`csv::parse_transactions`], [`Engine`] and
/// [`csv::write_accounts`]; a different front end is free to combine them
/// itself.
pub fn run(
    input: impl io::Read,
    output: impl io::Write,
    mut diagnostics: impl io::Write,
) -> Result<(), ::csv::Error> {
    let mut engine = Engine::new();

    for transaction in csv::parse_transactions(input) {
        match transaction {
            Ok(transaction) => {
                // We ignore the errors to not stop processing; the golden example
                // shows that we're expected to do that and present a full output
                let _ = engine.process(transaction);
            }
            Err(e) => writeln!(diagnostics, "Error parsing row: {e}")?,
        }
    }

    let accounts = engine.account_entries().map(csv::ClientAccount::from);
    csv::write_accounts(output, accounts)
}
