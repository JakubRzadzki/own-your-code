# Changelog

What is new for people who use own-your-code. The release workflow publishes the newest part with each release.

## 0.8.0

Versions 0.4.3 to 0.7.0 were never published, so this is everything since 0.4.2.

**Learn from what went wrong**

- `own-your-code learn` shows for 15 kinds of risk how such code fails, what prevents it, how you test it, and something that really happened, with the sources. The skills use the same list to find holes and to teach you on your own code.
- The new skill `session-notes` writes down what went wrong in a session, where, what solved it and how to avoid it. In Claude Code, the next session starts with these notes. In all agents, a paused commit shows those about its files.
- The new skill `silent-failures` finds what goes wrong without anybody noticing, keeps it in a table with the fix, and fixes it one by one, each with a test. Your agent knows what is still open and fixes it when it changes the same place anyway.
- What you got wrong in `explain-back` comes back after 3, 14 and 60 days. `own-your-code review` lists it, and `own-your-code stats` shows with which kind of risk you have the most trouble.

**Find more of it**

- `own-your-code history` shows how many of your last 200 commits it would have paused, and why.
- `git push` is paused too, if it sends risky code that no commit was paused for, like a merged branch of an agent in the cloud.
- A GitHub Action marks the riskiest lines of a pull request, with one question about each. There is also an entry for [pre-commit](https://pre-commit.com).
- Four new kinds of risk: a commit that hides an error, weakens a test, adds a package or trusts what comes from outside. The others are found in more libraries, and in SQL that is spread over two lines.
- `"off"` in `.own-your-code.json` switches off one kind of risk.

**Changed**

- The settings of a project count only once they are committed. If your `.own-your-code.json` is not in Git yet, commit it.
- `own-your-code status` says when the program was installed and how to update it.

## 0.4.2

- The reminder leaves out lines inside Python docstrings.

## 0.4.1

- Inside WSL, the agents of Windows do not count as found any more.

## 0.4.0

The first release: four skills, a commit reminder in three modes, and a menu that installs them for Claude Code, GitHub Copilot, Kiro, Codex, Cursor, Gemini CLI and OpenCode.
