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

impl From<(ClientId, &Account)> for ClientAccount {
    fn from((client, account): (ClientId, &Account)) -> Self {
        ClientAccount {
            client,
            available: account.available(),
            held: account.held(),
            total: account.total(),
            locked: account.locked(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::str::FromStr;

    #[test]
    fn smoke_test() {
        let case: &str = "type, client, tx, amount
deposit, 1, 1, 1.0
deposit, 2, 2, 2.0
deposit, 1, 3, 2.0
withdrawal, 1, 4, 1.5
withdrawal, 2, 5, 3.0
dispute, 2, 1
";

        let mut reader = csv::ReaderBuilder::new()
            .trim(csv::Trim::All)
            .flexible(true) // allow missing trailing comma in rows for `amount`
            .from_reader(Cursor::new(case));

        let deserialized: Vec<super::Transaction> =
            reader.deserialize().collect::<Result<Vec<_>, _>>().unwrap();

        assert_eq!(
            deserialized,
            vec![
                Transaction(crate::Transaction::Deposit {
                    client: ClientId(1),
                    tx: TxId(1),
                    amount: 1.into()
                }),
                Transaction(crate::Transaction::Deposit {
                    client: ClientId(2),
                    tx: TxId(2),
                    amount: 2.into()
                }),
                Transaction(crate::Transaction::Deposit {
                    client: ClientId(1),
                    tx: TxId(3),
                    amount: 2.into()
                }),
                Transaction(crate::Transaction::Withdrawal {
                    client: ClientId(1),
                    tx: TxId(4),
                    amount: Decimal::from_str("1.5").unwrap().try_into().unwrap()
                }),
                Transaction(crate::Transaction::Withdrawal {
                    client: ClientId(2),
                    tx: TxId(5),
                    amount: 3.into()
                }),
                Transaction(crate::Transaction::Dispute {
                    client: ClientId(2),
                    tx: TxId(1),
                }),
            ]
        );
    }
}
