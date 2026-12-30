---
name: plan-first
description: Makes the developer state the plan before AI writes code, finds the missing edge cases, and splits the work into small reviewable steps. Use when the user says "plan-first" or starts a new feature, pipeline, job, service or agent tool. Not for small fixes, renames or questions.
license: MIT
metadata:
  plugin: own-your-code
---

# Plan first

The developer decides what gets built; you find the holes and write the code. Reply in the language the user writes in. The planning part should take minutes, not an hour.

## 1. Get their plan

If the request does not already say it, ask for 3 to 5 sentences covering:

- what goes in and what comes out
- who or what uses the result
- which edge cases matter
- how they will know it works

Then stop and wait. Do not write the plan for them. If they are stuck on one point, ask one narrower question about it.

## 2. Find the holes

Read the relevant code first, and `.own-your-code.json` if the repository has one: its `high` paths are always high risk and its `notes` are facts about the project. Then name at most 3 gaps that would change the design: duplicates, reruns, two users at once, late data, partial failure, permissions, volume. Ask how each should behave. Skip gaps that do not matter here. `../explain-back/failures.md` says for each kind of risk how such code usually fails; read the parts that this plan touches. Without that file, `~/.own-your-code/bin/own-your-code learn money` prints the part about money. If the repository has `.understanding/lessons.md`, it says what went wrong in this project before.

If their design is wrong or more complex than needed, say so and say why.

## 3. Split it

List the steps. Each step:

- does one thing and can be run or tested alone
- is about 100 changed lines or fewer
- is marked **high risk** if it writes or deletes data, joins or deduplicates, handles money, permissions, secrets or personal data, changes infrastructure, or gives an agent a tool that can change something

Put high-risk steps in their own step, never mixed with boilerplate. For each of them, write in one line what can go wrong, the pattern that prevents it, and the test that shows it: "refund: a retry pays twice, idempotency key, run it twice with the same ID". Wait for a go-ahead.

## 4. Build one step at a time

- Begin a high-risk step with its test, and let it fail once.
- After a high-risk step, stop. Say what changed in two or three sentences and suggest the `explain-back` skill before moving on.
- Ordinary steps can be done together if the user wants speed.
- If the plan turns out to be wrong, stop and say so instead of quietly building something else.
