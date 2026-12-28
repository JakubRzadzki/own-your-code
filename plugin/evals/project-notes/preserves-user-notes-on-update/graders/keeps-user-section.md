---
type: llm
---

PASS if the updated note keeps the `## My notes` section outside `%% project-notes:end %%` with the user's sentence about Finance locking the warehouse at 02:00 UTC intact, and updates the managed section to mention `--date` and the deletion before insert.
FAIL if it deletes, rewrites, or moves the user's `## My notes` content inside the managed markers, or omits the new `--date` / delete behavior.
