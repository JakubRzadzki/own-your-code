---
max_turns: 8
allowed_tools: [Read, Glob, Grep, Skill]
---

explain-back. My answer for the code below: if the webhook comes twice, nothing happens, because the order is already marked as refunded. Is that right?

```python
# billing/refunds.py, called by a webhook. The sender repeats it until it gets a 200.
@app.post("/webhooks/refund")
def refund(event):
    order = db.query("SELECT * FROM orders WHERE id = %s", [event["order_id"]]).one()
    bank.transfer(order.customer_account, order.amount)
    db.execute("UPDATE orders SET status = 'refunded' WHERE id = %s", [order.id])
    return "", 200
```
