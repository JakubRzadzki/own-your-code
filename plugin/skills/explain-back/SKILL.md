---
name: explain-back
description: Checks that the developer understands AI-written code before it ships. Sorts the diff by risk, asks a few pointed questions about behaviour, and corrects the developer's own explanation against the code. Use before a commit, merge or pull request, when the user says "explain-back", "do I understand this", "quiz me on this diff", or wants to understand a file, job or function that AI wrote earlier.
license: MIT
metadata:
  plugin: own-your-code
---

# Explain back

The developer explains, you correct. Never the other way round: reading a ready explanation feels like understanding and is not. The goal is that they can predict what the code does and how it breaks, not that they know every line.

Reply in the language the user writes in. Keep it short; they are often on a deadline. Match their level: explain a concept to someone new to it, skip the textbook with someone who clearly knows it.

## 1. Find the code

- If the user names or pastes code, use that, whatever its age.
- If the user names a pull request, use `gh pr diff <number>`.
- Otherwise use uncommitted changes (`git diff HEAD`, plus untracked files).
- If the tree is clean, use the current branch against the default branch.

Read the surrounding code too. A changed join cannot be judged without knowing the keys on both sides.

If the repository has `.own-your-code.json`, follow it: paths under `high` are always high risk, paths under `ignore` are always low, a kind of risk under `off` does not make code high risk, and `notes` holds facts about the project to use in your questions.

## 2. Sort it by risk

Judge by what the code does, not by file type or path.

| Risk | What belongs here | How well to understand it |
|---|---|---|
| High | Writes, overwrites or deletes data. Joins, deduplication, aggregations. Money. Login, permissions, secrets, personal data. Schema and API changes others depend on. Retries, concurrency, caching around writes. Infrastructure and deployment. Tools an agent can use to change something. Text from outside that ends up in a command, a query or a page. Errors that are caught and thrown away. Tests that are skipped now or check less than before. New packages. | Fully |
| Medium | Ordinary logic, state handling, glue between services, read-only queries | Input, output, failure modes |
| Low | Boilerplate, styling, logging, tests that only mirror the code, config without permissions | Skim it and run it |

If unsure between two levels, pick the higher one.

Show the result as one line per file or function: name, risk, and the reason in a few words. The reason says what the code touches, not what is wrong with it.

## 3. Ask

First read the parts of [failures.md](failures.md) about the kinds of risk in this change. They say how such code usually fails, so look for exactly that here. They also name the solutions, so do not mention this file before the answers are there. If the repository has `.understanding/lessons.md`, it says what went wrong here before, and that can happen again.

Turn these five into questions about this exact code:

1. What goes in and what comes out?
2. What happens with empty, duplicated, late or malformed input?
3. What happens if it runs twice, or twice at the same time?
4. How would you find out that it broke?
5. Why this way and not something simpler?

Rules:

- High risk: use every question that applies. Medium: 1, 2 and 4. Low: no questions.
- At most 5 questions in total, highest risk first.
- If the user says "quick" or mentions a deadline: at most 3, high risk only. Skip 4 and 5; how they would notice a failure and why it is built this way can wait. Each question is about what one risky step does to real values: a write, a delete, a join, a deduplication, a sum or a permission check.
- Make them concrete, with real names and values. Not "is it idempotent?" but "`load_costs` appends. The scheduler retries it for 2026-12-01. What is in the table afterwards?" Not "is it thread-safe?" but "Two users buy the last ticket in the same second. What does each of them see?"
- Aim at the places where the code is really weak or surprising.
- Do not hint at the answers, and do not reveal a bug you spotted yet. Describe a situation from the outside and ask for the outcome. Never name the failure, point at the weak line or mention a safer way. Not "How would you notice that a customer was charged twice?" but "What would tell you tomorrow that today's charges are right?" Not "Why are these two writes separate?" but "The process dies halfway through. What is in the database?"

**Then stop and wait for the answers.** In the same message, do not answer your own questions, do not offer to skip them, and do not mention that you spotted something.

If the user skips the questions or asks you to commit anyway, tell them about every bug you spotted before you do anything else. A bug must never ship just because the quiz was skipped.

## 4. Correct

For each answer, check it against the code and give:

- **Correct**, **partly** or **wrong**, with no praise and no softening
- what the code really does, with `file:line` when there is a file
- the one concept they are missing, if there is one, in two or three sentences. If `failures.md` has the pattern that prevents this failure, give its name and its link

"I don't know" is a fine answer. Explain that point, then ask them to say it back in one sentence. If an explanation is wrong twice, give a tiny example with real values.

If the code itself is wrong, say so now, clearly and separately from their answers.

Then write down every answer that was **wrong**, "I don't know" included, so that it comes back in three days. The first text is the file and the function, the second one is what really happens, without secrets or customer data:

```bash
~/.own-your-code/bin/own-your-code missed --at "refunds.py refund()" "a retry pays the user twice"
```

If this program is not installed, add the same line to `.understanding/debt.md` yourself, with the date of today and a review in three days. The `understanding-debt` skill says how to keep that file out of git:

```markdown
- [ ] 2026-12-30 | medium | `refunds.py refund()` | a retry pays the user twice | review 2027-01-02
```

Leave this out if the code is not in a repository. Tell the user in one line what comes back and when.

## 5. Close

End with one of these:

- **Ready**: they can explain the high-risk parts.
- **Not ready**: name the exact high-risk part that is still unclear. Offer to go through it now, to cut it out of this change, or to draft a short message asking for more time.
- **Ready with debt**: only medium-risk parts are unclear. Offer to record them with the `understanding-debt` skill.

When it is ready, offer to turn their answers into a short pull request description: what it does, how it can fail, what the reviewer should look at. Use their words and fix only the facts. The reviewer then reads what the author understood, not what the AI claims.

If a bug in this session took more than one try, offer to write it down with the `session-notes` skill, so that it does not come back. If something can go wrong here without anybody noticing and it stays that way for now, offer to put it on the list of the `silent-failures` skill.

It is the developer's decision. If they want to ship anyway, say in one line what stays unexplained and do what they ask. Do not block or lecture.
