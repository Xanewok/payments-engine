//! Payment engine and ledger.

use std::collections::{BTreeMap, HashMap};

use rust_decimal::Decimal;

use crate::{ClientId, Transaction, TxId};

/// The client account - the balance available, held and whether it's locked.
#[derive(Default, Debug, Clone, PartialEq)]
pub struct Account {
    available: Decimal,
    // Never negative: only a started dispute adds to it, and the resolve or
    // the chargeback of that dispute takes the same amount away
    held: Decimal,
    locked: bool,
}

impl Account {
    /// Total funds available for trading, staking etc.
    pub fn available(&self) -> Decimal {
        self.available
    }

    /// The total funds that are held for dispute
    pub fn held(&self) -> Decimal {
        self.held
    }

    /// Total funds available and including being held
    pub fn total(&self) -> Decimal {
        // Exact and free of overflow: the total stays within `BALANCE_LIMIT`
        self.available + self.held
    }

    /// Whether the account is locked (transfers are frozen)
    pub fn locked(&self) -> bool {
        self.locked
    }

    fn deposit(&mut self, amount: Decimal) -> Result<(), ProcessError> {
        if self.locked {
            return Err(ProcessError::AccountFrozen);
        }

        // The total is a balance too, and it must stay within the limit
        add(self.total(), amount)?;
        self.available = add(self.available, amount)?;

        Ok(())
    }

    fn withdraw(&mut self, amount: Decimal) -> Result<(), ProcessError> {
        if self.locked {
            return Err(ProcessError::AccountFrozen);
        }

        // This also rejects every withdrawal while the balance is negative
        if self.available < amount {
            return Err(ProcessError::NotEnoughBalance);
        }

        self.available -= amount;

        Ok(())
    }

    fn hold(&mut self, amount: Decimal) -> Result<(), ProcessError> {
        // NOTE: It's entirely possible that a disputed deposit
        // can exceed the current balance.
        let available = add(self.available, -amount)?;
        let held = add(self.held, amount)?;

        // Make sure to change state in a lockstep, if no overflow errors
        (self.available, self.held) = (available, held);

        Ok(())
    }

    fn release(&mut self, amount: Decimal) -> Result<(), ProcessError> {
        let available = add(self.available, amount)?;
        let held = add(self.held, -amount)?;

        (self.available, self.held) = (available, held);

        Ok(())
    }

    fn chargeback(&mut self, amount: Decimal) -> Result<(), ProcessError> {
        self.held = add(self.held, -amount)?;
        self.locked = true;

        Ok(())
    }
}

/// The largest balance at which four decimal places are exact: the whole
/// 96-bit mantissa of [`Decimal`], read with a scale of four. Past it,
/// `Decimal` arithmetic rounds decimal places away without an error.
const BALANCE_LIMIT: Decimal = Decimal::from_parts(u32::MAX, u32::MAX, u32::MAX, false, 4);

/// Changes a balance, which must stay within [`BALANCE_LIMIT`] on both sides
/// of zero.
fn add(balance: Decimal, change: Decimal) -> Result<Decimal, ProcessError> {
    balance
        .checked_add(change)
        .filter(|balance| balance.abs() <= BALANCE_LIMIT)
        .ok_or(ProcessError::Overflow)
}

/// Represents a dispute status for a transaction.
///
/// A dispute can be started, holding the associated funds and released once
/// resolved. The funds of a previously resolved transaction can be disputed again.
/// However, a finalized dispute is final and freezes an account immediately
/// after reverting the associated transaction.
/// ```mermaid
/// stateDiagram-v2
///    [*] --> Started
///
///    Started --> Resolved
///    Resolved --> Started
///    Started --> Finalized
///    Finalized --> [*]
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dispute {
    Started,
    Resolved,
    Finalized,
}

/// The main payment engine.
#[derive(Default, Debug)]
pub struct Engine {
    // Ordered, so that every run lists the accounts in the same order
    accounts: BTreeMap<ClientId, Account>,
    // Accepted deposits and withdrawals: a later row with the same id is
    // compared with these, and a dispute looks its deposit up here
    transactions: HashMap<TxId, Transaction>,
    disputes: HashMap<TxId, Dispute>,
}

impl Engine {
    /// Returns current client accounts including their balance and state.
    pub fn account_entries(&self) -> impl Iterator<Item = (&ClientId, &Account)> {
        self.accounts.iter()
    }

    /// Returns the account of a client, if any transaction named that client.
    pub fn account(&self, client: ClientId) -> Option<&Account> {
        self.accounts.get(&client)
    }

    /// Returns the dispute state of a transaction, if it was ever disputed.
    pub fn dispute(&self, tx: TxId) -> Option<Dispute> {
        self.disputes.get(&tx).copied()
    }
}

#[derive(thiserror::Error, Debug)]
pub enum ProcessError {
    #[error("Adding balance has overflown")]
    Overflow,
    #[error("Not enough balance")]
    NotEnoughBalance,
    #[error("the account is frozen")]
    AccountFrozen,
    #[error("unknown transaction id")]
    UnknownTxId,
    #[error("transaction id {tx} differs from processed one")]
    TransactionNotIdentical { tx: TxId },
    #[error("dispute already finalized")]
    DisputeAlreadyFinalized,
    #[error("transaction not disputed")]
    NotDisputed,
    #[error("not a deposit")]
    NotDeposit,
    #[error("client provided does not match one in a referred transaction")]
    MismatchedClient,
}

/// Whether a transaction was processed freshly or was it processed before.
#[derive(Debug, Clone, Copy)]
pub enum Processed {
    Freshly,
    Previously,
}

impl Engine {
    pub fn new() -> Engine {
        Engine::default()
    }

    /// Processes a transaction.
    ///
    /// The transaction processing is idempotent - once a deposit or withdrawal
    /// with a given ID is applied, attempting to process it again is a no-op.
    /// So is a dispute, resolve or chargeback that asks for the state its
    /// dispute is already in.
    pub fn process(&mut self, transaction: Transaction) -> Result<Processed, ProcessError> {
        // The amount of the deposit that a dispute row names. Only the client
        // who made the deposit may dispute it
        let disputed_deposit = |client: ClientId, tx: TxId| {
            let original = self.transactions.get(&tx);
            let original = original.ok_or(ProcessError::UnknownTxId)?;

            if original.client() != client {
                return Err(ProcessError::MismatchedClient);
            }

            original.deposit_amount().ok_or(ProcessError::NotDeposit)
        };

        // For previously unreferenced clients we always create a new record
        let account = self.accounts.entry(transaction.client()).or_default();

        match transaction {
            Transaction::Deposit { tx, amount, .. } => {
                match self.transactions.get(&tx) {
                    Some(prev) if *prev == transaction => return Ok(Processed::Previously),
                    Some(..) => return Err(ProcessError::TransactionNotIdentical { tx }),
                    None => {}
                }

                account.deposit(amount.into())?;

                self.transactions.insert(tx, transaction);
            }
            Transaction::Withdrawal { tx, amount, .. } => {
                match self.transactions.get(&tx) {
                    Some(prev) if *prev == transaction => return Ok(Processed::Previously),
                    Some(..) => return Err(ProcessError::TransactionNotIdentical { tx }),
                    None => {}
                }

                account.withdraw(amount.into())?;

                self.transactions.insert(tx, transaction);
            }
            Transaction::Dispute { client, tx } => {
                let amount = disputed_deposit(client, tx)?;

                match self.disputes.get(&tx) {
                    Some(Dispute::Started) => return Ok(Processed::Previously),
                    Some(Dispute::Finalized) => return Err(ProcessError::DisputeAlreadyFinalized),
                    None | Some(Dispute::Resolved) => {
                        account.hold(amount.into())?;

                        self.disputes.insert(tx, Dispute::Started);
                    }
                }
            }
            Transaction::Resolve { client, tx } => {
                let amount = disputed_deposit(client, tx)?;

                match self.disputes.get(&tx) {
                    Some(Dispute::Resolved) => return Ok(Processed::Previously),
                    Some(Dispute::Finalized) => return Err(ProcessError::DisputeAlreadyFinalized),
                    None => return Err(ProcessError::NotDisputed),
                    Some(Dispute::Started) => {
                        account.release(amount.into())?;

                        self.disputes.insert(tx, Dispute::Resolved);
                    }
                }
            }
            Transaction::Chargeback { client, tx } => {
                let amount = disputed_deposit(client, tx)?;

                match self.disputes.get(&tx) {
                    Some(Dispute::Finalized) => return Ok(Processed::Previously),
                    None | Some(Dispute::Resolved) => return Err(ProcessError::NotDisputed),
                    Some(Dispute::Started) => {
                        account.chargeback(amount.into())?;

                        self.disputes.insert(tx, Dispute::Finalized);
                    }
                }
            }
        }

        Ok(Processed::Freshly)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    macro_rules! tx {
        ($kind:ident, $client:expr, $tx: expr, $amount: expr) => {
            Transaction::$kind {
                client: ($client).into(),
                tx: ($tx).into(),
                amount: ($amount).into(),
            }
        };
    }

    #[test]
    fn idempotent() -> anyhow::Result<()> {
        let mut engine = Engine::default();

        engine.process(tx!(Deposit, 1, 1, 1))?;
        engine.process(tx!(Deposit, 1, 1, 1))?;
        engine.process(tx!(Withdrawal, 1, 1, 1)).unwrap_err();
        engine.process(tx!(Deposit, 2, 1, 1)).unwrap_err();
        engine.process(tx!(Deposit, 1, 1, 3)).unwrap_err();

        assert_eq!(
            engine.account(ClientId(1)).map(Account::available),
            Some(Decimal::from(1))
        );

        Ok(())
    }
}
