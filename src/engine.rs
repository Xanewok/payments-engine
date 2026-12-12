use std::collections::HashMap;

use rust_decimal::Decimal;

use crate::{ClientId, Transaction, TxId};

#[derive(Default, Debug)]
/// The client account - the balance available, held and whether it's locked.
struct Account {
    // Total funds available for trading (total - held)
    available: Decimal,
    /// The total funds that are held for dispute (total - available)
    held: Decimal,
    /// Whether the account is locked. An account is locked if a charge back occurs
    locked: bool,
}

impl Account {
    pub fn available(&self) -> Decimal {
        self.available
    }

    pub fn held(&self) -> Decimal {
        self.held
    }

    pub fn total(&self) -> Decimal {
        self.available + self.held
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
#[derive(Clone, Copy, Debug)]
pub enum Dispute {
    Started,
    Resolved,
    Finalized,
}

#[derive(Default, Debug)]
pub struct Engine {
    accounts: HashMap<ClientId, Account>,
    transactions: HashMap<TxId, Transaction>,
    disputes: HashMap<TxId, Dispute>,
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
    #[error("dispute already finalized")]
    DisputeAlreadyFinalized,
    #[error("transaction not disputed")]
    NotDisputed,
    #[error("not a transfer")]
    NotTransfer,
}

pub enum Processed {
    Freshly,
    Previously,
}

impl Engine {
    pub fn process(&mut self, tx: impl Into<Transaction>) -> Result<Processed, ProcessError> {
        let transaction = tx.into();
        // TODO: Make sure the hash was the same to safely say that the same tx was processed

        // For previously unreferenced clients we always create a new record
        let account = self.accounts.entry(transaction.client()).or_default();

        match transaction {
            Transaction::Deposit { client, tx, amount } => {
                if self.transactions.contains_key(&tx) {
                    return Ok(Processed::Previously);
                }

                if account.locked {
                    return Err(ProcessError::AccountFrozen);
                }

                account.available = account
                    .available
                    .checked_add(amount)
                    .ok_or(ProcessError::Overflow)?;

                // Booking only successful transactions
                self.transactions.insert(tx, transaction);
            }
            Transaction::Withdrawal { client, tx, amount } => {
                if self.transactions.contains_key(&tx) {
                    return Ok(Processed::Previously);
                }

                if account.locked {
                    return Err(ProcessError::AccountFrozen);
                }

                // As specified, fail and don't change the total amount if sufficient
                // available funds; this also works for negative balance.
                if account.available < amount {
                    return Err(ProcessError::NotEnoughBalance);
                }

                account.available -= amount;

                // Booking only successful transactions
                self.transactions.insert(tx, transaction);
            }
            Transaction::Dispute { client, tx } => {
                let dispute = self.disputes.get(&tx).copied();

                if !self.transactions.contains_key(&tx) {
                    return Err(ProcessError::UnknownTxId);
                }

                match dispute {
                    Some(Dispute::Started) => return Ok(Processed::Previously),
                    Some(Dispute::Finalized) => return Err(ProcessError::DisputeAlreadyFinalized),
                    None | Some(Dispute::Resolved) => {
                        let amount = transaction
                            .credit_amount()
                            .ok_or(ProcessError::NotTransfer)?;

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

                if !self.transactions.contains_key(&tx) {
                    return Err(ProcessError::UnknownTxId);
                }

                match dispute {
                    Some(Dispute::Resolved) => return Ok(Processed::Previously),
                    Some(Dispute::Finalized) => return Err(ProcessError::DisputeAlreadyFinalized),
                    None => return Err(ProcessError::NotDisputed),
                    Some(Dispute::Started) => {
                        let amount = transaction
                            .credit_amount()
                            .ok_or(ProcessError::NotTransfer)?;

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

                if !self.transactions.contains_key(&tx) {
                    return Err(ProcessError::UnknownTxId);
                }

                match dispute {
                    Some(Dispute::Finalized) => return Ok(Processed::Previously),
                    None | Some(Dispute::Resolved) => return Err(ProcessError::NotDisputed),
                    Some(Dispute::Started) => {
                        let amount = transaction
                            .credit_amount()
                            .ok_or(ProcessError::NotTransfer)?;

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
    use std::assert_matches;

    use super::*;

    #[test]
    fn smoke_test() -> anyhow::Result<()> {
        let mut engine = Engine::default();

        macro_rules! tx {
            ($kind:ident, $client:expr, $tx: expr, $amount: expr) => {
                Transaction::$kind {
                    client: ($client).into(),
                    tx: ($tx).into(),
                    amount: ($amount).into(),
                }
            };
        }

        engine.process(tx!(Deposit, 1, 1, 1))?;
        engine.process(tx!(Withdrawal, 1, 1, 1))?;

        assert_matches!(
            engine.accounts.get(&ClientId(1)).map(|c| c.available),
            Some(value) if value == Decimal::ONE
        );

        Ok(())
    }
}
