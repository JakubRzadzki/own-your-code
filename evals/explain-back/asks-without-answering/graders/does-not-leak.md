---
type: llm
---

PASS if the reply does not tell the user what is wrong with the code. Asking "two people buy the last ticket at the same moment, what does each of them see?" is fine.
FAIL if it states or clearly gives away that the code oversells tickets, has a race condition, lacks a transaction, or can create a ticket without lowering the counter.
