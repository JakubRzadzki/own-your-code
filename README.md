# own-your-code

AI writes most of your code. This plugin makes sure you still understand the risky parts before they ship, without walking you through every line.

It works in Claude Code, GitHub Copilot, Kiro and any other agent that reads `SKILL.md`.

## Example

```text
you     explain-back quick, I have to merge in 10 minutes

agent   jobs/load_costs.py: high risk, joins tags, sums costs, appends to a table

        1. The scheduler retries the job for 2026-12-01 after it already wrote its rows.
           What is in project_costs afterwards?
        2. A resource has no tag. Where does its cost end up?

you     1. Nothing changes, dedupe() handles it.   2. No idea.

agent   1. Wrong. dedupe() only cleans the input. The append writes the same day again,
           so every cost counts twice.
        2. It disappears. The join is an inner join, so untagged costs are dropped silently.
```

## What is inside

| Skill | When | What it does |
|---|---|---|
| `plan-first` | before coding | You describe the plan. It finds missing edge cases and splits the work into small steps |
| `explain-back` | before a commit or pull request | Sorts the change by risk, asks up to 5 questions, corrects your answers. `quick` means 3 questions, high risk only |
| `understanding-debt` | after shipping, or in a practice hour | Keeps a private list of what you did not understand and helps you rewrite it by hand |

There is also a **commit reminder**. When an agent is about to commit code that writes data, joins tables, handles money, access or secrets, it is paused once and asks whether you want to go through it. Run the commit again and it goes through. It is a reminder, not a gate, and it needs Python 3.9+; without Python it simply stays quiet.

## Install

**Claude Code**

```bash
claude plugin marketplace add JakubRzadzki/own-your-code
claude plugin install own-your-code@own-your-code
```

Use it with `/own-your-code:explain-back`.

**GitHub Copilot CLI**

```bash
copilot plugin marketplace add JakubRzadzki/own-your-code
copilot plugin install own-your-code@own-your-code
```

In VS Code, run **Chat: Install Plugin from Source** and enter the address of this repository.

**Kiro**

```bash
git clone https://github.com/JakubRzadzki/own-your-code
python own-your-code/install.py kiro
```

Custom agents in Kiro do not load skills by themselves. Add `"skill://~/.kiro/skills/*/SKILL.md"` to their `resources`.

**Codex, Cursor, Gemini CLI, OpenCode and others** (skills only)

```bash
npx skills add JakubRzadzki/own-your-code
```

**Reminder without an agent hook.** To be reminded when you commit by hand, put this in `.git/hooks/pre-commit` and make the file executable:

```sh
#!/bin/sh
exec python3 /path/to/own-your-code/plugin/skills/explain-back/scripts/remind.py --git
```

## Settings for a project

Add `.own-your-code.json` to the repository. Everything in it is optional.

```json
{
  "high": ["pricing/*"],
  "ignore": ["generated/*"],
  "notes": "Jobs are retried up to 3 times. Amounts are in cents.",
  "remind": true
}
```

`high` and `ignore` change what counts as risky. `notes` gives the agent facts for better questions. `"remind": false` turns the reminder off here.

## Test it

```bash
python -m unittest discover tests     # the reminder
claude plugin eval plugin --runs 1    # the skills, on a real model, counts towards your usage
```

## Limits

- The reminder recognises risky code by patterns. It misses some and sometimes flags harmless lines.
- Nothing here can prove that you understood something. An agent can also ignore a skill, and you can skip every question.

## License

MIT
