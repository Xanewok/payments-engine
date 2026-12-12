//! Core types and definitions.
use std::fmt;

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

#[derive(thiserror::Error, Debug)]
pub enum AmountError {
    #[error("amount parsed is negative")]
    Negative,
    #[error("a given number is too precise (more than 4 digits)")]
    TooPrecise,
    #[error("not an exact decimal number: {0}")]
    Inexact(#[from] rust_decimal::Error),
    #[error("an amount cannot contain an underscore")]
    Underscore,
}

/// A non-negative fixed precision number.
#[derive(Debug, Clone, Copy, PartialEq, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct Amount(Decimal);

impl TryFrom<String> for Amount {
    type Error = AmountError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        // `Decimal` would read it as a separator of digits
        if text.contains('_') {
            return Err(AmountError::Underscore);
        }

        // `from_str` rounds a number with more digits than `Decimal` holds;
        // `from_str_exact` fails, so the precision check sees the real input
        Amount::try_from(Decimal::from_str_exact(&text)?)
    }
}

impl TryFrom<Decimal> for Amount {
    type Error = AmountError;

    fn try_from(mut value: Decimal) -> Result<Self, Self::Error> {
        // Be extra nice and accept possibly more trailing zeroes
        value = value.normalize();

        if value.scale() > 4 {
            Err(AmountError::TooPrecise)
        } else if value < Decimal::ZERO {
            Err(AmountError::Negative)
        } else {
            Ok(Amount(value))
        }
    }
}

impl From<Amount> for Decimal {
    fn from(value: Amount) -> Self {
        value.0
    }
}

impl From<u64> for Amount {
    fn from(value: u64) -> Self {
        Amount(Decimal::from(value))
    }
}

/// A newtype identifying a globally unique transaction (fits in `u32`).
#[derive(PartialEq, Eq, PartialOrd, Ord, Copy, Clone, Hash, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TxId(pub u32);

impl From<u32> for TxId {
    fn from(value: u32) -> Self {
        TxId(value)
    }
}

impl fmt::Display for TxId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

/// A newtype identifying a unique client (fits in `u16`).
#[derive(PartialEq, Eq, PartialOrd, Ord, Copy, Clone, Hash, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ClientId(pub u16);

impl From<u16> for ClientId {
    fn from(value: u16) -> Self {
        ClientId(value)
    }
}

impl fmt::Display for ClientId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

#[derive(PartialEq, Debug, Hash, Clone)]
pub enum Transaction {
    /// A deposit is a credit to the client's asset account, meaning it should
    /// increase the available and total funds of the client account.
    Deposit {
        client: ClientId,
        tx: TxId,
        amount: Amount,
    },
    /// A withdraw is a debit to the client's asset account, meaning it should
    /// decrease the available and total funds of the client account
    Withdrawal {
        client: ClientId,
        tx: TxId,
        amount: Amount,
    },
    /// A dispute represents a client's claim that a transaction was erroneous
    /// and should be reversed.
    Dispute { client: ClientId, tx: TxId },
    /// A resolve represents a resolution to a dispute, releasing the associated
    /// held funds.
    Resolve { client: ClientId, tx: TxId },
    /// A chargeback is the final state of a dispute and represents the client
    /// reversing a transaction.
    Chargeback { client: ClientId, tx: TxId },
}

impl Transaction {
    pub fn client(&self) -> ClientId {
        match self {
            Transaction::Deposit { client, .. } => *client,
            Transaction::Withdrawal { client, .. } => *client,
            Transaction::Dispute { client, .. } => *client,
            Transaction::Resolve { client, .. } => *client,
            Transaction::Chargeback { client, .. } => *client,
        }
    }

    /// The amount credited for a client as part of a given transaction, if it
    /// is a deposit transaction.
    pub fn deposit_amount(&self) -> Option<Amount> {
        match self {
            Transaction::Deposit { amount, .. } => Some(*amount),
            Transaction::Withdrawal { .. }
            | Transaction::Dispute { .. }
            | Transaction::Resolve { .. }
            | Transaction::Chargeback { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn amount(text: &str) -> Result<Amount, AmountError> {
        Amount::try_from(text.parse::<Decimal>().unwrap())
    }

    #[test]
    fn amount_accepts_zero_and_up_to_four_decimal_places() {
        amount("0").unwrap();
        amount("12.3456").unwrap();
    }

    #[test]
    fn amount_ignores_trailing_zeros() {
        assert_eq!(amount("1.50000").unwrap(), amount("1.5").unwrap());
    }

    #[test]
    fn amount_rejects_a_negative_value() {
        assert!(matches!(amount("-0.0001"), Err(AmountError::Negative)));
    }

    #[test]
    fn amount_reads_text_like_a_decimal() {
        for (text, same) in [
            ("1.50000", "1.5"),
            ("10.0", "10"),
            (".0", "0"),
            (".5", "0.5"),
        ] {
            assert_eq!(
                Amount::try_from(text.to_string()).unwrap(),
                amount(same).unwrap()
            );
        }
    }

    #[test]
    fn amount_rejects_an_underscore() {
        assert!(matches!(
            Amount::try_from("1_000".to_string()),
            Err(AmountError::Underscore)
        ));
    }

    #[test]
    fn amount_rejects_text_that_decimal_cannot_hold_exactly() {
        for text in [
            "1.00000000000000000000000000001",
            "-0.00000000000000000000000000001",
            "7922816251426433759354395.03354",
        ] {
            assert!(Amount::try_from(text.to_string()).is_err(), "{text}");
        }
    }

    #[test]
    fn amount_rejects_more_than_four_decimal_places() {
        assert!(matches!(amount("0.00001"), Err(AmountError::TooPrecise)));
    }
}
