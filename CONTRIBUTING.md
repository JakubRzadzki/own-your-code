# Contributing

The most useful thing is a line that the reminder missed, or one that it should not have reported. The [issue forms](https://github.com/JakubRzadzki/own-your-code/issues/new/choose) are enough for that. If you want to fix it yourself, this is how.

## Add a pattern

1. **Write a sample.** Put a small file with the line into the folder of its kind of risk, for example `tests/samples/risky/writes-or-deletes-data/knex_delete.js`. The program has to report exactly one line in it, with exactly this label. A line that must stay quiet goes into `tests/samples/harmless/`.
2. **See it fail.**

   ```bash
   cargo build && python -m unittest tests.test_samples
   ```

3. **Add the pattern** to `RISKY_LINES` in `src/risk.rs`, next to the others with the same label. If the name of a file is enough to call it risky, `RISKY_FILES` is the place. `regex` in Rust has no lookahead and no lookbehind.
4. **Write a second sample**, the way somebody else would write the same thing: other names, other spaces, other quotes. The pattern has to work for code like the samples, not only for the samples.
5. **Look for false alarms** in projects that you know. If it reports ordinary code all day, make the pattern narrower. A tool that cries wolf gets uninstalled.

   ```bash
   cd ../some-project && ../own-your-code/target/debug/own-your-code history
   ```

6. **Run all checks.** You need Rust 1.88, Python 3.11 and Git, or anything newer. On Windows, the tests of the menu also need `pip install pywinpty`.

   ```bash
   cargo fmt --check
   cargo clippy --all-targets -- -D warnings
   cargo test
   cargo build
   python -m unittest discover tests
   ```

## Add a failure to `learn`

`own-your-code learn` shows what is in `plugin/skills/explain-back/failures.md`. A new row needs a pattern that prevents the failure, a link to somebody who explains it well, and a test that shows it. A story needs a link to the people it happened to.

## What every change has to keep

- When the program itself fails, the commit goes through. It must never stop somebody from working.
- It has no network code, and no new dependency without a very good reason. People trust it because it only reads their code.
- It works on Windows, macOS and Linux. CI runs all three.
- The tests describe what the program has to do. If one is in the way, say why, and do not just change it.
