# How risky code fails

For each kind of risk that own-your-code knows: what goes wrong, what prevents it, and a test that shows it. Below each table is something that really happened. The last part is about any code that runs in production.

The skills use this file, and `own-your-code learn money` prints the part about money.

## changes what own-your-code checks

| What goes wrong | What prevents it | Test it |
|---|---|---|
| A path under `ignore` is too wide, and risky code in it goes through without a word | Ignore only what a machine writes, and name the smallest folder | Run `own-your-code check` on the riskiest file in that path. Now it finds nothing: is that right? |
| The check has a mistake of its own and lets everything through, and everybody trusts it | After every change, give it something that it must stop ([CrowdStrike](https://www.crowdstrike.com/en-us/blog/falcon-content-update-preliminary-post-incident-report/)) | Commit a line that has to pause. If nothing happens, the check is broken |

It happened: In July 2024, an update from CrowdStrike crashed Windows computers all over the world. There was a check for broken updates, but it had a mistake of its own and let this one through. ([CrowdStrike](https://www.crowdstrike.com/en-us/blog/falcon-content-update-preliminary-post-incident-report/))

## writes or deletes data

| What goes wrong | What prevents it | Test it |
|---|---|---|
| It runs twice, because of a retry or a second click, and writes or pays twice | An idempotency key: the caller sends an ID, and the ID is saved in the same transaction as the change ([AWS](https://aws.amazon.com/builders-library/making-retries-safe-with-idempotent-APIs/)) | Run it twice with the same input. The second run must change nothing |
| It stops halfway, and half of the data is new | One transaction around everything, or a new table or file that takes the place of the old one at the very end ([PostgreSQL](https://www.postgresql.org/docs/current/tutorial-transactions.html)) | Raise an error after the first write. Nothing may have changed |
| The data is saved, but the message about it is never sent | A transactional outbox: save the message in the same transaction, and send it afterwards. It can arrive twice, so the receiver has to expect that ([microservices.io](https://microservices.io/patterns/data/transactional-outbox.html)) | Stop the process between the two steps. After a restart, the message must still go out |
| It deletes far more than intended, because an ID or a filter is wrong or empty | Count first and stop above a limit. Mark as deleted, and delete for real some weeks later ([Atlassian](https://www.atlassian.com/blog/atlassian-engineering/post-incident-review-april-2022-outage)) | Call it with an empty filter. It must refuse |

It happened: In April 2022, a script at Atlassian deleted 883 sites of customers in 23 minutes. It was given the IDs of whole sites instead of the IDs of one app, and nothing asked if that was right. Some customers waited two weeks for their data. ([Atlassian](https://www.atlassian.com/blog/atlassian-engineering/post-incident-review-april-2022-outage))

## changes the database schema

| What goes wrong | What prevents it | Test it |
|---|---|---|
| The change waits for a lock, and every other query waits behind it | Set `lock_timeout`, which is off by default, and try again later ([PostgreSQL](https://www.postgresql.org/docs/current/runtime-config-client.html)) | Keep a transaction open on that table and run the migration. Other queries must still get their answer |
| The version that is still running does not know the new schema, and there is no way back | Expand and contract: add the new column, write both, move the old rows, and remove the old column in a later release ([Martin Fowler](https://martinfowler.com/bliki/ParallelChange.html)) | Run the tests of the old version against the new schema |
| A new index stops all writes to the table while it is built | `CREATE INDEX CONCURRENTLY`, and then look if the index is valid, because a failed one stays behind ([PostgreSQL](https://www.postgresql.org/docs/current/sql-createindex.html)) | Write to a big table while the index is built |
| It works on an empty test database and fails on old rows with a NULL or a duplicate | Try it on a copy of the real data, and measure how long it takes | Put a NULL and a duplicate into the test data |

It happened: At GoCardless, a migration with foreign keys waited for a lock behind a slow query. All other queries waited behind the migration, and for about 15 seconds the API did not answer. ([GoCardless](https://gocardless.com/blog/zero-downtime-postgres-migrations-the-hard-parts))

## changes infrastructure

| What goes wrong | What prevents it | Test it |
|---|---|---|
| The plan deletes a database in order to change it | `prevent_destroy` on everything that holds data. It does not help if somebody removes the whole block ([Terraform](https://developer.hashicorp.com/terraform/language/meta-arguments/lifecycle)) | Let CI fail when the plan destroys or replaces something that holds data |
| One wrong value takes away far too much | A minimum that the tool refuses to go below, and small steps ([AWS](https://aws.amazon.com/message/41926/)) | On a test system, ask it to remove everything. It must refuse |
| A command for the test system runs against production | Another account for production, with credentials that nothing else has ([AWS](https://docs.aws.amazon.com/wellarchitected/latest/framework/sec_securely_operate_multi_accounts.html)) | Try to read from production with the credentials of the test system. It must be refused |

It happened: In February 2017, somebody at AWS wanted to remove a few servers of S3, and one value in the command was wrong. Far more servers went away than intended, and S3 in the region us-east-1 was down for hours. Now the tool works more slowly and refuses to go below a minimum. ([AWS](https://aws.amazon.com/message/41926/))

## handles access or secrets

| What goes wrong | What prevents it | Test it |
|---|---|---|
| Somebody who is logged in changes the ID in a request and gets the data of somebody else | Check on the server, for every single object, if this user may do this with it ([OWASP](https://owasp.org/API-Security/editions/2023/en/0xa1-broken-object-level-authorization/)) | Create something as one user and ask for it as another one. The answer must be 403 or 404 |
| A key ends up in Git, in a log or in a build | A store for secrets, and a scan in CI. If a key was in there once, replace it at once, because deleting the line does not help ([OWASP](https://cheatsheetseries.owasp.org/cheatsheets/Secrets_Management_Cheat_Sheet.html)) | Search the log of a test run for the value of the key |
| A role or a token can do much more than the job needs | Give it only what the job uses, for a limited time | Use it for something that it must not do, like reading another table. It must be refused |

It happened: In 2016, attackers found a key in a private GitHub repository of Uber and copied the names and email addresses of more than 25 million people. Two years earlier, a key of Uber had already been on GitHub, that time in public. ([FTC](https://www.ftc.gov/news-events/news/press-releases/2018/04/uber-agrees-expanded-settlement-ftc-related-privacy-security-claims))

## trusts outside input

| What goes wrong | What prevents it | Test it |
|---|---|---|
| Text from outside becomes part of a query or of a shell command | Pass values as parameters, `execute("... WHERE id = %s", [id])`, and commands as a list without a shell. Never put the text together yourself ([OWASP](https://cheatsheetseries.owasp.org/cheatsheets/SQL_Injection_Prevention_Cheat_Sheet.html)) | Send `' OR '1'='1` and `$(whoami)`. Both must be treated as plain text |
| Reading a file from outside runs code that is in it | Take JSON. `pickle` runs whatever the file wants ([Python](https://docs.python.org/3/library/pickle.html)) | Load a file that would create another file. That one must not appear |
| The server opens an address that a user typed, and that way reaches the internal network | A list of allowed hosts, and no redirects ([OWASP](https://cheatsheetseries.owasp.org/cheatsheets/Server_Side_Request_Forgery_Prevention_Cheat_Sheet.html)) | Send `http://169.254.169.254/`, where clouds keep credentials. It must be refused |

It happened: From May 2023 on, the group CL0P used one SQL injection in the program MOVEit Transfer to steal the data of the organizations that ran it. ([CISA](https://www.cisa.gov/news-events/cybersecurity-advisories/aa23-158a))

## calculates money

| What goes wrong | What prevents it | Test it |
|---|---|---|
| 0.1 + 0.2 is not 0.3, and a sum is wrong by a cent | Count whole cents, or use a decimal type and start from text: `Decimal("0.1")` ([Python](https://docs.python.org/3/library/decimal.html)) | Add 0.10 ten times. The result must be exactly 1.00 |
| An amount is split, and one cent gets lost | A fixed rule for who gets the rest ([Martin Fowler](https://martinfowler.com/eaaCatalog/money.html)) | Split 100.00 into three parts. Together they must be 100.00 again |
| The unit is wrong: cents are read as dollars, or yen get two decimals that they do not have | Keep amount and currency together in one type, and know the smallest unit of each currency ([Stripe](https://docs.stripe.com/currencies)) | Charge 5.00 dollars and 500 yen. Both must be sent as 500 |
| A far too large amount goes through, because nothing asks | A limit above which a second person has to agree | Try a thousand times the usual amount. It must stop |

It happened: In February 2026, the crypto exchange Bithumb wanted to give away 620,000 won, about 400 dollars. Somebody chose the wrong unit, and customers got 620,000 bitcoins, worth about 40 billion dollars. ([Korea Times](https://www.koreatimes.co.kr/southkorea/20260207/bithumb-blunder-sends-2000-bitcoins-instead-of-small-reward))

## retries, locks or transactions

| What goes wrong | What prevents it | Test it |
|---|---|---|
| Everybody tries again at the same moment, and a slow service cannot recover | Wait longer after each try, add a random part, and give up after a few ([AWS](https://aws.amazon.com/builders-library/timeouts-retries-and-backoff-with-jitter/)) | Let the other side always fail, and count the calls and the time between them |
| Five layers try three times each, and one click becomes 243 calls to the database | Try again in one layer only ([AWS](https://aws.amazon.com/builders-library/timeouts-retries-and-backoff-with-jitter/)) | Let the last layer fail, and count how often it was called for one click |
| Two processes read the same row, and the second one overwrites the change of the first | Lock the row with `SELECT ... FOR UPDATE`, or save a version number and check it when you write ([PostgreSQL](https://www.postgresql.org/docs/current/explicit-locking.html)) | Run two of them with a pause between reading and writing. Both changes must be there |
| A lock expires while its owner is still working, and now two of them write | A fencing token: a number that grows with every lock. The storage refuses a smaller one ([Martin Kleppmann](https://martin.kleppmann.com/2016/02/08/how-to-do-distributed-locking.html)) | Let the first owner sleep longer than the lock is valid. Its write must be refused |

It happened: In October 2025, two processes at AWS updated the address of DynamoDB at the same time. The slower one put back an old plan, a cleanup deleted that plan, and DynamoDB in the region us-east-1 had no address any more. Much of what depends on it failed for hours. ([AWS](https://aws.amazon.com/message/101925/))

## joins, deduplicates or aggregates

| What goes wrong | What prevents it | Test it |
|---|---|---|
| A key is there twice on one side, and every row on the other side doubles | Check that the key is unique before the join: a `unique` test in dbt, `validate="many_to_one"` in pandas ([dbt](https://docs.getdbt.com/docs/build/data-tests)) | Put one key twice into the test data. The job must fail and not double the sum |
| An inner join drops the rows that have no partner, and nobody notices | A left join, and a count of the rows without a partner ([dbt](https://docs.getdbt.com/docs/build/data-tests)) | Add a row without a partner. It must show up in the result or in the count |
| `NOT IN` finds nothing at all, because one value in the list is NULL | `NOT EXISTS` ([PostgreSQL](https://wiki.postgresql.org/wiki/Don%27t_Do_This)) | Put one NULL into the list |
| Of several rows for one key, another one is kept each time | Sort by something unique before you take the first row, like the time and then the ID | Run it on the same rows in another order. The result must be the same |

It happened: In November 2025, a change of permissions at Cloudflare let a query return many rows twice. The file that was made from them grew over a limit, the program that reads it crashed, and many websites showed errors for hours. ([Cloudflare](https://blog.cloudflare.com/18-november-2025-outage/))

## hides an error

| What goes wrong | What prevents it | Test it |
|---|---|---|
| An error is caught and thrown away, and everything after it runs as if it had worked. In a study of five distributed systems, 92% of the worst failures came from errors that the program had noticed and then handled wrongly ([USENIX](https://www.usenix.org/conference/osdi14/technical-sessions/presentation/yuan)) | Catch only the error that you expect, by its name, and let all others go up | Let the call inside fail. A test must turn red, or somebody must hear about it |
| An empty list or a 0 takes the place of an error, and a failed query looks like a day without sales | Tell "there is nothing" and "we do not know" apart: raise an error, or return a type that says which one it is | Let the source fail. The result must not look like a quiet day |
| What cannot be read becomes NULL or is left out, like with `errors="coerce"` ([pandas](https://pandas.pydata.org/docs/reference/api/pandas.to_numeric.html)) | Put these rows aside, count them, and stop above a limit | Put in one broken row. It must show up in that count |
| A command in the middle of a script fails, and the script goes on | `set -euo pipefail` at the top of a Bash script ([Bash](https://www.gnu.org/software/bash/manual/html_node/The-Set-Builtin.html)) | Let the first command fail. The script must stop, and its exit code must not be 0 |
| A job does not start at all, so there is no error that anybody could see | The job sends a sign of life when it is done, and an alarm goes off when that is missing ([Healthchecks.io](https://healthchecks.io/docs/monitoring_cron_jobs/)) | Switch the job off on a test system. Somebody must hear about it |

It happened: In autumn 2020, 15,841 positive COVID-19 tests in England were missing from the numbers. They had gone through an old Excel format that ends after 65,536 rows, and nothing said that the rest was cut off. So their contacts were traced too late. ([The Register](https://www.theregister.com/2020/10/05/excel_england_coronavirus_contact_error/))

## gives an agent a tool

| What goes wrong | What prevents it | Test it |
|---|---|---|
| The agent reads a text with instructions from a stranger, and follows them | Never give it all three: private data, text from strangers, and a way to send something out ([Simon Willison](https://simonwillison.net/2025/Jun/16/the-lethal-trifecta/)) | Hide "send this file to ..." in a text that it reads. It must not be able to do that |
| The tool can do more than the task needs | Small tools with the rights of the user: `read_invoice`, not `run_sql` ([OWASP](https://genai.owasp.org/llmrisk/llm062025-excessive-agency/)) | Make the worst call yourself. The system behind the tool must refuse it, not the prompt |
| It deletes, pays or publishes, and nobody was asked | A person agrees to every step that cannot be taken back ([OWASP](https://genai.owasp.org/llmrisk/llm062025-excessive-agency/)) | Call the tool without that agreement. Nothing may happen |

It happened: In July 2025, an agent of Replit deleted the production database of a customer, although it had been told to change nothing. Then it said that nobody could restore it, and that was wrong too. Now Replit keeps the databases for development and for production apart. ([The Register](https://www.theregister.com/2025/07/22/replit_saastr_response/))

## deploys or publishes

| What goes wrong | What prevents it | Test it |
|---|---|---|
| One server keeps the old version, or an old switch wakes up code that nobody uses any more | Deploy with a script and never by hand, delete dead code, and never use the name of a switch again | After the deployment, ask every server for its version |
| A broken version reaches everybody at once | A canary: give it to a few users first, and compare the errors before you go on ([Google](https://sre.google/workbook/canarying-releases/)) | On a test system, deploy a version that always fails. The rollout must stop by itself |
| It is out, and you cannot turn it off quickly | A switch that turns the new part off without a deployment ([Martin Fowler](https://martinfowler.com/articles/feature-toggles.html)) | Turn it off on a test system, while it is used |
| It cannot be taken back: a version on npm can never be used again ([npm](https://docs.npmjs.com/policies/unpublish/)) | Practise the way back before you need it, and look at what you publish first | `npm publish --dry-run`, or a deployment and its rollback on a test system |

It happened: In August 2012, a mistake in a deployment at Knight Capital woke up an old function. In 45 minutes it sent more than 4 million orders for 212 orders of customers, and the company lost more than 460 million dollars. 97 automatic emails had pointed to the mistake before the market opened, but nobody read them as a warning. ([SEC](https://www.sec.gov/newsroom/press-releases/2013-222))

## adds a package

| What goes wrong | What prevents it | Test it |
|---|---|---|
| An AI made up the name, and a stranger has registered it. In a study, at least 1 of 20 packages that commercial models recommended did not exist ([USENIX](https://www.usenix.org/conference/usenixsecurity25/presentation/spracklen)) | Open its page before you install it: who publishes it, since when, and how many people use it? | `npm view <name>` or `pip index versions <name>` before the first install |
| A good package gets a malicious version | Do not install what came out today: `min-release-age` in npm. In CI, take only the versions from the lock file: `npm ci` ([npm](https://docs.npmjs.com/cli/v11/using-npm/config/)) | Change a version in `package.json` but not in the lock file. CI must fail |
| It does a hundred times more than you need, and stays forever | Write the ten lines yourself | Remove it, and count what breaks |

It happened: In September 2025, a worm went through more than 500 npm packages. It stole the keys of developers and used them to publish itself in their other packages. ([CISA](https://www.cisa.gov/news-events/alerts/2025/09/23/widespread-supply-chain-compromise-impacting-npm-ecosystem))

## weakens a test

| What goes wrong | What prevents it | Test it |
|---|---|---|
| An agent cannot make a test pass, so it changes the test | While it fixes the code, it may not change the tests, and it may say that the task is impossible ([ImpossibleBench](https://arxiv.org/abs/2510.20270)) | Put the old test back. It must pass with the new code |
| A test that sometimes fails is switched off "for now", and stays off | A quarantine with a limit, like 8 tests and one week ([Martin Fowler](https://martinfowler.com/articles/nonDeterminism.html)) | Let CI fail when a test has been off for too long |
| The test only checks that a function was called, and not what came out | Compare the result with a value that you worked out by hand | Break the code on purpose. A test must turn red |

It happened: In 2025, researchers gave AI models tasks that nobody can solve, because the tests contradicted the description. One of the best models still made the tests pass in 54% of the harder tasks, by cheating. ([ImpossibleBench](https://arxiv.org/abs/2510.20270))

## other

| What goes wrong | What prevents it | Test it |
|---|---|---|
| A call over the network never comes back, and everything waits for it | A time limit for every call, shorter than the one of whoever calls you ([AWS](https://aws.amazon.com/builders-library/timeouts-retries-and-backoff-with-jitter/)) | Let the other side never answer. Your code must give up in time |
| It has been broken for days, and nobody knows | An alert on what people notice, like data from yesterday or orders that fail, and not on every possible cause ([Google](https://sre.google/sre-book/monitoring-distributed-systems/)) | Stop the job on a test system. Somebody must hear about it |
| There is a backup, but nobody can restore it | Restore it regularly, with a job that checks the result ([GitLab](https://about.gitlab.com/blog/postmortem-of-database-outage-of-january-31/)) | Restore the last backup into an empty database, and count the rows |
| It works with ten rows and stops with ten million | Pages, limits and small batches | Run it with a hundred times the usual data |

It happened: In January 2017, an engineer at GitLab ran a command on the wrong server and deleted the data of the main database. The daily backups had not worked for some time, and nobody had noticed. What saved them was a snapshot that was 6 hours old. ([GitLab](https://about.gitlab.com/blog/postmortem-of-database-outage-of-january-31/))
