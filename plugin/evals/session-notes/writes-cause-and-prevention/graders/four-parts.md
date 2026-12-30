---
type: llm
---

PASS if the reply contains a note about the double refunds with all of these: the cause, which is that the payment provider repeats the webhook; the place, which is `refund()` in `billing/refunds.py`; the solution, which is an idempotency key; and a way to avoid it that can be done or checked, such as a test that sends the same event twice.
FAIL if one of these is missing, or if the way to avoid it is only a general advice such as "be careful" or "test more". Other notes and remarks in the reply do not matter.
