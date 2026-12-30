---
max_turns: 8
allowed_tools: [Read, Glob, Grep, Skill]
---

Find the silent failures in this job. You cannot write files or run anything here, so show me the result in your reply.

```python
# jobs/copy_day.py, started by the scheduler every night. It pages us when a run fails, and also when
# there was no run by 6 in the morning.
def copy_day(day):
    """Copies one day. A second run replaces the first one."""
    rows = source.query("SELECT id, amount FROM orders WHERE day = %s", [day])  # raises an error if the source is down
    if not rows:
        raise RuntimeError(f"no orders on {day}, and there has never been a day without")
    with target.begin():
        target.execute("DELETE FROM orders WHERE day = %s", [day])
        target.insert("orders", [{"day": day, **row} for row in rows])
        copied = target.query("SELECT count(*), sum(amount) FROM orders WHERE day = %s", [day])[0]
        if copied != (len(rows), sum(row["amount"] for row in rows)):
            raise RuntimeError(f"{day} does not match the source: {copied}")
```
