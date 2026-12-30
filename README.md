# own-your-code

AI writes most of your code. This makes sure you still understand the risky parts before they ship, without walking you through every line.

![An agent asks three questions about a route that sells tickets: what happens when two people buy the last one in the same second, when the process dies after the ticket is saved, and when the mail cannot be sent](docs/explain-back.png)

It works in Claude Code, GitHub Copilot, Kiro, Codex, Cursor (now Grok Build), Gemini CLI, OpenCode and any other agent that reads `SKILL.md`.

## See it on your own code

This shows how many of the last 200 commits in a repository it would have paused, and why. It only downloads the program, and changes nothing in your agents or your code. Run it in the folder of the repository.

macOS and Linux:

```bash
curl -fsSL https://raw.githubusercontent.com/JakubRzadzki/own-your-code/main/install.sh | sh -s -- history
```

Windows, in PowerShell:

```powershell
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/JakubRzadzki/own-your-code/main/install.ps1))) history
```

```text
own-your-code would have paused 31 of the last 200 commits. The newest place of each kind:

   14  writes or deletes data             jobs/load_costs.py:41 in 9c1e07b
    9  handles access or secrets          api/login.py:18 in 52ad3f0
    7  joins, deduplicates or aggregates  jobs/report.py:77 in 9c1e07b
    4  adds a package                     requirements.txt:12 in e80b6d4
```

## Install

macOS and Linux:

```bash
curl -fsSL https://raw.githubusercontent.com/JakubRzadzki/own-your-code/main/install.sh | sh
```

Windows, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/JakubRzadzki/own-your-code/main/install.ps1 | iex
```

It finds your agents, asks what you want, shows what it will change, and only then changes it:

![The menu of own-your-code: Hoo the owl asks which agents to use and how strict to be](docs/menu.png)

The first question only comes up inside a Git repository. [CHANGELOG.md](CHANGELOG.md) says what each version brought.

At the end it prints a line that adds the program to your `PATH`. Run that line yourself, once, and open a new terminal. Then you can type:

- `own-your-code` to change something
- `own-your-code status` to see what is installed
- `own-your-code uninstall` to remove everything, except that line in your settings

Without that line, the program is `~/.own-your-code/bin/own-your-code`.

![own-your-code status: version and date, strict mode, installed for Claude Code and Kiro, and the command for an update](docs/status.png)

In Codex, open `/hooks` once and trust own-your-code. Codex runs no new hook before that.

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
| `understanding-debt` | after shipping, or in a practice hour | Keeps a private list of what you did not understand, asks you again days later, and helps you rewrite it by hand |
| `session-notes` | at the end of a session, or after a hard bug | Writes down what went wrong, where, what solved it and how to avoid it. The next session of your agent starts with that |
| `silent-failures` | when a job looks fine and you do not trust it | Finds what goes wrong without anybody noticing, keeps it in a table, and fixes it one by one, each with a test |
| `project-notes` | when you want to find your way back later | Writes notes about the project into your Obsidian vault, more of them for a bigger project, with Mermaid and draw.io diagrams. Run it again and it updates only what changed |

Name a skill in the conversation, or type `/own-your-code:explain-back` in Claude Code.

There is also a **commit reminder**. When an agent is about to commit code that writes data, joins tables, handles money, access or secrets, hides an error, weakens a test, adds a package or trusts what comes from outside, the commit is paused and the agent asks whether you want to go through it first. `git push` is paused for the same reasons, if it sends code that no commit was paused for, like a merged branch of an agent in the cloud.

| Mode | What happens to a risky commit or push |
|---|---|
| `remind` | It is paused once. Run the same command again and it goes through |
| `strict` | It stays paused until you explained the code, or said why not. The reason goes to `.understanding/debt.md` |
| `quiet` | Nothing. You only have the skills |

Strict relies on honesty. The agent is told to run `own-your-code explained` only after you answered, but nothing can force it to.

What you got wrong in `explain-back` comes back: after 3 days the `understanding-debt` skill asks you about the same code again. If you know it then, it asks after 14 more days and after 60 more, and closes the item. A wrong answer starts over. In Claude Code, the first session of the day tells you when something is waiting. The list is `.understanding/debt.md` in your repository, and Git never sees it. `own-your-code stats` shows with which kind of risk you have the most trouble.

What went wrong in the code comes back too. `session-notes` writes a note about every mistake that can happen again into `.understanding/lessons.md`:

```markdown
## 2026-12-30 a retry paid the user twice

- Where: `refunds.py refund()`
- Solution: every refund has an idempotency key
- Avoid: run every test that moves money twice
```

In Claude Code, every session starts with the 10 newest of these notes, so the agent does not make the same mistake again. In all agents, a paused commit shows the notes about its files. If `.understanding` is in Git, no agent gets to see them, because then somebody else could have written them.

What goes wrong **without anybody noticing** gets a table of its own. Tell your agent "find the silent failures", and it fills `.understanding/silent-failures.md`:

| # | Where | What goes wrong | What you see | What really happens | Fix | Status |
|---|---|---|---|---|---|---|
| 1 | `jobs/load.py load()` | an error of the source is caught, and the day counts as empty | the job ends without an error | the costs of that day are deleted and not written again | let the error through, and stop when a weekday has 0 rows | open since 2026-12-30 |
| 2 | `api/prices.py rate()` | a missing exchange rate becomes 1 | nothing | invoices in yen are far too high | raise an error for an unknown currency | fixed 2026-12-31 |

Then say "fix the silent failures". It takes the worst one first, writes a test that shows it, fixes it and closes the row. Until then nobody forgets it: the first session of the day in Claude Code tells you how many are open, the agent knows them and fixes one when it changes the same place anyway, and a paused commit shows those about its files.

## How risky code fails

`own-your-code learn` is a table of mistakes. For each kind of risk it shows what goes wrong, what prevents it, how you test it, and something that really happened, with the sources.

```text
own-your-code learn money

calculates money: Who rounds, when, and in which currency?

  An amount is split, and one cent gets lost
    Prevent it  A fixed rule for who gets the rest
                https://martinfowler.com/eaaCatalog/money.html
    Test it     Split 100.00 into three parts. Together they must be 100.00
                again
...
```

Without a name it lists all 15 kinds, and begins with those that failed or that you missed most. You can also [read all of it on GitHub](plugin/skills/explain-back/failures.md).

## Commands

```text
own-your-code                                                 the menu
own-your-code install --agent kiro,claude --mode strict --yes
own-your-code install --project .                             only the skills, in this repository
own-your-code status                                          what is installed, since when, in which mode, and how to update it
own-your-code check [--staged | --base main | files...]       preview high-risk changes and validate .own-your-code.json
own-your-code check --base main --github                      the same, as warnings in a pull request on GitHub
own-your-code history                                         how many of the last 200 commits it would have paused, and why
own-your-code debt                                            list open items in .understanding/debt.md
own-your-code review [--right 3 | --wrong 3]                  list what comes back today, and write down how it went
own-your-code missed --at "refunds.py refund()" "a retry pays the user twice"
                                                              write down a wrong answer, so that it comes back in 3 days
own-your-code lesson                                          list what went wrong before, and how to avoid it
own-your-code lesson "a retry paid the user twice" --at "refunds.py refund()" --solution "..." --avoid "..."
                                                              write it down, best with the session-notes skill
own-your-code silent-failures                                 list what still goes wrong without anybody noticing
own-your-code silent-failures --fixed 1                       close one, or keep it as it is: --accepted 2 --why "it is only a cache"
own-your-code stats                                           which kinds of risk failed or were missed in the last 90 days
own-your-code learn [money]                                   how risky code fails, and what prevents it
own-your-code uninstall [--agent kiro]
own-your-code explained                                       strict: the paused code was explained
own-your-code skip "hotfix, I will go through it on Monday"   strict: commit without explaining
```

`install` and `uninstall` take `--dry-run`, which only shows the plan.

`check` shows which lines the reminder would call risky, and why. Below them, it asks one question about each kind of risk:

![own-your-code check lists five risky lines of a job that loads costs, and asks three questions](docs/check.png)

With `--base main`, it looks at everything that your branch has and `main` does not, like a pull request.

## What it changes on your computer

| Agent | Skills | Reminder |
|---|---|---|
| Claude Code | `~/.claude/skills/own-your-code/` | in the same folder |
| GitHub Copilot (CLI and VS Code) | `~/.agents/skills/` | `~/.copilot/hooks/own-your-code.json` |
| Kiro | `~/.kiro/skills/` | `~/.kiro/hooks/own-your-code.json` |
| Codex | `~/.agents/skills/` | an entry in `~/.codex/hooks.json` |
| Cursor (Grok Build) | `~/.agents/skills/` | an entry in `~/.cursor/hooks.json` |
| Gemini CLI | `~/.agents/skills/` | an entry in `~/.gemini/settings.json` |
| OpenCode | `~/.agents/skills/` | none, it has no hooks for this |

The program and its settings live in `~/.own-your-code/`. Your own entries in the shared files stay as they are, and `uninstall` puts everything back.

It keeps a list of the files it wrote, and changes or deletes only those. If you changed one of our skills, or already had your own with the same name, yours stays and it tells you so.

In a repository it installs only skills. A hook there would call a program that other people do not have.

**The program never connects to the internet.** It has no network code, and none of its dependencies is a network library. Only the install scripts download something, which is the program itself. It reads your code, writes its notes into `.understanding/`, and sends nothing to anybody.

## Other ways to install

Download the program by hand from the [latest release](https://github.com/JakubRzadzki/own-your-code/releases/latest), unpack it and run `./own-your-code install` in that folder (`.\own-your-code.exe install` on Windows):

| System | File |
|---|---|
| Windows | `own-your-code-x86_64-pc-windows-msvc.zip` |
| macOS, Apple silicon | `own-your-code-aarch64-apple-darwin.tar.gz` |
| macOS, Intel | `own-your-code-x86_64-apple-darwin.tar.gz` |
| Linux, x86-64 | `own-your-code-x86_64-unknown-linux-musl.tar.gz` |
| Linux, ARM | `own-your-code-aarch64-unknown-linux-musl.tar.gz` |

The programs are not signed, so Windows or macOS may warn you about a downloaded file. `SHA256SUMS` in the release has their checksums. With the [GitHub CLI](https://cli.github.com) you can check that a file was built from this repository by its [release workflow](.github/workflows/release.yml), and not by somebody on their computer:

```bash
gh attestation verify own-your-code-x86_64-unknown-linux-musl.tar.gz --repo JakubRzadzki/own-your-code
```

With Rust you can build it yourself. Then `own-your-code install` puts it where the agents find it:

```bash
cargo install --locked --git https://github.com/JakubRzadzki/own-your-code
```

Skills only, without the program and the reminder:

```bash
claude plugin marketplace add JakubRzadzki/own-your-code
claude plugin install own-your-code@own-your-code
```

```bash
copilot plugin marketplace add JakubRzadzki/own-your-code
copilot plugin install own-your-code@own-your-code
```

```bash
npx skills add JakubRzadzki/own-your-code
```

This also helps on a company laptop that blocks programs without a signature.

## When you commit by hand

The reminder can also be a Git hook. With [pre-commit](https://pre-commit.com), put this in `.pre-commit-config.yaml` and run `pre-commit install`. The first commit then takes a minute or two, because it builds the program.

```yaml
repos:
  - repo: https://github.com/JakubRzadzki/own-your-code
    rev: v0.8.0
    hooks:
      - id: own-your-code
```

Without it, put this in `.git/hooks/pre-commit` and make the file executable:

```sh
#!/bin/sh
"$HOME/.own-your-code/bin/own-your-code" hook --git
[ $? -ne 1 ]  # 1 means "wait". Anything else, also a missing program, lets you commit.
```

It lists the risky places and asks one question about each kind of risk, for example "What is in there if this runs twice, or stops halfway?" The skills ask about your actual code.

## In a pull request

An agent in the cloud commits where no reminder runs. This marks the ten riskiest lines in the diff of its pull request, with one question about each. Put it in `.github/workflows/own-your-code.yml`:

```yaml
on: pull_request
permissions:
  contents: read
jobs:
  own-your-code:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v6
        with:
          fetch-depth: 2
      - uses: JakubRzadzki/own-your-code@v0.8.0
```

The summary of the run lists all risky lines. The check never fails the pull request, and it uses the settings of the branch that the pull request goes to.

To go through the questions with your own agent, tell it `explain-back` and the number of the pull request.

## Settings for a project

Add `.own-your-code.json` to the repository. Everything in it is optional.

```json
{
  "mode": "strict",
  "high": ["pricing/*"],
  "ignore": ["generated/*"],
  "off": ["calculates money"],
  "patterns": [
    {"label": "touches billing ledger", "match": "LedgerEntry\\."}
  ],
  "notes": "Jobs are retried up to 3 times. Amounts are in cents."
}
```

`mode` replaces your own mode in this repository. `high`, `ignore` and `patterns` change what counts as risky. `off` switches off a kind of risk, with the name that `check` prints: in a shop, prices are everywhere, so there it can help to mark only the important folders as `high`. `notes` gives the agent facts for better questions.

The settings count once they are committed. Otherwise an agent could switch the reminder off and then commit anything. For the same reason, a commit that changes them is paused too, and `git push` keeps to the old ones until you have seen what a merged branch changes in them. To try them out before that, run `own-your-code check` or `own-your-code history`: both use the file on your disk, and tell you when something in it is wrong. Only `check --base main` uses the settings of `main`, so that a pull request cannot switch off its own check.

## Limits

- The reminder recognises risky code by patterns. It misses some and sometimes flags harmless lines. [Tell me about both](https://github.com/JakubRzadzki/own-your-code/issues/new/choose), so that the next version gets them right.
- It looks just before a command runs, so it cannot see a file that the same command writes and commits.
- The first push of a new repository goes through, because there is nothing to compare it with.
- If the reminder itself breaks, the commit goes through. It must never stop you from working.
- Nothing here can prove that you understood something. An agent can also ignore a skill, and you can skip every question.
- The reminder is tested with the real Claude Code, Copilot CLI, Codex and Gemini CLI, on Linux, macOS and Windows, again every week. For Kiro, Cursor and Copilot in VS Code it only follows their documentation.
- It needs Claude Code 2.1.157, Kiro CLI 3 or Kiro IDE 1.0.182, or anything newer. In Cursor it works in the desktop app; the `grok` command is reported to skip it.

## Work on it

Every line that the reminder misses, or reports for no reason, makes the next version better. [CONTRIBUTING.md](CONTRIBUTING.md) says how to add a pattern.

You need Rust 1.88, Python 3.11 and Git, or anything newer. The Python tests describe what the program has to do and run the real thing, always with a temporary home directory.

```bash
cargo build && python -m unittest discover tests
python tests/real_agents.py codex gemini    # the real agents with a fake model, no account needed
claude plugin eval plugin --runs 1          # the skills on a real model, counts towards your usage
```

Have you found a security problem? [SECURITY.md](SECURITY.md) says how to report it privately.

## License

MIT
