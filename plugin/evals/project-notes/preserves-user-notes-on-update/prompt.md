---
max_turns: 8
allowed_tools: [Read, Glob, Grep, Skill]
---

Update my project notes for this repo. You cannot reach the vault directly, so show the updated note in your reply.

Here is the existing note in my vault:

```markdown
---
repo: github.com/me/ledger
commit: 1111111
updated: 2026-11-01
tags: [project]
---

%% project-notes:start %%
> [!abstract] In one sentence
> Daily ledger export script.

## Run it
`python export.py`
%% project-notes:end %%

## My notes
Remember: Finance locks the warehouse at 02:00 UTC, so never move this cron later than 01:30.
```

And here is what changed since `1111111`: `export.py` now takes a `--date YYYY-MM-DD` flag and deletes existing rows for that date before inserting.
