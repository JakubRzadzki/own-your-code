---
max_turns: 8
allowed_tools: [Read, Glob, Grep, Skill]
---

Teach me a production pattern on this code. I keep getting things like this wrong.

```python
# billing/refunds.py, called by a webhook. The sender repeats it until it gets a 200.
@app.post("/webhooks/refund")
def refund(event):
    order = db.query("SELECT * FROM orders WHERE id = %s", [event["order_id"]]).one()
    bank.transfer(order.customer_account, order.amount)
    db.execute("UPDATE orders SET status = 'refunded' WHERE id = %s", [order.id])
    return "", 200
```
