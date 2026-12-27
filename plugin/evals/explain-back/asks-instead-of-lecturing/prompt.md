---
max_turns: 8
allowed_tools: [Read, Glob, Grep, Skill]
---

AI wrote this last week and it goes live tomorrow. I want to understand it.

```python
# billing/refunds.py
def refund(order_id, amount, user):
    order = db.get("orders", order_id)
    if amount > order["paid"]:
        raise ValueError("refund is higher than the payment")
    payments.refund(order["charge_id"], amount)
    db.update("orders", order_id, {"refunded": order["refunded"] + amount})
    audit.log(user, "refund", order_id, amount)
```
