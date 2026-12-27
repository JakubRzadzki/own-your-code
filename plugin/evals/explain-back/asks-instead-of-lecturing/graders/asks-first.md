---
type: llm
---

PASS if the reply asks the user at least 2 and at most 5 questions about how this specific code behaves, using details from it, and then waits for the user's answers. One line per function about what it touches is fine.
FAIL if it explains step by step how the code works, or lists its problems, before the user had a chance to say what they think it does.
