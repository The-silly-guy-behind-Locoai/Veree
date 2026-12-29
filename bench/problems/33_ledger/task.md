# A ledger

```
type Entry:
    name: Str
    balance: i64

type Tx = Credit(name: Str, amount: i64) or Debit(name: Str, amount: i64) or Transfer(from: Str, to: Str, amount: i64)

fn apply_all(entries: [Entry], txs: &[Tx]) -> Result[[Entry], Str]
```

Define both types exactly as written. `apply_all` applies the transactions one after the other to the accounts and returns the new list of entries (same order). A transaction is checked in this order and the **first** failure ends everything, returning that error and ignoring the transactions after it:

1. `amount` not above 0: `Err("amount must be positive")`;
2. an account name that is not in `entries` (for `Transfer`: `from` is looked up first, then `to`): `Err("unknown account: NAME")`;
3. `Debit` or `Transfer` with an account that holds less than `amount`: `Err("insufficient funds: NAME")` (`NAME` is the debited account).

Otherwise `Credit` adds `amount` to the account, `Debit` takes it off and `Transfer` moves it from `from` to `to`. Names are unique. A transfer from an account to itself is allowed (it changes nothing). Balances never overflow in the tests.

Example: with accounts `ann` (100) and `bo` (20), `[Transfer(from: "ann", to: "bo", amount: 30)]` gives `ann` 70 and `bo` 50, and `[Debit(name: "bo", amount: 25)]` is `Err("insufficient funds: bo")`.
