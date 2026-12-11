mod csv;

pub use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

#[derive(PartialEq, Eq, PartialOrd, Ord, Copy, Clone, Hash, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TxId(u32);

impl From<u32> for TxId {
    fn from(value: u32) -> Self {
        TxId(value)
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Copy, Clone, Hash, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ClientId(u16);

impl From<u16> for ClientId {
    fn from(value: u16) -> Self {
        ClientId(value)
    }
}

#[derive(PartialEq, Debug)]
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
