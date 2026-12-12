//! Property tests of the engine through its public API.
//!
//! They guard what must never happen. They cannot show that a dispute works at
//! all, because an engine that rejects every row satisfies them: the example
//! tests cover that.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use payments_engine::{
    ClientId, Engine, Processed, Transaction, TxId,
    core::Amount,
    engine::{
        Account,
        Dispute::{Finalized, Resolved, Started},
    },
    peer::Decimal,
};
use proptest::prelude::*;

// The id ranges are small on purpose: rows must often name the same client and
// the same transaction, or no dispute would ever find its target.
const CLIENTS: RangeInclusive<u16> = 1..=2;
const TX_IDS: RangeInclusive<u32> = 1..=5;

// The largest number of ten-thousandths that `Decimal` holds exactly
const MAX_UNITS: i128 = (1 << 96) - 1;

fn amount() -> impl Strategy<Value = Amount> {
    // In ten-thousandths of a unit. Mostly small amounts, so that withdrawals
    // often succeed, and some near the largest exact balance
    prop_oneof![4 => 0..=50_000i128, 1 => MAX_UNITS / 3..=MAX_UNITS]
        .prop_filter_map("a valid amount", |units| {
            Amount::try_from(Decimal::from_i128_with_scale(units, 4)).ok()
        })
}

fn transaction() -> impl Strategy<Value = Transaction> {
    (CLIENTS.prop_map(ClientId), TX_IDS.prop_map(TxId), amount()).prop_flat_map(
        |(client, tx, amount)| {
            prop_oneof![
                3 => Just(Transaction::Deposit { client, tx, amount }),
                1 => Just(Transaction::Withdrawal { client, tx, amount }),
                3 => Just(Transaction::Dispute { client, tx }),
                2 => Just(Transaction::Resolve { client, tx }),
                2 => Just(Transaction::Chargeback { client, tx }),
            ]
        },
    )
}

fn transactions() -> impl Strategy<Value = Vec<Transaction>> {
    prop::collection::vec(transaction(), 0..60)
}

fn accounts(engine: &Engine) -> BTreeMap<ClientId, Account> {
    engine
        .account_entries()
        .map(|(client, account)| (*client, account.clone()))
        .collect()
}

/// What the balance model expects of one account. It is not an [`Account`],
/// because the model must do its own arithmetic.
#[derive(Debug, Default, PartialEq)]
struct Balances {
    available: Decimal,
    held: Decimal,
    locked: bool,
}

impl From<&Account> for Balances {
    fn from(account: &Account) -> Self {
        Balances {
            available: account.available(),
            held: account.held(),
            locked: account.locked(),
        }
    }
}

proptest! {
    #[test]
    fn a_rejected_transaction_changes_no_balance(transactions in transactions()) {
        let mut engine = Engine::new();

        for transaction in transactions {
            let mut before = accounts(&engine);
            // A row creates the record of its client even when it is rejected
            before.entry(transaction.client()).or_default();

            if engine.process(transaction).is_err() {
                prop_assert_eq!(before, accounts(&engine));
            }
        }
    }

    #[test]
    fn an_immediate_replay_changes_nothing(transactions in transactions()) {
        let (mut once, mut twice) = (Engine::new(), Engine::new());

        for transaction in transactions {
            let _ = once.process(transaction.clone());
            let _ = twice.process(transaction.clone());
            let replay = twice.process(transaction);

            prop_assert!(!matches!(replay, Ok(Processed::Freshly)));
            prop_assert_eq!(accounts(&once), accounts(&twice));
        }
    }

    /// No balance leaves the range in which four decimal places are exact.
    #[test]
    fn balances_stay_exact(transactions in transactions()) {
        let limit = Decimal::from_i128_with_scale(MAX_UNITS, 4);
        let mut engine = Engine::new();

        for transaction in transactions {
            let _ = engine.process(transaction);

            for (_, account) in engine.account_entries() {
                prop_assert!(account.available().abs() <= limit);
                prop_assert!(Decimal::ZERO <= account.held() && account.held() <= limit);
                prop_assert!(account.total().abs() <= limit);
            }
        }
    }

    /// A dispute state moves only along the diagram of `Dispute`, and only
    /// for the transaction that the row names.
    #[test]
    fn dispute_states_follow_the_diagram(transactions in transactions()) {
        let mut engine = Engine::new();

        for transaction in transactions {
            let before: Vec<_> = TX_IDS.map(|id| engine.dispute(TxId(id))).collect();
            let _ = engine.process(transaction.clone());

            for (tx, before) in TX_IDS.map(TxId).zip(before) {
                let after = engine.dispute(tx);
                let legal = match (&transaction, before, after) {
                    _ if before == after => true,
                    (Transaction::Dispute { tx: named, .. }, None | Some(Resolved), Some(Started))
                    | (Transaction::Resolve { tx: named, .. }, Some(Started), Some(Resolved))
                    | (Transaction::Chargeback { tx: named, .. }, Some(Started), Some(Finalized)) => {
                        *named == tx
                    }
                    _ => false,
                };

                prop_assert!(legal, "{transaction:?} moved {tx} from {before:?} to {after:?}");
            }
        }
    }

    /// Every accepted row is legal for its account, and it moves exactly its
    /// own amount. The dispute states are the concern of the test above.
    #[test]
    fn balances_follow_the_accepted_transactions(transactions in transactions()) {
        let mut engine = Engine::new();
        let mut expected: BTreeMap<ClientId, Balances> = BTreeMap::new();
        // Keyed by the client too: only the owner of a deposit may dispute it
        let mut deposits: BTreeMap<(ClientId, TxId), Decimal> = BTreeMap::new();

        for transaction in transactions {
            let client = transaction.client();
            let account = expected.entry(client).or_default();

            if let Ok(Processed::Freshly) = engine.process(transaction.clone()) {
                match transaction {
                    Transaction::Deposit { tx, amount, .. } => {
                        prop_assert!(!account.locked);
                        account.available += Decimal::from(amount);
                        deposits.insert((client, tx), amount.into());
                    }
                    Transaction::Withdrawal { amount, .. } => {
                        prop_assert!(!account.locked);
                        prop_assert!(account.available >= amount.into());
                        account.available -= Decimal::from(amount);
                    }
                    Transaction::Dispute { tx, .. } => {
                        let amount = deposit(&deposits, client, tx)?;
                        account.available -= amount;
                        account.held += amount;
                    }
                    Transaction::Resolve { tx, .. } => {
                        let amount = deposit(&deposits, client, tx)?;
                        account.available += amount;
                        account.held -= amount;
                    }
                    Transaction::Chargeback { tx, .. } => {
                        let amount = deposit(&deposits, client, tx)?;
                        account.held -= amount;
                        account.locked = true;
                    }
                }
            }

            let actual: BTreeMap<_, _> = engine
                .account_entries()
                .map(|(client, account)| (*client, Balances::from(account)))
                .collect();
            prop_assert_eq!(&expected, &actual);
        }
    }
}

fn deposit(
    deposits: &BTreeMap<(ClientId, TxId), Decimal>,
    client: ClientId,
    tx: TxId,
) -> Result<Decimal, TestCaseError> {
    deposits.get(&(client, tx)).copied().ok_or_else(|| {
        TestCaseError::fail(format!(
            "{tx} is not an accepted deposit of client {client}"
        ))
    })
}
