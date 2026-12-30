---
name: session-notes
description: Writes down at the end of a session what went wrong, where, how it was solved and how to avoid it, so that neither the developer nor the next agent makes the same mistake again. Use when the user says "session-notes", "write down what went wrong", "what did we learn", wraps up a session ("that's it for today"), or right after a bug that took more than one try to fix. Not for a list of what was done, and not for documentation of the project.
license: MIT
metadata:
  plugin: own-your-code
---

# Session notes

One short note for each mistake that can happen again, not a diary. In Claude Code, the next session starts with these notes, and in every agent a risky commit shows those about its files. So each one has to be true, short and useful to somebody who was not there. Reply in the language the user writes in.

## 1. Find the mistakes

Go back through this session and look for what went wrong: a bug, a wrong assumption, a fix that did not work, a moment when the user had to correct you. Your own mistakes count as much as theirs.

- Take at most 3, first the one that cost the most.
- Leave out typos, and everything that a compiler or a linter reports at once.
- If nothing went wrong, say so and write nothing. Never make something up to have a note.

Then run `~/.own-your-code/bin/own-your-code lesson`, which lists what is written down already, or read `.understanding/lessons.md`. If the same mistake is in there, do not write it again. Tell the user that it came back: the old way to avoid it was too weak, so it needs a test or a check now.

## 2. Write them down

Each note has four parts:

| Part | Good | Useless |
|---|---|---|
| What went wrong: what sets it off, and what it does then | the queue can deliver a message twice, and each one paid the user | fixed a bug in refunds |
| Where: one file and its function, nothing else | `refunds.py refund()` | the backend |
| Solution: what fixed it | every refund has an idempotency key | changed the code |
| Avoid: something to do or to check | run every test that moves money twice | be more careful |

The program looks for the file in "Where" when a commit is risky, so give its path from the root of the repository. If the mistake was a wrong guess about the cause, name the place of the real cause.

Say what the code really did, and mark what you only assume with "probably". If it is not solved yet, write "open" and what you know as the solution. If the part about this kind of risk in `../explain-back/failures.md` has the pattern that prevents it, use its name.

```bash
~/.own-your-code/bin/own-your-code lesson "the queue can deliver a message twice, and each one paid the user" --at "refunds.py refund()" --solution "every refund has an idempotency key" --avoid "run every test that moves money twice"
```

If this program is not installed, add the same to the end of `.understanding/lessons.md` in the root of the repository:

```markdown
# Lessons

## 2026-12-30 the queue can deliver a message twice, and each one paid the user

- Where: `refunds.py refund()`
- Solution: every refund has an idempotency key
- Avoid: run every test that moves money twice
```

This file is private, so keep it out of Git: before the first write, add `.understanding/` to the file printed by `git rev-parse --git-path info/exclude`, unless it is already there. Never write secrets, credentials or customer data into it.

## 3. Show them

Show the notes and ask one question about the most important one: a new situation in which the same mistake could happen, with real values. For example: "Tomorrow you write the job for payouts, and the scheduler starts it twice. What has to be in it?" Do not hint at the answer.

If they answer, say **correct** or **wrong** and why. Write a wrong answer down as well, so that it comes back in three days: `~/.own-your-code/bin/own-your-code missed --at "refunds.py refund()" "a retry pays the user twice"`. If they are in a hurry and do not answer, that is fine.

## 4. Make it impossible

The best note is one that nobody needs any more. If "Avoid" can be a test, and there is none yet, offer to write it now. It has to fail with the old code. If it cannot be a test, offer a check in CI, and only then a line in `AGENTS.md` or `CLAUDE.md`. Change nothing without their yes.

## Clean up

An agent starts with the 10 newest notes only. When there are more, or when the user asks, go through the list together and delete what is not true any more, and what a test checks now.

If the user keeps notes in Obsidian, offer once to copy the notes of this session there. The `project-notes` skill says how to find the vault and what must not go into it.
