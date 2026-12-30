# Security

Please do not open a public issue for a security problem. [Report it privately](https://github.com/JakubRzadzki/own-your-code/security/advisories/new) instead: only the maintainer sees that. If this page does not open for you, open an issue that says nothing but "I have found a security problem", and wait for an answer.

Say what somebody could do with it, how you can see it, on which system, and with which version (`own-your-code --version`). Fixes come with the next release, and only the newest one gets them.

The program runs on your computer, with your rights, before the commands of your agents. So these are security problems:

- Something in a repository, like a file name, a commit or `.own-your-code.json`, makes the program run a command, write outside of its own files, or tell an agent what to do.
- An install script installs something else than what the release workflow has built.
- The program sends something over the network.

These are not, because the README names them as limits. For the first one there is an [issue form](https://github.com/JakubRzadzki/own-your-code/issues/new/choose):

- The reminder misses a risky line, or reports a harmless one.
- An agent or a person gets around the reminder. `strict` relies on honesty.
