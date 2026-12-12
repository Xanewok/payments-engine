use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

#[derive(PartialEq, Eq, PartialOrd, Ord, Copy, Clone, Hash, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TxId(pub u32);

impl From<u32> for TxId {
    fn from(value: u32) -> Self {
        TxId(value)
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Copy, Clone, Hash, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ClientId(pub u16);

impl From<u16> for ClientId {
    fn from(value: u16) -> Self {
        ClientId(value)
    }
}

#[derive(PartialEq, Debug, Hash)]
pub enum Transaction {
    /// A deposit is a credit to the client's asset account, meaning it should
    /// increase the available and total funds of the client account.
    Deposit {
        client: ClientId,
        tx: TxId,
        amount: Decimal,
    },
    /// A withdraw is a debit to the client's asset account, meaning it should
    /// decrease the available and total funds of the client account
    Withdrawal {
        client: ClientId,
        tx: TxId,
        amount: Decimal,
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
    /// is a transfer transaction.
    pub fn credit_amount(&self) -> Option<Decimal> {
        match self {
            Transaction::Deposit { amount, .. } => Some(*amount),
            Transaction::Withdrawal { amount, .. } => Some(-*amount),
            Transaction::Dispute { .. }
            | Transaction::Resolve { .. }
            | Transaction::Chargeback { .. } => None,
        }
    }
}
