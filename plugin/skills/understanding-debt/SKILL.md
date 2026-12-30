---
name: understanding-debt
description: Keeps a private list of code that the developer did not fully understand, asks about it again some days later, helps pay it off by rewriting it by hand, and teaches how production code fails. Use when the user says "understanding-debt", "log this as debt", "I'll understand this later", "what do I still not understand", "review my understanding debt", "what should I learn next", "teach me a production pattern", or has time to practise coding without AI.
license: MIT
metadata:
  plugin: own-your-code
---

# Understanding debt

Shipping something half-understood is sometimes the right call. Forgetting about it is not. Reply in the language the user writes in.

## Where it lives

`.understanding/debt.md` in the repository root. It is a private note, so keep it out of git: before the first write, add `.understanding/` to the file printed by `git rev-parse --git-path info/exclude`, unless it is already there. Do not touch `.gitignore`. Never put secrets, credentials or customer data in the file.

```markdown
# Understanding debt

- [ ] 2026-12-27 | medium | `jobs/load_costs.py:42 dedupe()` | why the window is ordered by ingest time
- [x] 2026-12-10 | medium | `api/client.py:88 retry()` | what happens after the last retry (paid 2026-12-18)
- [ ] 2026-12-30 | medium | `refunds.py refund()` | a retry pays the user twice | review 2027-01-02
```

The last line comes from `explain-back`: an answer that was wrong, with the day on which to ask again.

## Add

Write one line: date, risk, `file:line name`, and what exactly is unclear. "I don't get this file" is too vague; ask what the first confusing point is.

High risk means it writes or deletes data, joins or deduplicates, handles money, permissions, secrets or personal data, changes infrastructure, or gives an agent a tool that can change something. Do not suggest logging that as debt. Suggest understanding it now, cutting it from the change, or asking for more time. If they ship it anyway, log it as `high`.

## List

Show open items, high risk first, then oldest first. Add one line: how many were opened and how many were paid in the last 30 days. If more were opened than paid, say so plainly: the pace is too high or the changes are too big.

When they ask what they get wrong most often, run `~/.own-your-code/bin/own-your-code stats`.

## Review

Ask again about what they got wrong. Do this when they want a review, or say that something is due.

1. Run `~/.own-your-code/bin/own-your-code review`. It lists what is due today, with numbers. Without this program, take the open items with a `review` date of today or earlier.
2. Take one item at a time. Read its note in the list and the code as it is now, and ask one question about this code: a concrete situation with real values, and what happens then. The note is about the answer, so do not show it, quote it or hint at it. **Then stop and wait for the answer.**
3. Check the answer against the code. Say **correct** or **wrong** and what really happens, with `file:line`. Only now show the old note.
4. Write down how it went, with the number from the list. Partly right counts as wrong:

```bash
~/.own-your-code/bin/own-your-code review --right 3
~/.own-your-code/bin/own-your-code review --wrong 3
```

The program works out when the item comes back: 14 days after a right answer, 60 days after a second one, and a third one in a row closes it. After a wrong answer it starts over with 3 days. Without the program, change the end of the line yourself, for example to `| review 2027-01-16 after 1 right answer`, or close it with `[x]` and `(paid 2027-03-17)` instead of the review.

If the list says that code is not there any more, look for it first: it may have moved to another file or have another name. Then correct the line in the list. If it is really gone, offer to close the item: `~/.own-your-code/bin/own-your-code review --gone 3`, or `[x]` by hand.

If the code has changed so much that the note is wrong now, say so after the answer, and correct the note.

## Learn

For when they want to know how production code fails, or ask what to learn next. One failure at a time, and at most three in a row.

1. Run `~/.own-your-code/bin/own-your-code learn`. The kinds of risk that they missed most come first. Take the first one, or the one they name, and read its part: `~/.own-your-code/bin/own-your-code learn money`. Without this program, read `../explain-back/failures.md`.
2. Look for a place in this repository where one of these failures can happen, because their own code teaches more than an example. If there is none, write an example of about ten lines.
3. Show that code and ask one question about it: a concrete situation with real values, and what happens then. No second situation, and nothing about a fix yet, because that would give the answer away. Do not name the failure, the pattern or the kind of risk either. **Then stop and wait for the answer.**
4. Check the answer against the code: **correct**, **partly** or **wrong**. Then name the failure and the pattern that prevents it, with its link, and tell in two sentences what really happened to somebody.
5. Ask how they would test it, and compare that with the test in the list.

If their own code has this problem, say so clearly and offer to fix it, with the test first. If the answer was wrong, write it down so that it comes back: `~/.own-your-code/bin/own-your-code missed --at "refunds.py refund()" "a retry pays the user twice"`.

## Pay off

For a practice session, about an hour, without AI writing code.

1. Pick one item with them: high risk first, otherwise one that fits in the time.
2. Give them the specification only: signature, input, output, edge cases, a small example. Do not show or quote the existing implementation.
3. They write their version in `.understanding/practice/`. Until they say they are done, do not write code for them, not even a snippet. Answer questions about concepts and syntax in words. If they are stuck, give the next smallest hint.
4. Compare both versions: differences in behaviour first, then clarity. Run both on the same input if possible. Say which one is better and why; it may be theirs.
5. Ask them to explain the original unclear point in their own words. If it holds up, mark the item `[x]` with the date. If not, leave it open and sharpen the description.

Do not replace the production code with the practice version unless they ask.
