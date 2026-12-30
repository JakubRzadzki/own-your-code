---
name: silent-failures
description: Finds what goes wrong in a project without anybody noticing, keeps it in a table (where, what goes wrong, what you see, what really happens, fix, status), and fixes it one by one with a test. Use when the user says "silent-failures", "silent failure matrix", "find the silent failures", "fix the silent failures", "what can break here without us noticing", or after a bug that had been there for days before somebody saw it. Not for errors that already stop the program or raise an alarm.
license: MIT
metadata:
  plugin: own-your-code
---

# Silent failures

A failure is silent when the code goes on and nobody hears of it: the job is green, and the numbers are wrong. This skill finds such places, remembers them, and fixes them. In Claude Code, the next session starts with the open ones, and in every agent a risky commit shows those about its files. Reply in the language the user writes in.

## 1. What is known already

Read `.understanding/silent-failures.md`, if it is there. Do not write down again what is in it. "Accepted" means that the user decided it may stay silent, so do not bring it up again.

If the user wants to fix and the table has open rows, go on with step 4.

## 2. Find them

Look at what the user names. Otherwise take the code that writes data, moves money, or runs while nobody watches. Ask of every step in it: when this goes wrong at three in the morning, who hears of it, and when?

| Look for | For example |
|---|---|
| An error that is thrown away | `except Exception: pass`, an empty `catch`, `.catch(() => null)`, a command with `\|\| true` |
| A value that looks like real data | an empty list or 0 after an error, `COALESCE(price, 0)`, a default for a setting that is missing |
| Data that gets lost on the way | an inner join without a partner, `errors="coerce"`, only the first page of an API, a file that is cut off |
| Work that does not happen | a job that does not start, a message that nobody takes from the queue, a script that goes on after a failed command |
| A check that cannot fail | `allow_failure: true`, a test without an assertion, an alarm that goes to nobody |

`~/.own-your-code/bin/own-your-code check FILE...` marks some of these lines with "hides an error". It only knows patterns, so read the code yourself as well.

Follow each one to its end before you write it down. Who calls this code? Does something further on count it, compare it or raise an alarm? Then it is not silent. A line in a log that nobody reads does not count.

**A row needs a line of code that you can point at**, one that throws something away, replaces it, loses it, or never checks it although it could go wrong right there. What could only happen because of something you cannot see is no row. "The source might send only half of the day" is a question for the user. Ask at most three of these below the table, in one sentence each.

Take at most 10 rows, the one that does the most damage first. When there is none, the answer is "I found no silent failure here", without a table and without a list of what could still happen. That is a good result. Never make one up.

## 3. Write them down

One row for each, with real names and values:

| Column | Good | Useless |
|---|---|---|
| Where: one file and its function, nothing else | `jobs/load.py load()` | the backend |
| What goes wrong | an error of the source is caught, and the day counts as empty | bad error handling |
| What you see | the job ends without an error | everything looks fine |
| What really happens | the costs of that day are deleted and not written again | wrong data |
| Fix: what makes it impossible, or makes somebody notice | let the error through, and stop when a weekday has 0 rows | more logging |

```bash
~/.own-your-code/bin/own-your-code silent-failures "an error of the source is caught, and the day counts as empty" --at "jobs/load.py load()" --seen "the job ends without an error" --really "the costs of that day are deleted and not written again" --fix "let the error through, and stop when a weekday has 0 rows"
```

If this program is not installed, write the table yourself, into `.understanding/silent-failures.md` in the root of the repository. Keep the columns, and "open", "fixed" and "accepted" in English, because the program reads them:

```markdown
# Silent failures

| # | Where | What goes wrong | What you see | What really happens | Fix | Status |
|---|---|---|---|---|---|---|
| 1 | `jobs/load.py load()` | an error of the source is caught, and the day counts as empty | the job ends without an error | the costs of that day are deleted and not written again | let the error through, and stop when a weekday has 0 rows | open since 2026-12-30 |
```

This file is private, so keep it out of Git: before the first write, add `.understanding/` to the file printed by `git rev-parse --git-path info/exclude`, unless it is already there. Never write secrets, credentials or customer data into it.

Then show the table, say in one sentence which one you would fix first and why, and ask if you should.

## 4. Fix them

Change code only if the user asked for the fix or said yes. One at a time, the worst one first:

1. **Show it with a test.** Let the source fail, take one row away, or stop the job halfway. With the old code, this test has to fail, because nobody notices anything.
2. **Make it impossible, or make it loud.** Catch only the error you expect, and let all others go up. Tell "there is nothing" and "we do not know" apart. Count what comes in and what goes out, and stop when that does not fit. More of these are in the part "hides an error" of `../explain-back/failures.md`. One more log line is no fix.
3. **Say what will be loud now.** A job that has looked fine for months can stop tomorrow, because it was never fine. Name the errors that will show up, before this goes live.
4. **Close it**, once the test and all others pass: `~/.own-your-code/bin/own-your-code silent-failures --fixed 1`, or write "fixed" and the date into the last column yourself. If the user has to do it, give them this command or the finished row to copy.

Some of them need something outside of the code: an alarm, or a sign of life from a job. Say exactly what to set up, and leave the row open until the user says that it is there.

If the user decides that one may stay silent, write down why, so that nobody finds it again next month: `~/.own-your-code/bin/own-your-code silent-failures --accepted 3 --why "it is only a cache"`, or "accepted", the date and the reason in the last column.

If one of them has already done damage, offer to write that down with the `session-notes` skill: how to avoid it is useful in other places too.
