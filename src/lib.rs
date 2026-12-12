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
/// resulting accounts to `output` and reports every record that does not
/// parse on `diagnostics`. A transaction that the engine rejects is ignored
/// without a report. A failure to read `input` ends the run with an error.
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

    for transaction in csv::parse_transactions(input)? {
        match transaction {
            Ok(transaction) => {
                // We ignore the errors to not stop processing; the golden example
                // shows that we're expected to do that and present a full output
                let _ = engine.process(transaction);
            }
            Err(e) if e.is_io_error() => return Err(e),
            Err(e) => {
                // A report that cannot be written must not stop the run
                let _ = writeln!(diagnostics, "Error parsing row: {e}");
            }
        }
    }

    let accounts = engine.account_entries().map(csv::ClientAccount::from);
    csv::write_accounts(output, accounts)
}

#[cfg(test)]
mod tests {
    use std::io::{self, Read};

    /// An input that cannot be read, such as a directory.
    struct Unreadable;

    impl Read for Unreadable {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("unreadable"))
        }
    }

    #[test]
    fn only_a_row_that_does_not_parse_is_reported() {
        // An unknown type, then a withdrawal that the engine rejects
        let input = "type,client,tx,amount\nrefund,1,1,5\nwithdrawal,1,2,5\n".as_bytes();
        let mut diagnostics = Vec::new();

        let result = super::run(input, io::sink(), &mut diagnostics);

        assert!(result.is_ok());
        let diagnostics = String::from_utf8_lossy(&diagnostics);
        assert_eq!(diagnostics.lines().count(), 1);
        assert!(diagnostics.contains("refund"));
    }

    #[test]
    fn a_failed_report_does_not_stop_the_run() {
        struct Closed;

        impl io::Write for Closed {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::other("closed"))
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let input = "type,client,tx,amount\nrefund,1,1,5\ndeposit,1,2,5\n".as_bytes();
        let mut output = Vec::new();

        let result = super::run(input, &mut output, Closed);

        assert!(result.is_ok());
        assert!(String::from_utf8_lossy(&output).contains("1,5,0,5,false"));
    }

    #[test]
    fn a_damaged_header_fails_the_run() {
        // With the columns in another order, a reader without its header
        // would credit client 100
        let input = b"type,tx,client,amount\xff\ndeposit,100,1,7\n".as_slice();
        let mut output = Vec::new();

        let result = super::run(input, &mut output, io::sink());

        assert!(result.is_err());
        assert!(output.is_empty());
    }

    #[test]
    fn an_unreadable_input_fails_the_run() {
        let mut output = Vec::new();

        let result = super::run(Unreadable, &mut output, io::sink());

        assert!(result.is_err());
        assert!(output.is_empty());
    }

    #[test]
    fn a_read_failure_after_valid_rows_fails_the_run() {
        let input = "type,client,tx,amount\ndeposit,1,1,5\n".as_bytes();
        let mut output = Vec::new();

        let result = super::run(input.chain(Unreadable), &mut output, io::sink());

        assert!(result.is_err());
        assert!(output.is_empty());
    }
}
