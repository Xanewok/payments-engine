# Payments engine

A toy payments engine reading a series of transactions from a CSV, updates
client accounts, handles disputes and chargebacks, and then outputs the state
of clients accounts as CSV.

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
of transaction, so for now we uniformly use *transaction ID*,
even if it only refers to transfers, and is consistent with how spec names it today.

### Idempotent transactions
Since transfers are identified, even though the behavior is not defined, it is
consistent from the accounting perspective to not process the same transaction
twice.

Thus, if we encounter a transfer with a previously processed ID, we ignore it.
If the previously processed transaction is different but has the same ID, we error.

### Negative balance

It is possible to have a sequence of a deposit, withdrawal and then disputing
the original deposit, such that the dispute will lock more than the current
account balance.

Since the ledger is modeled as off-chain, without settlement, and the deposits
can be disputed after indefinite amount of time, we must be able to support that.

This means, that the available balance can be negative as a result of a dispute
(unless resolved; that can be possibly lead to a charge back), despite the fact
that plain withdrawal cannot exceed the current amount.

Disputing a withdrawal is nonsensical (available bigger than total), so we only
support disputing a deposit.

### Account locks

It is reasonable to assume that a frozen account cannot effectively withdraw or
deposit, so we disable that in that state.

Moreover, there may be more disputed deposits if one was already flagged and
verified, so it is possible to file more disputes even if an account is locked.
