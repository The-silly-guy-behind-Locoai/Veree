# Inventory

```
type Item:
    name: Str
    qty: i64
    price: i64

fn total_value(items: &[Item]) -> i64
fn find_item(items: &[Item], name: Str) -> Option[Item]
fn restock(items: &mut [Item], name: Str, amount: i64) -> bool
fn names_low_on_stock(items: &[Item], limit: i64) -> [Str]
```

Define `Item` exactly as written. Prices are whole cents. The lists are small and never hold two items with the same name.

- `total_value` is the sum of `qty * price` over all items (0 for no items).
- `find_item` is `Some` of the item with that name, or `None`.
- `restock` adds `amount` to the `qty` of the item called `name` and returns `true`; when no item has that name it changes nothing and returns `false`.
- `names_low_on_stock` lists, in order, the names of the items whose `qty` is below `limit`.

Examples: for `[Item(name: "pen", qty: 10, price: 150), Item(name: "ink", qty: 2, price: 900)]` the total value is `3300`, `find_item(items, "ink")` is `Some(Item(name: "ink", qty: 2, price: 900))`, and `names_low_on_stock(items, 5)` is `["ink"]`.
