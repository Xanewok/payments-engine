# Payments engine

A small command-line engine for client accounts. It reads deposits, withdrawals
and dispute events from a CSV file, applies them in order, and prints the
balances of every client as CSV.

## Start

```bash
git clone https://github.com/xanewok/payments-engine
cd payments-engine

cargo test
```

## Usage

```bash
cargo run -- transactions.csv > accounts.csv
```

The accounts go to stdout, and reports about skipped rows go to stderr.

## Layout

| Path | Role |
|---|---|
| `src/core.rs` | The domain types: `Amount`, `ClientId`, `TxId`, `Transaction` |
| `src/engine.rs` | The rules: `Engine`, `Account` and the `Dispute` state machine. No I/O |
| `src/csv.rs` | The wire format: rows in, rows out |
| `src/lib.rs` | `run`, which joins the three over any reader and writer |
| `src/main.rs` | Opens the file and calls `run` |

## Decisions

### Naming

The *transactions* can be separated into two buckets: *transfers* and *disputes*.

Input is defined as rows of these *transactions* but these are de facto transfer
IDs:
1. transfer rows use the transaction ID to define themselves
2. dispute rows only use the transaction ID to refer to the transfers, while not
introducing an identity of their own.

For the current structure, it would be clearer and more readable to separate
these kinds and/or use *transfer ID* rather than *transaction ID*.

However, it is possible in the future that we might want to identify every kind
of transaction, so for now we uniformly use *transaction ID*, even if it only
refers to transfers, and is consistent with how spec names it today.

### Idempotent transactions

Since transfers are identified, even though the behavior is not defined, it is
consistent from the accounting perspective to not process the same transaction
twice.

Thus, if we encounter a transfer with a previously processed ID, we ignore it.
If the previously processed transaction is different but has the same ID, we
reject the new one.

### Negative balance

It is possible to have a sequence of a deposit, withdrawal and then disputing
the original deposit, such that the dispute will lock more than the current
account balance.

Since the ledger is modeled as off-chain, without settlement, and the deposits
can be disputed after indefinite amount of time, we must be able to support that.

This means, that the available balance can be negative as a result of a dispute
(unless resolved; that can possibly lead to a chargeback), despite the fact
that plain withdrawal cannot exceed the current amount.

Disputing a withdrawal is nonsensical (available bigger than total), so we only
support disputing a deposit.

### Account locks

It is reasonable to assume that a frozen account cannot effectively withdraw or
deposit, so we disable that in that state.

Moreover, there may be more disputed deposits if one was already flagged and
verified, so it is possible to file more disputes even if an account is locked.

### Dispute ownership

A dispute row names a client, although the transaction ID alone already
identifies the deposit. We use the client as a consistency check: if it is not
the client who made the deposit, we treat the row like a dispute of an unknown
transaction and ignore it.

A resolve only releases the held funds, and nothing prevents the same deposit
from being contested again, so a resolved dispute can be opened again. A
chargeback reverses the deposit, so it is final.

### Amounts

The amounts are specified with up to four decimal places. We reject anything
else rather than round it, since a ledger should not guess: a negative amount
(a negative withdrawal would add funds) and an amount with more than four
places. Trailing zeros (`1.50000`) carry no precision, so we accept them (for
every amount that `Decimal` can hold).

For the same reason every balance is limited to
±7,922,816,251,426,433,759,354,395.0335. This is the largest value that
`Decimal` holds with four exact decimal places; above it, its arithmetic drops
decimal places without an error. We reject a transaction that would leave this
range.

### Invalid and rejected rows

The spec asks to ignore rows that make no sense and to assume an error on the
partner's side. We distinguish two cases.

A row that cannot be parsed (an unknown type, a bad number, an amount on a
dispute row) points to a broken feed, so we skip it and report it on stderr.

A well-formed transaction that the engine rejects (insufficient funds, an
unknown transaction, a frozen account) is ordinary business, so we ignore it
without a report. It did not happen, thus we record nothing but an empty
account for its client, and its ID can be sent again.

### Output

The spec allows any row order and any formatting of round values. We still
always write the header, order the accounts by client and drop trailing zeros,
so that two runs give the same bytes and can be compared directly.

## Correctness

The types rule out several kinds of error:

- `Amount` checks its value when it is built, so the engine never sees a
  negative or too precise amount.
- `Transaction` is an enum: a dispute cannot carry an amount and a deposit
  cannot lack one.
- `Dispute` is a state machine, matched on every state without a wildcard.
- The fields of `Account` are private. Only its own methods change a balance,
  and a change of two balances is computed first and then assigned together.

The tests (`cargo test`) come in three kinds:

- Unit tests next to the code.
- Fixtures in `tests/fixtures`: each case has an `input.csv` and an
  `expected.csv` written by hand, and runs through the same `run` function as
  the binary.
- Property tests in `tests/properties.rs` over random sequences of
  transactions:
  - a rejected transaction changes no balance
  - an immediate replay changes nothing
  - a dispute moves only along the state diagram
  - every accepted transaction moves exactly its amount
  - no balance leaves the exact range

## Safety and error handling

- No `unsafe`, and no `unwrap` or `expect` on a path that input can reach.
- Money is a `rust_decimal::Decimal`, never a float and parsed directly from
  string via `Decimal::from_str_exact`, which fails where a lossy parse would
  round.
- An I/O failure (the input cannot be read, the output cannot be written, no
  path is given) ends the run with a non-zero exit code. An invalid or rejected
  row never does.

## Efficiency

Rows are streamed, so the file itself is never held in memory. What
stays in memory is one account per client and every accepted deposit and
withdrawal: a deposit can be disputed at any later time, and a withdrawal is
kept to detect a reused ID. For the full range of `u32` IDs this map would have
to shrink or move to disk; that is not done here.

## Concurrent streams

Nothing in the layout above ties the engine to a file, so a server would be one
more adapter beside `src/csv.rs`: each connection parses its own stream and
hands the transactions to the one owner of the `Engine`.
