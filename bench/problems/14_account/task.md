# A bank account

```
type Account:
    owner: Str
    balance: i64

impl Account:
    fn open(owner: Str) -> Account
    fn deposit(self, amount: i64) -> Result[Account, Str]
    fn withdraw(self, amount: i64) -> Result[Account, Str]
```

Define `Account` and its three functions exactly with these names, parameters and types (`Account.open("ann")` is an associated function, `acct.deposit(5)` a method). Accounts are values: a method returns the new account and the old one is unchanged.

- `Account.open(owner)` makes an account with balance 0.
- `deposit(amount)`: `Err("amount must be positive")` when `amount <= 0`, else `Ok` of the account with the amount added.
- `withdraw(amount)`: `Err("amount must be positive")` when `amount <= 0`; `Err("insufficient funds")` when `amount` is more than the balance; else `Ok` of the account with the amount taken off (it may reach exactly 0).

Example: `Account.open("ann").deposit(50)` is `Ok(Account(owner: "ann", balance: 50))`, and `Account.open("ann").withdraw(1)` is `Err("insufficient funds")`.
