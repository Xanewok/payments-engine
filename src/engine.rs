/// Payment engine and ledger.
use std::collections::{BTreeMap, HashMap};

use rust_decimal::Decimal;

use crate::{ClientId, Transaction, TxId};

#[derive(Default, Debug, Clone, PartialEq)]
/// The client account - the balance available, held and whether it's locked.
pub struct Account {
    // Total funds available for trading (total - held)
    available: Decimal,
    /// The total funds that are held for dispute (total - available)
    held: Decimal,
    /// Whether the account is locked. An account is locked if a charge back occurs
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
        self.available + self.held
    }

    /// Whether the account is locked (transfers are frozen)
    pub fn locked(&self) -> bool {
        self.locked
    }
}

/// Represents a dispute status for a transaction.
///
/// A dispute can be started, holding the associated funds and released once
/// resolved. A funds for a previously resolved transaction can be disputed again.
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
    /// The transaction processing is idempotent - once a transaction with
    /// a given ID is processed, attempting to process it again is a no-op.
    pub fn process(&mut self, tx: impl Into<Transaction>) -> Result<Processed, ProcessError> {
        let transaction = tx.into();

        // For previously unreferenced clients we always create a new record
        let account = self.accounts.entry(transaction.client()).or_default();

        match transaction {
            Transaction::Deposit { tx, amount, .. } => {
                // Idempotence: Treat the previously applied tx iff it's identical
                match self.transactions.get(&tx) {
                    Some(prev) if *prev == transaction => return Ok(Processed::Previously),
                    Some(..) => return Err(ProcessError::TransactionNotIdentical { tx }),
                    _ => {}
                }

                if account.locked {
                    return Err(ProcessError::AccountFrozen);
                }

                account.available = account
                    .available
                    .checked_add(amount.into())
                    .ok_or(ProcessError::Overflow)?;

                // Booking only successful transactions
                self.transactions.insert(tx, transaction);
            }
            Transaction::Withdrawal { tx, amount, .. } => {
                // Idempotence: Treat the previously applied tx iff it's identical
                match self.transactions.get(&tx) {
                    Some(prev) if *prev == transaction => return Ok(Processed::Previously),
                    Some(..) => return Err(ProcessError::TransactionNotIdentical { tx }),
                    _ => {}
                }

                if account.locked {
                    return Err(ProcessError::AccountFrozen);
                }

                // As specified, fail and don't change the total amount if sufficient
                // available funds; this also works for negative balance.
                if account.available < amount.into() {
                    return Err(ProcessError::NotEnoughBalance);
                }

                account.available -= Decimal::from(amount);

                // Booking only successful transactions
                self.transactions.insert(tx, transaction);
            }
            Transaction::Dispute { client, tx } => {
                let dispute = self.disputes.get(&tx).copied();

                let original = self
                    .transactions
                    .get(&tx)
                    .ok_or(ProcessError::UnknownTxId)?;
                if original.client() != client {
                    return Err(ProcessError::MismatchedClient);
                }

                match dispute {
                    Some(Dispute::Started) => return Ok(Processed::Previously),
                    Some(Dispute::Finalized) => return Err(ProcessError::DisputeAlreadyFinalized),
                    None | Some(Dispute::Resolved) => {
                        let amount = original
                            .deposit_amount()
                            .ok_or(ProcessError::NotDeposit)?
                            .into();

                        // NOTE: It's entirely possible that a disputed debit
                        // can exceed the current balance.
                        #[rustfmt::skip]
                        let (available, held) = (
                            account.available.checked_sub(amount).ok_or(ProcessError::Overflow)?,
                            account.held.checked_add(amount).ok_or(ProcessError::Overflow)?
                        );
                        // Make sure to change state in a lockstep, if no overflow errors
                        account.available = available;
                        account.held = held;

                        self.disputes.insert(tx, Dispute::Started);
                    }
                }
            }
            Transaction::Resolve { client, tx } => {
                let dispute = self.disputes.get(&tx).copied();

                let original = self
                    .transactions
                    .get(&tx)
                    .ok_or(ProcessError::UnknownTxId)?;
                if original.client() != client {
                    return Err(ProcessError::MismatchedClient);
                }

                match dispute {
                    Some(Dispute::Resolved) => return Ok(Processed::Previously),
                    Some(Dispute::Finalized) => return Err(ProcessError::DisputeAlreadyFinalized),
                    None => return Err(ProcessError::NotDisputed),
                    Some(Dispute::Started) => {
                        let amount = original
                            .deposit_amount()
                            .ok_or(ProcessError::NotDeposit)?
                            .into();

                        // Held balance is only modified in process and is only
                        // increased by a `Started` dispute, so it can't ever be
                        // negative.
                        #[rustfmt::skip]
                        let (available, held) = (
                            account.available.checked_add(amount).ok_or(ProcessError::Overflow)?,
                            account.held.checked_sub(amount).ok_or(ProcessError::Overflow)?
                        );
                        // Make sure to change state in a lockstep, if no overflow errors
                        account.available = available;
                        account.held = held;

                        self.disputes.insert(tx, Dispute::Resolved);
                    }
                }
            }
            Transaction::Chargeback { client, tx } => {
                let dispute = self.disputes.get(&tx).copied();

                let original = self
                    .transactions
                    .get(&tx)
                    .ok_or(ProcessError::UnknownTxId)?;
                if original.client() != client {
                    return Err(ProcessError::MismatchedClient);
                }

                match dispute {
                    Some(Dispute::Finalized) => return Ok(Processed::Previously),
                    None | Some(Dispute::Resolved) => return Err(ProcessError::NotDisputed),
                    Some(Dispute::Started) => {
                        let amount = original
                            .deposit_amount()
                            .ok_or(ProcessError::NotDeposit)?
                            .into();

                        // Held balance is only modified in process and is only
                        // increased by a `Started` dispute, so it can't ever be
                        // negative.
                        account.held = account
                            .held
                            .checked_sub(amount)
                            .ok_or(ProcessError::Overflow)?;
                        account.locked = true;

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
