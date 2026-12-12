//! CSV parsing facilities.
use std::io;

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::{ClientId, TxId, core::Amount, engine::Account};

/// Transaction type as written in CSV.
/// Legal values are:
/// - `deposit`
/// - `withdrawal`
/// - `dispute`
/// - `resolve`
/// - `chargeback`
#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum TransactionType {
    Deposit,
    Withdrawal,
    Dispute,
    Resolve,
    Chargeback,
}

/// A CSV row denoting a transaction.
#[derive(Debug, Deserialize, PartialEq)]
pub struct TransactionRow {
    pub r#type: TransactionType,
    pub client: ClientId,
    pub tx: TxId,
    pub amount: Option<Amount>,
}

#[derive(thiserror::Error, Debug)]
pub enum RowConversionError {
    #[error("missing amount field for transaction kind")]
    MissingTxAmount,
    #[error("unexpected amount field for transaction kind")]
    UnexpectedAmount(Amount),
}

/// A newtype around [`Transaction`](super::Transaction) that deserializes from
/// CSV row entries.
// Not implemented directly on the core type to not tightly-couple its
// deserialization to CSV wire format
#[derive(Deserialize, PartialEq, Debug)]
#[serde(try_from = "TransactionRow")]
pub struct Transaction(pub super::Transaction);

impl Transaction {
    pub fn into_inner(self) -> super::Transaction {
        self.0
    }
}

impl TryFrom<TransactionRow> for Transaction {
    type Error = RowConversionError;

    fn try_from(row: TransactionRow) -> Result<Self, Self::Error> {
        let (r#type, amount) = (row.r#type, row.amount);
        let (client, tx) = (row.client, row.tx);

        use super::Transaction as Super;
        use TransactionType as Type;

        Ok(Transaction(match (r#type, amount) {
            (Type::Deposit, Some(amount)) => Super::Deposit { client, tx, amount },
            (Type::Withdrawal, Some(amount)) => Super::Withdrawal { client, tx, amount },
            (Type::Dispute, None) => Super::Dispute { client, tx },
            (Type::Resolve, None) => Super::Resolve { client, tx },
            (Type::Chargeback, None) => Super::Chargeback { client, tx },
            (Type::Deposit, None) => Err(RowConversionError::MissingTxAmount)?,
            (Type::Withdrawal, None) => Err(RowConversionError::MissingTxAmount)?,
            (Type::Dispute, Some(amount)) => Err(RowConversionError::UnexpectedAmount(amount))?,
            (Type::Resolve, Some(amount)) => Err(RowConversionError::UnexpectedAmount(amount))?,
            (Type::Chargeback, Some(amount)) => Err(RowConversionError::UnexpectedAmount(amount))?,
        }))
    }
}

#[derive(Debug, Serialize)]
pub struct ClientAccount {
    pub client: ClientId,
    pub available: Decimal,
    pub held: Decimal,
    pub total: Decimal,
    pub locked: bool,
}

impl From<(&ClientId, &Account)> for ClientAccount {
    fn from((client, account): (&ClientId, &Account)) -> Self {
        ClientAccount {
            client: *client,
            // Normalized, so that a sum such as `0.5 + 0.5` is written as `1`
            available: account.available().normalize(),
            held: account.held().normalize(),
            total: account.total().normalize(),
            locked: account.locked(),
        }
    }
}

/// Reads transactions lazily, one per CSV record.
///
/// A record that is not a valid transaction yields an error and does not end
/// the iteration. A failure to read `input` yields an error and ends it. A
/// header that cannot be read is an error of the whole stream.
pub fn parse_transactions(
    input: impl io::Read,
) -> Result<impl Iterator<Item = Result<super::Transaction, ::csv::Error>>, ::csv::Error> {
    let mut reader = ::csv::ReaderBuilder::new()
        .trim(::csv::Trim::All)
        // allow missing trailing comma in rows for `amount`; fields past the
        // header are ignored
        .flexible(true)
        .from_reader(input);

    // Without its header the reader would map the columns by position
    reader.headers()?;

    Ok(reader
        .into_deserialize::<Transaction>()
        .map(|row| row.map(Transaction::into_inner)))
}

/// Writes one CSV record per account, in the order given.
pub fn write_accounts(
    output: impl io::Write,
    accounts: impl IntoIterator<Item = ClientAccount>,
) -> Result<(), ::csv::Error> {
    let mut writer = ::csv::WriterBuilder::new()
        .has_headers(false)
        .from_writer(output);
    // Written by hand, so that a result without accounts still has its header
    writer.write_record(["client", "available", "held", "total", "locked"])?;
    for account in accounts {
        writer.serialize(account)?;
    }
    // `Drop` flushes too, but it cannot report a failed write
    writer.flush()?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn amount(text: &str) -> anyhow::Result<Amount> {
        Ok(text.parse::<Decimal>()?.try_into()?)
    }

    // The form with an amount expands to `?`: use it in a test that returns a `Result`
    macro_rules! tx {
        ($kind:ident, $client:expr, $tx:expr) => {
            crate::Transaction::$kind {
                client: ClientId($client),
                tx: TxId($tx),
            }
        };
        ($kind:ident, $client:expr, $tx:expr, $amount:expr) => {
            crate::Transaction::$kind {
                client: ClientId($client),
                tx: TxId($tx),
                amount: amount($amount)?,
            }
        };
    }

    /// Parses `rows` under the usual header, up to the first invalid row.
    fn parse(rows: &str) -> Result<Vec<crate::Transaction>, csv::Error> {
        parse_transactions(format!("type,client,tx,amount\n{rows}").as_bytes())?.collect()
    }

    #[test]
    fn parses_every_kind() -> anyhow::Result<()> {
        let parsed = parse(
            "deposit,6,1,12.5\n\
             withdrawal,6,2,0.0001\n\
             dispute,6,1,\n\
             resolve,6,1,\n\
             chargeback,6,1,\n",
        )?;

        assert_eq!(
            parsed,
            vec![
                tx!(Deposit, 6, 1, "12.5"),
                tx!(Withdrawal, 6, 2, "0.0001"),
                tx!(Dispute, 6, 1),
                tx!(Resolve, 6, 1),
                tx!(Chargeback, 6, 1),
            ]
        );

        Ok(())
    }

    #[test]
    fn accepts_spaces_and_a_missing_last_field() -> anyhow::Result<()> {
        let input = "type, client, tx, amount\n deposit , 3 , 9 , 1.50 \ndispute, 3, 9\n";
        let parsed = parse_transactions(input.as_bytes())?.collect::<Result<Vec<_>, _>>()?;

        assert_eq!(parsed, vec![tx!(Deposit, 3, 9, "1.5"), tx!(Dispute, 3, 9)]);

        Ok(())
    }

    #[test]
    fn rejects_an_amount_on_the_wrong_kind_of_row() {
        for (row, message) in [
            ("deposit,1,1,", "missing amount"),
            ("withdrawal,1,1", "missing amount"),
            ("dispute,1,1,5", "unexpected amount"),
            ("resolve,1,1,5", "unexpected amount"),
            ("chargeback,1,1,5", "unexpected amount"),
        ] {
            let error = parse(row).unwrap_err().to_string();
            assert!(error.contains(message), "{row}: {error}");
        }
    }

    #[test]
    fn a_bad_record_does_not_end_the_iteration() -> anyhow::Result<()> {
        let input = "type,client,tx,amount\ndeposit,1,1,5\nrefund,1,2,5\ndeposit,1,3,5\n";
        let parsed: Vec<_> = parse_transactions(input.as_bytes())?.collect();

        assert!(matches!(parsed.as_slice(), [Ok(_), Err(_), Ok(_)]));

        Ok(())
    }

    struct Full;

    impl io::Write for Full {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("full"))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_failed_write_is_an_error() {
        assert!(write_accounts(Full, []).is_err());
    }

    #[test]
    fn writes_one_record_per_account() -> anyhow::Result<()> {
        let accounts = [
            ClientAccount {
                client: ClientId(7),
                available: "1.5".parse()?,
                held: "2".parse()?,
                total: "3.5".parse()?,
                locked: false,
            },
            ClientAccount {
                client: ClientId(3),
                available: "-0.0001".parse()?,
                held: "0".parse()?,
                total: "-0.0001".parse()?,
                locked: true,
            },
        ];

        let mut output = Vec::new();
        write_accounts(&mut output, accounts)?;

        assert_eq!(
            String::from_utf8(output)?,
            "client,available,held,total,locked\n7,1.5,2,3.5,false\n3,-0.0001,0,-0.0001,true\n"
        );

        Ok(())
    }
}
