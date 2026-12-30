//! What counts as high risk: patterns for changed lines, and for the files they are in.

use std::borrow::Cow;
use std::collections::HashSet;

use regex::Regex;
use serde_json::Value;

use crate::config::Mode;

/// The settings of a project, in its main folder.
pub const SETTINGS: &str = ".own-your-code.json";

/// Files that are no code: texts, data, and what a program has written.
const NO_CODE: &str =
    "*.md *.txt *.rst *.lock *-lock.* *.sum *.svg *.csv *.snap *.min.* *.po *.pot";

/// Files with tests. Only "weakens a test" looks at them.
const TESTS: &str = "test/* tests/* */test/* */tests/* __tests__/* */__tests__/* test_* */test_* \
    tests.py */tests.py conftest.py */conftest.py *_test.go *_test.py *_test.rb *_spec.rb \
    *.test.* *.spec.*";

/// Classes with tests. Here, upper and lower case count on Windows too: Latest.java is no test.
const TEST_CLASSES: &str = r"(Test|Tests|IT)\.(java|kt|cs|php)$";

// `#` starts a comment in Python/shell/YAML, unless it is a Rust attribute (`#[tool]`, `#![...]`).
// Triple quotes are not here: one line cannot tell a docstring from SQL (see docstring.rs).
const COMMENT: &str = r#"^\s*(#[^\[!]|#\s*$|//|/\*|\*\s|--\s|<!--)"#;

/// What to ask about each label where no agent is around to ask about the code itself. The riskiest
/// comes first: what decides about all the others, what cannot be undone, and what lets others in.
pub const QUESTIONS: [(&str, &str); 14] = [
    ("changes what own-your-code checks", "Which code will no longer pause?"),
    (WRITES_DATA, "What is in there if this runs twice, or stops halfway?"),
    (
        "changes the database schema",
        "What happens to existing rows, and to the version that is still running?",
    ),
    ("changes infrastructure", "What does applying this delete, restart or open to the internet?"),
    ("handles access or secrets", "Who can do something now that they could not do before?"),
    (TRUSTS_INPUT, "What is the worst text someone could send here?"),
    ("calculates money", "Who rounds, when, and in which currency?"),
    ("retries, locks or transactions", "What happens if two of these run at the same moment?"),
    (
        "joins, deduplicates or aggregates",
        "Which rows disappear or double when a key is missing or duplicated?",
    ),
    (HIDES_ERROR, "Who finds out when this fails, and how?"),
    ("gives an agent a tool", "What is the worst call a model could make with this?"),
    ("deploys or publishes", "How do you take it back?"),
    (ADDS_PACKAGE, "Who publishes it, and have you opened its page?"),
    (WEAKENS_TEST, "Which behaviour is no longer checked?"),
];

/// For everything that the project added itself.
const OTHER_QUESTION: &str = "What breaks first if this is wrong?";

pub fn question_about(label: &str) -> &'static str {
    let question = QUESTIONS.iter().find(|(known, _)| *known == label);
    question.map_or(OTHER_QUESTION, |(_, question)| question)
}

/// How risky a label is, compared to the others: 0 is the riskiest. That is what the project added.
pub fn rank(label: &str) -> usize {
    QUESTIONS.iter().position(|(known, _)| *known == label).map_or(0, |index| index + 1)
}

const WRITES_DATA: &str = "writes or deletes data";

/// These two need more than one line, so reminder.rs finds them.
pub const WEAKENS_TEST: &str = "weakens a test";
pub const ADDS_PACKAGE: &str = "adds a package";

/// The only kind that is good when it goes away, so reminder.rs looks only at new lines.
pub const HIDES_ERROR: &str = "hides an error";

/// This rule comes last, because a DELETE with outside input is first of all a DELETE.
const TRUSTS_INPUT: &str = "trusts outside input";

/// A longer line is no code that someone wrote, but for example a whole program in JavaScript. There,
/// almost everything can be found.
const MAX_LINE: usize = 2000;

/// What makes a changed line high risk. The first match wins.
/// `(?x)` is like re.VERBOSE in Python: spaces, line breaks and comments are only for the reader.
/// Every pattern has a line that shows it in tests/samples.
const RISKY_LINES: [(&str, &str); 9] = [
    (
        WRITES_DATA,
        r#"(?x)
        # SQL
        (?i: \b( insert\s+(into|overwrite) | delete\s+from | merge\s+into | truncate\s+table
            | alter\s+table | drop\s+(table|column|database|index)
            | update\s+\S+(\s+(as\s+)?\w+)?\s+set )\b )
        # Spark, Delta Lake, Glue and pandas
        | \.( saveAsTable | insertInto | writeTo | to_sql | toTable )\s*\( | \.writeStream\b
        | \.write\s*( \.\s*\w | \\?$ ) | mode\(\s*["'](append|overwrite) | \.when(Not)?Matched\w*\(
        | \bwrite_dynamic_frame\b | \.( to | write | sink )_( parquet | csv | excel | orc | delta )\(
        # MongoDB, Prisma and other libraries that take an object
        | \.( bulk_create | deleteMany | delete_many | updateMany | update_many | deleteOne | updateOne
            | insertOne | insertMany | findOneAndUpdate | findOneAndDelete | upsert )\s*\(
        | \.( create | update | delete | destroy )\s*\(\s*\{
        # S3, DynamoDB, SQS, EventBridge, Kinesis, Step Functions and Glue
        | \.( put_object | delete_object | delete_objects | copy_object | upload_file | upload_fileobj
            | put_item | update_item | delete_item | batch_write_item | batch_writer | put_events
            | put_records? | start_execution | start_job_run )\s*\(
        | (sqs|queue)\w*\.send_message(_batch)?\(
        | \.send_message(_batch)?\(\s*( QueueUrl | MessageBody | Entries )\b
        | \bnew\s+( Put | Update | Delete | BatchWrite )\w*Command\(
        # Redis
        | \.( flushdb | flushall | hset | hdel | hmset | setex | lpush | rpush | sadd | srem | zadd
            | zrem | xadd )\( | \bredis\w*\.( set | delete )\(
        # A connection, as in db.delete(user) and db.query(User).filter(old).delete()
        | (?i: session | db | conn | connection | repo | repository | \btx | _tx )( \. | \b.*\)\. )
            ( add | add_all | bulk_\w+ | delete | del | remove | merge | commit | insert | update
            | Delete | Create | Save | Commit | Updates? )\(
        # Django, Hibernate, Spring, Mongoose, TypeORM and Entity Framework
        | \.objects\b.*\.a?( update | delete | create | get_or_create | update_or_create | bulk_\w+ )\(
        | \.( saveAll | saveAndFlush | deleteById | deleteAll\w* | findByIdAndDelete
            | findByIdAndUpdate | SaveChanges(Async)? )\(
        | \.save\(\s*[^)\s] | \.persist\(\s*[a-z] | \bawait\s.*\.( save | delete | destroy )\(\)
        | @Transactional\b
        # Files
        | \bf?open\(\s*( ( [^()] | \([^()]*\) )*,\s* )?( mode\s*=\s* )?["'][rbt]*[wax+][bt+]*["']
        | \.write_(text|bytes)\( | \bshutil\.( move | copy\w* )\( | \brmtree\( | \.unlink\(
        | \bfs::( write | remove_file | remove_dir | remove_dir_all | rename )\(
        | \bfs\.( promises\. )?( writeFile | writeFileSync | rm | rmSync | rmdir | rmdirSync
            | unlinkSync | truncate )\(
        | \bos\.( Remove | RemoveAll | remove | WriteFile | Create | Rename )\(
        | \bFiles?\.( write | copy | move | delete )\w*\(
        # Commands and requests
        | \brm\s+-\w*r | \baws\s(.*\s)?s3\s+( rm | rb | mv | sync | cp )\b | \bdropdb\b
        | \bkubectl\s(.*\s)?( delete | apply | scale )\b
        | \bterraform\s(.*\s)?( apply | destroy )\b
        | \bhelm\s(.*\s)?( upgrade | install | uninstall | rollback )\b
        | \bmethod\s*[:=]\s*["'](?i: DELETE | PUT | PATCH )\b
        | \b( axios | requests | httpx )\.( delete | put | patch )\("#,
    ),
    (
        "joins, deduplicates or aggregates",
        r#"(?x)
        \bJOIN\s+\w | \bGROUP\s+BY\b
        | (?i: \b( left | right | inner | full | cross | outer )\s+join\b
            | \bjoin\s+\S+(\s+(as\s+)?\w+)?\s+( on\s+\S+\s*= | using\s*\( )
            | \bgroup\s+by( \s*$ | \s+[\w("`$] ) | \bselect\s+distinct\b | \brow_number\b )
        | \b(dropDuplicates|drop_duplicates)\( | \.group_?[bB]y\( | \.merge\(\s*\w+\s*,
        # events.join(devices, "id"), also over several lines, but not ", ".join(names)
        | (^|[^"'])\.join\(\s*( [\w.]+(\[[^\]]+\])?\s*, | $ )
        | \.join\(( \s*([\w.]+\.)?broadcast\( | .*\b(on|how)\s*= )"#,
    ),
    (
        "handles access or secrets",
        r"(?xi)
        password | passwd | secret | api_?key | access_?token | private_?key | \boauth
        | \bjwt | jwt\b | _jwt | \bbearer\b | \biam\b | assume_?role
        | is_?(admin|staff|superuser) | require_?(login|auth) | login_required
        | authori[sz]e | authenticate | \bpermissions?\s*[:=]
        | permission_?(classes|denied|required) | (has|check|require)_?perm(ission)?s?\b
        | \bhas_?(any_?)?(role|authority)\b | permit_?all
        # Which websites may call this
        | access-control-allow | \bcors_?(origin|allow|middleware) | \bcors\( | @CrossOrigin\b
        | allow_?origins?\b | \bcsrf",
    ),
    (
        "calculates money",
        // Handles snake_case, SCREAMING_SNAKE_CASE, camelCase and PascalCase without matching
        // words like "accost", "costume" or "COSTLY".
        r"(?x)
        (?: ^ | [^a-zA-Z] )
        (?: PRICE | COST | AMOUNT | INVOICE | REFUND | PAYMENT | BILLING | CURRENCY ) S?
        (?: $ | [^a-zA-Z] )
        |
        (?: ^ | [^a-zA-Z] )
        (?: price | cost | amount | invoice | refund | payment | billing | currency ) s?
        (?: $ | [^a-zA-Z] | [A-Z] )
        |
        (?: ^ | [^a-zA-Z] | [a-z] )
        (?: Price | Cost | Amount | Invoice | Refund | Payment | Billing | Currency ) s?
        (?: $ | [^a-zA-Z] | [A-Z] )",
    ),
    (
        "retries, locks or transactions",
        r"(?xi)
        \bretr(y|ies)\b | \block\( | \bmutex\b | \bsemaphore\b | \btransaction\b | \brollback\b
        | \bidempoten",
    ),
    (
        "gives an agent a tool",
        r#"(?x)
        @tool\b | @\w+\.tool\b | \#\[(?:[\w:]+::)?tool\b
        | \b( registerTool | function_tool | StructuredTool | bind_tools )\b | \bserver\.tool\(
        | \btools["']?\s*[:=]\s*\[\s*( [^\]\s] | $ )"#,
    ),
    (
        "changes infrastructure",
        r"(?x)
        # An object of Kubernetes
        ^kind:\s*( Deployment | StatefulSet | DaemonSet | Job | CronJob | Ingress | ConfigMap
            | Secret | Service(Account)? | (Cluster)?Role(Binding)? | PersistentVolumeClaim
            | NetworkPolicy )\b
        | \bRemovalPolicy\.DESTROY\b",
    ),
    (
        HIDES_ERROR,
        // First something that catches every error, whatever it is. Then nothing, the next round of a
        // loop, or an empty value. Both can be on one line, or on two (see risk_of_two).
        r#"(?x)
        ( \bexcept( \s*: | \s[^:]*\b(Base)?Exception\b[^:]*: ) # Python
            # JavaScript and TypeScript
            | \bcatch\s*( \(\s*[a-z_$][\w$]*(\s*:\s*(any|unknown))?\s*\) )?\s*\{
            | \.catch\(\s*( (async\s*)?( \w+ | \(\s*\w*\s*\) )\s*=> | function\s*\(\w*\) )
            # Java, Kotlin, C#, PHP and C++
            | \bcatch\s*\([^)]*( \b( Exception | RuntimeException | Throwable | Error )\b | \.{3} )[^)]*\)
            # Go, Rust, Ruby and PL/SQL
            | \berr\s*!=\s*nil\s*\{ | \bErr\(_\w*\)\s*=>
            | \brescue\b( \s+( StandardError | Exception )\b )?( \s*=>\s*\w+ )?
            | (?i: \bwhen\s+others\s+then\b ) )
        [\s{]*( \#.*\n | //.*\n | /\*.*\*/ )?[\s{]*
        ( \} | ( pass | continue | next | end | return | \.{3} | ( return\s+ )?( [tT]rue | [fF]alse )
                | ( return\s+ | [\w.$>-]+\s*=\s* )?
                    ( None | null | NULL | nil | undefined | 0 | "" | '' | \(\) | \[\] | \(?[\w.]*\{\}\)?
                    | (\w+\.)?[eE]mpty\w*(<\w*>)?(\(\))? | new\s+\w+(<\w*>)?\(\)
                    | ( dict | list | set | array | pd\.DataFrame )\(\) )
                )( ,\s*( nil | false | "" ) )*[\s;,)}]*( \#.* | //.* | /\*.* )?$ )
        | \.catch\(\s*(\w+\.)?noop\s*\) | \bsuppress\(\s*(Base)?Exception\b
        | \bErrorActionPreference\s*=\s*["']?(?i:SilentlyContinue|Ignore)\b
        | \bignore_errors:\s*(true|yes)\b
        # Leaves out what it cannot read
        | \berrors\s*=\s*["']coerce | \bon_bad_lines\s*=\s*["']skip | \berror_bad_lines\s*=\s*False\b
        | \bDROPMALFORMED\b"#,
    ),
    (
        TRUSTS_INPUT,
        r#"(?x)
        # Runs a text as code, or as a command
        (^|[^\w.]) ( eval | exec | shell_exec )\( | \bnew\s+Function\( | \bshell\s*[=:]\s*[tT]rue\b
        | \bos\.( system | popen )\( | \b( execSync | child_process\.exec | getRuntime\(\)\.exec )\(
        | \bexec\.Command\w*\(.*"-c"
        # Reads a format that can run code
        | \b( c?[pP]ickle | joblib | [mM]arshal )\.loads?\( | \bread_pickle\(
        | \byaml\.( load\([^,]*\) | unsafe_load\( ) | \bUnsafeLoader\b | =\s*yaml\.Loader\b
        | \bObjectInputStream\( | \bunserialize\([^,]*\)
        # Accepts every certificate. JavaScript is not here, because rejectUnauthorized is about access.
        | \bverify(_ssl)?\s*=\s*False\b | \bcheck_hostname\s*=\s*False\b | \b( CERT | VERIFY )_NONE\b
        | \bInsecureSkipVerify\s*[:=]\s*true\b | \bCURLOPT_SSL_VERIFY\w+\W+( false | 0 )\b
        | \bcurl\s(.*\s)?( -\w*k | --insecure )\b
        | (?i: \btrust_?all_?\w*( cert | strategy ) | accept_?( any | invalid )\w*cert )
        # Puts a text into a page as HTML
        | \bdangerouslySetInnerHTML\b | \bv-html= | \[innerHTML\]= | \{@html\b | \{!!.*!!\}
        | \.innerHTML\s*\+?=\s*( [^\s=;"'`] | ["'`].*( \$\{ | ["'`]\s*\+ ) | `[^`]*$ | $ )
        | \.insertAdjacentHTML\( | \)\.html\(\s*[^)\s"'] | \bmark_safe\( | \.html_safe\b
        | \|\s*safe\b | \{\{.*\|\s*raw\b | \bautoescape\s*=\s*False\b
        | \b( Html\.Raw | template\.HTML | bypassSecurityTrust\w+ )\(
        # Puts a value into the text of a query, instead of next to it
        | ( \.\$? | -> )( [eE]xec\w* | [qQ]uery( Row | For\w+ | Raw\w* )? | raw | \w+Raw
            | sql | prepareStatement | create(Native)?Query )\(\s*( (\w+\.)?text\(\s* )?
            ( [fF][rR]?["'] | \$@?" | &?format!\( | fmt\.Sprintf\( | `[^`]*\$\{ | "[^"]*( \$[a-zA-Z{] | \#\{ )
            | ["'].*["']\s*( %\s*[\w(] | \+\s*[^\s"'`] | \.format\( | \.\s*\$ ) )
        | \.where\(\s*"[^"]*\#\{ | ( [fF][rR]?["'] | \$@?" ).*\bSELECT\b.*\{\w | (^|\W)`\s*SELECT\b.*\$\{
        | \b( SELECT\b.*\bFROM | WHERE | AND | VALUES )\b.*( [='(]\s*%?\{\w | '%?( \$[a-zA-Z{] | \#\{ )
            | ["']( \s+%\s*[\w(] | \s*\+\s*[^\s"'`] | \.format\( ) )"#,
    ),
];

/// SQL that goes on in the next line, like "UPDATE users" and then "SET active = false". Each part
/// can be a text of its own, so there may be quotes in between, and a +, a . or a \.
const TWO_LINES: &str = r#"(?xi)
    (^|["'`]) \s* ( update(\s+[^\s;]+(\s+(as\s+)?\w+)?)? | delete | insert | merge )
    [\s"'`+.\\]* \n [\s+.]* (f?["'`]+)? \s*
    ( set | \S+\s+set | from | into )\b"#;

/// Turns a test off, or lets it pass whatever happens.
const TURNS_TEST_OFF: &str = r#"(?x)
    # Python
    \bpytest\.mark\.(skip|skipif|xfail)\b | \bpytest\.(skip|xfail|importorskip)\(
    | @(unittest\.)?(skip\w*|expectedFailure)\b | \bskipTest\( | \bSkipTest\b
    # JavaScript and TypeScript
    | \b(it|test|describe|context|suite)(\.\w+)*\.(skip\w*|only|todo|fixme|fails|failing)(\.\w+)*\(
    | (^|[^\w.])(xit|xdescribe|xcontext|xtest|fit|fdescribe|fcontext)[\s(]+["'`]
    # Java, Kotlin, C#, PHP, Ruby, Go and Rust
    | @(Disabled|Ignore)\b | \[Ignore\b | \bSkip\s*=\s*" | \bmarkTest(Skipped|Incomplete)\b
    | ^\s*(skip|pending)\s+["'] | \bskip:\s*(true\b|["'])
    | \b(t|b|tb|T\(\))\.Skip(f|Now)?\( | \#\[ignore
    # assert True, assertTrue(true), Assert.IsTrue(true), assert.True(t, true), expect(true)
    | \bassert\s+[tT]rue\s*(,|;|\#|$) | \bexpect\(\s*true\s*\)
    | (?i: \bassert(_?true|\.ok|\.is_?true|\.true)?!?\(\s*(t,\s*)?true\s*[,)] )"#;

/// Compares what the program does with what it should do.
const CHECKS: &str = r"(?x)
    \bassert\w*\s*[(!.] | \bassert(_\w+)?\s+[^\s,}=] | \bAssert\.\w+\( | \b(ASSERT|EXPECT)_\w+\(
    | \b[eE]xpect\w*\s*[({] | \brefute\w*\b | \bverify\w*\s*[({] | \.[sS]hould\b
    | \bpytest\.(raises|warns)\( | \brequire\.\w+\( | \bt\.(Error|Fatal|Fail)\w*\(";

/// What looks like one of these and is not. It is taken out of a line before the rules see it.
const HARMLESS: &str = r"(?x)
    # Puts a path or a text together, not two tables
    \b( \w*[pP]ath(\.(posix|win32))? | osp | op | File | String )\.join\b
    # Is a function with this name, and does not run anything
    | \b( def | function | async )\s+( eval | exec )\b
    | @Transactional\([^)]*readOnly\s*=\s*true
    # Protects a form
    | \{%\s*csrf_token";

/// Files where other lines count too: every line, or only those that match the last item.
const RISKY_FILES: [(&str, &str, &str); 6] = [
    ("changes what own-your-code checks", SETTINGS, ""),
    ("changes the database schema", "*migrations/* *migration/* *schema.prisma *schema.sql", ""),
    (
        "changes infrastructure",
        "*.tf *cloudformation* Dockerfile Dockerfile.* *docker-compose*.yml *docker-compose*.yaml \
         *helm/* *k8s/*.yaml *k8s/*.yml *kubernetes/*.yaml *kubernetes/*.yml \
         *serverless.yaml *serverless.yml",
        "",
    ),
    (
        "deploys or publishes",
        ".github/workflows/* *.gitlab-ci.yml",
        r"(?i)deploy|publish|gh\s+release",
    ),
    (
        HIDES_ERROR,
        ".github/workflows/* *.gitlab-ci.yml",
        r"\b(continue-on-error|allow_failure):\s*true\b",
    ),
    // Only in Python (Django), because in JavaScript this also saves what a canvas looks like.
    (WRITES_DATA, "*.py", r"\.(save|delete)\(\)"),
];

/// What a line of a test can do.
pub enum TestLine {
    TurnsOff,
    Checks,
}

/// The patterns above, ready to use. Preparing them is the slowest part of the reminder.
pub struct Rules {
    high: Vec<Regex>,
    /// What the project ignores.
    ignored: Vec<Regex>,
    no_code: Vec<Regex>,
    tests: Vec<Regex>,
    comment: Regex,
    harmless: Regex,
    files: Vec<(&'static str, Vec<Regex>, Regex)>,
    lines: Vec<(&'static str, Regex)>,
    two_lines: Regex,
    turns_test_off: Regex,
    checks: Regex,
    custom: Vec<(String, Regex)>,
    /// Labels that the project does not want to hear about.
    off: HashSet<String>,
}

impl Rules {
    /// `project` is the content of .own-your-code.json.
    pub fn new(project: &Value) -> Rules {
        let paths =
            |text: &str| -> Vec<Regex> { text.split(' ').filter_map(path_pattern).collect() };
        let from_project = |key: &str| -> Vec<Regex> {
            let items = project[key].as_array().cloned().unwrap_or_default();
            items.iter().filter_map(|item| path_pattern(item.as_str()?)).collect()
        };
        let custom = project["patterns"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| {
                let label = item["label"].as_str()?.trim();
                let raw = item["match"].as_str()?;
                if label.is_empty() || raw.is_empty() {
                    return None;
                }
                Some((label.to_string(), Regex::new(raw).ok()?))
            })
            .collect();
        let off = project["off"].as_array().into_iter().flatten();
        let off: HashSet<String> =
            off.filter_map(|label| label.as_str().map(String::from)).collect();
        let mut tests = paths(TESTS);
        tests.push(pattern(TEST_CLASSES));
        Rules {
            high: from_project("high"),
            ignored: from_project("ignore"),
            no_code: paths(NO_CODE),
            tests,
            comment: pattern(COMMENT),
            harmless: pattern(HARMLESS),
            files: RISKY_FILES
                .into_iter()
                .filter(|(label, _, _)| !off.contains(*label))
                .map(|(label, files, line)| (label, paths(files), pattern(line)))
                .collect(),
            lines: RISKY_LINES
                .into_iter()
                .filter(|(label, _)| !off.contains(*label))
                .map(|(label, line)| (label, pattern(line)))
                .collect(),
            two_lines: pattern(TWO_LINES),
            turns_test_off: pattern(TURNS_TEST_OFF),
            checks: pattern(CHECKS),
            custom,
            off,
        }
    }

    /// The project wants to hear about every line of this file, even comments.
    pub fn is_high(&self, path: &str) -> bool {
        fits(&self.high, path)
    }

    /// The project itself looks for this line. That is stronger than what we think about it.
    pub fn is_wanted(&self, path: &str, text: &str) -> bool {
        self.is_high(path) || self.custom.iter().any(|(_, line)| line.is_match(text))
    }

    /// The project does not want to hear about this kind of risk.
    pub fn is_off(&self, label: &str) -> bool {
        self.off.contains(label)
    }

    /// The project does not want to hear about this file.
    pub fn ignores(&self, path: &str) -> bool {
        fits(&self.ignored, path)
    }

    /// Nothing in this file is risky. A project that ignores "*.json" still hears about its settings.
    fn is_ignored(&self, path: &str) -> bool {
        let lists = [&self.ignored, &self.no_code, &self.tests];
        path != SETTINGS && lists.iter().any(|patterns| fits(patterns, path))
    }

    /// Why this changed line is high risk. None if it is not.
    pub fn risk_of(&self, path: &str, text: &str) -> Option<Cow<'static, str>> {
        if text.trim().is_empty() {
            return None;
        }
        if self.is_high(path) {
            return Some(Cow::Borrowed("marked as high risk in this project"));
        }
        if self.is_ignored(path) || self.comment.is_match(text) {
            return None;
        }
        for (label, line) in &self.custom {
            if line.is_match(text) {
                return Some(Cow::Owned(label.clone()));
            }
        }
        for (label, paths, line) in &self.files {
            if fits(paths, path) && line.is_match(text) {
                return Some(Cow::Borrowed(label));
            }
        }
        let text = self.harmless.replace_all(text, " ");
        for (label, line) in &self.lines {
            if [HIDES_ERROR, TRUSTS_INPUT].contains(label) && text.len() > MAX_LINE {
                continue;
            }
            if line.is_match(&text) {
                return Some(Cow::Borrowed(label));
            }
        }
        None
    }

    /// A file with tests. No if the project ignores it.
    pub fn is_test(&self, path: &str) -> bool {
        fits(&self.tests, path) && !fits(&self.no_code, path) && !self.ignores(path)
    }

    /// What this line of a test does. None if it is something else, like a comment.
    pub fn test_line(&self, text: &str) -> Option<TestLine> {
        if self.comment.is_match(text) || text.trim_start().starts_with("import ") {
            None
        } else if self.turns_test_off.is_match(text) {
            Some(TestLine::TurnsOff)
        } else {
            self.checks.is_match(text).then_some(TestLine::Checks)
        }
    }

    /// Why a line is high risk together with the next one, if it is not high risk alone. Also returns
    /// both lines. `after` is everything that comes after it.
    pub fn risk_of_two<'a>(
        &self,
        path: &str,
        line: &str,
        mut after: impl Iterator<Item = &'a str>,
    ) -> Option<(Cow<'static, str>, String)> {
        // What is no code does not count, and neither does a line that has only a "{".
        let is_code =
            |line: &str| !["", "{"].contains(&line.trim()) && !self.comment.is_match(line);
        if !is_code(line) || self.is_ignored(path) {
            return None;
        }
        let both = format!("{}\n{}", line.trim_end(), after.find(|line| is_code(line))?);
        if self.two_lines.is_match(&both) && !self.is_off(WRITES_DATA) {
            return Some((Cow::Borrowed(WRITES_DATA), both));
        }
        let (_, hides_error) = self.lines.iter().find(|(label, _)| *label == HIDES_ERROR)?;
        // If the next line does it alone, it gets its own turn.
        let is_over_both = hides_error.find(&both)?.as_str().contains('\n');
        is_over_both.then_some((Cow::Borrowed(HIDES_ERROR), both))
    }
}

fn fits(patterns: &[Regex], path: &str) -> bool {
    patterns.iter().any(|pattern| pattern.is_match(path))
}

/// Checks `.own-your-code.json` for syntax errors, unknown keys, or invalid patterns.
/// Returns plain-English warnings; empty when everything is valid.
pub fn validate_settings(text: &str) -> Vec<String> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    let json: Value = match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
        Ok(value) => value,
        Err(error) => return vec![format!(".own-your-code.json is not valid JSON: {error}")],
    };
    let Some(object) = json.as_object() else {
        return vec![".own-your-code.json must be a JSON object.".to_string()];
    };

    let mut warnings = Vec::new();
    let known = ["mode", "high", "ignore", "off", "notes", "patterns"];
    for key in object.keys() {
        if !known.contains(&key.as_str()) {
            warnings.push(format!(".own-your-code.json: unknown key \"{key}\""));
        }
    }
    if let Some(mode) = object.get("mode") {
        let valid = mode.as_str().and_then(Mode::from_name).is_some();
        if !valid {
            warnings.push(
                ".own-your-code.json: \"mode\" must be \"remind\", \"strict\", or \"quiet\"."
                    .to_string(),
            );
        }
    }
    for key in ["high", "ignore"] {
        if let Some(value) = object.get(key) {
            match value.as_array() {
                None => warnings
                    .push(format!(".own-your-code.json: \"{key}\" must be a list of paths.")),
                Some(items) => {
                    for item in items {
                        match item.as_str() {
                            None => warnings.push(format!(
                                ".own-your-code.json: every entry in \"{key}\" must be a string."
                            )),
                            Some(glob) if path_pattern(glob).is_none() => warnings.push(format!(
                                ".own-your-code.json: invalid path pattern \"{glob}\" in \"{key}\"."
                            )),
                            _ => {}
                        }
                    }
                }
            }
        }
    }
    if let Some(off) = object.get("off") {
        let labels = QUESTIONS.map(|(label, _)| Value::from(label));
        match off.as_array() {
            None => {
                warnings.push(".own-your-code.json: \"off\" must be a list of labels.".to_string())
            }
            Some(items) => {
                let known = labels.each_ref().map(Value::to_string).join(", ");
                for item in items.iter().filter(|item| !labels.contains(item)) {
                    warnings.push(format!(
                        ".own-your-code.json: \"off\" has an unknown label {item}. Use one of these: {known}"
                    ));
                }
            }
        }
    }
    if let Some(notes) = object.get("notes")
        && !notes.is_string()
    {
        warnings.push(".own-your-code.json: \"notes\" must be a string.".to_string());
    }
    if let Some(patterns) = object.get("patterns") {
        match patterns.as_array() {
            None => warnings.push(
                ".own-your-code.json: \"patterns\" must be a list of {\"label\", \"match\"} objects."
                    .to_string(),
            ),
            Some(items) => {
                for (index, item) in items.iter().enumerate() {
                    let label = item["label"].as_str().unwrap_or_default().trim();
                    let raw = item["match"].as_str().unwrap_or_default();
                    if label.is_empty() || raw.is_empty() {
                        warnings.push(format!(
                            ".own-your-code.json: patterns[{index}] needs non-empty \"label\" and \"match\" strings."
                        ));
                    } else if let Err(error) = Regex::new(raw) {
                        warnings.push(format!(
                            ".own-your-code.json: patterns[{index}] has an invalid regex: {error}"
                        ));
                    }
                }
            }
        }
    }
    warnings
}

/// For the patterns that are written in this program. If one is broken, that is a bug.
pub fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("the pattern is valid")
}

/// Turns a path pattern into a regular expression, like fnmatch in Python: `*` is any text, also
/// with slashes, `?` is one character, `[ab]` is one of these and `[!ab]` is any other.
/// None if it makes no sense, for example "[z-a]".
fn path_pattern(text: &str) -> Option<Regex> {
    // Windows does not care about upper and lower case, or which slash it is.
    let (options, text) =
        if cfg!(windows) { ("(?si)", text.replace('\\', "/")) } else { ("(?s)", text.to_string()) };
    let mut regex = format!("{options}^");
    let mut rest = text.as_str();
    while let Some(letter) = rest.chars().next() {
        rest = &rest[letter.len_utf8()..];
        match letter {
            '*' => regex.push_str(".*"),
            '?' => regex.push('.'),
            '[' => {
                let (not, letters) = match rest.strip_prefix('!') {
                    Some(letters) => ("^", letters),
                    None => ("", rest),
                };
                // The "]" at the end, but in "[]a]" the first one is a letter like any other.
                match letters.char_indices().skip(1).find(|(_, letter)| *letter == ']') {
                    Some((end, _)) => {
                        // escape() also changes the "-" in "a-z".
                        let choice = regex::escape(&letters[..end]).replace(r"\-", "-");
                        regex.push_str(&format!("[{not}{choice}]"));
                        rest = &letters[end + 1..];
                    }
                    None => regex.push_str(r"\["),
                }
            }
            _ => regex.push_str(&regex::escape(&letter.to_string())),
        }
    }
    Regex::new(&format!("{regex}$")).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_a_question_for_every_label() {
        let lines = RISKY_LINES.iter().map(|(label, _)| *label);
        let files = RISKY_FILES.iter().map(|(label, _, _)| *label);
        let labels: HashSet<_> = lines.chain(files).chain([WEAKENS_TEST, ADDS_PACKAGE]).collect();
        let known: HashSet<_> = QUESTIONS.iter().map(|(label, _)| *label).collect();
        assert_eq!(labels, known);
        assert_eq!(question_about("touches our ledger"), OTHER_QUESTION);
    }

    #[test]
    fn knows_how_tests_are_turned_off() {
        let rules = Rules::new(&Value::Null);
        for line in [
            "@pytest.mark.skip",
            "@pytest.mark.xfail(reason=\"flaky\")",
            "pytestmark = pytest.mark.skipif(WINDOWS, reason=\"no\")",
            "    pytest.skip(\"later\")",
            "@unittest.skipIf(WINDOWS, \"no\")",
            "    @skipUnlessDBFeature(\"has_json\")",
            "    @unittest.expectedFailure",
            "        self.skipTest(\"later\")",
            "        raise SkipTest",
            "    assert True  # for now",
            "it.skip(\"adds\", () => {",
            "test.describe.only(\"cart\", () => {",
            "it.skip.each([1, 2])(\"adds %s\", (n) => {",
            "it.todo(\"adds\");",
            "xit('adds', () => {",
            "  fit(`adds ${n}`, () => {",
            "  expect(true).toBe(true);",
            "    @Disabled(\"flaky\")",
            "    @Ignore",
            "    [Ignore(\"flaky\")]",
            "    [Fact(Skip = \"flaky\")]",
            "        $this->markTestSkipped('flaky');",
            "    skip \"flaky\"",
            "  it \"adds\", skip: true do",
            "  xit \"adds\" do",
            "\tt.Skip(\"flaky\")",
            "\ts.T().Skipf(\"flaky: %v\", err)",
            "    #[ignore = \"flaky\"]",
            "        assertTrue(true);",
            "        Assert.IsTrue(true);",
            "\tassert.True(t, true)",
            "    assert!(true);",
        ] {
            assert!(matches!(rules.test_line(line), Some(TestLine::TurnsOff)), "{line}");
        }
    }

    #[test]
    fn knows_what_checks_something() {
        let rules = Rules::new(&Value::Null);
        for line in [
            "    assert total == 3",
            "    assert not errors",
            "        self.assertEqual(total, 3)",
            "    save.assert_called_once()",
            "    with pytest.raises(ValueError):",
            "  expect(total).toBe(3);",
            "  expect { total }.to raise_error",
            "  assert.equal(total, 3);",
            "        assertEquals(true, isPaid);",
            "        verify(orders).save(order);",
            "        Assert.Equal(3, total);",
            "        total.Should().Be(3);",
            "        $this->assertSame(3, $total);",
            "    assert_equal 3, total",
            "    refute_nil total",
            "\trequire.NoError(t, err)",
            "\t\tt.Errorf(\"got %d\", total)",
            "    assert_eq!(total, 3);",
            "    ASSERT_EQ(total, 3);",
        ] {
            assert!(matches!(rules.test_line(line), Some(TestLine::Checks)), "{line}");
        }
    }

    #[test]
    fn knows_what_is_neither() {
        let rules = Rules::new(&Value::Null);
        for line in [
            "    # assert total == 3",
            "  // it.skip(\"adds\")",
            "import static org.junit.Assert.assertEquals;",
            "import assert from \"node:assert\";",
            "const assert = require(\"assert\");",
            "import { assert } from \"chai\";",
            "  assertEquals,",
            "    model.fit(x, y)",
            "    result = fit(x, y)",
            "        var rest = items.Skip(3);",
            "    expected = 3",
            "def test_skips_empty_lines():",
        ] {
            assert!(rules.test_line(line).is_none(), "{line}");
        }
    }

    #[test]
    fn path_patterns_work_like_fnmatch() {
        let matches = |text: &str, path: &str| path_pattern(text).is_some_and(|p| p.is_match(path));
        assert!(matches("src/*.py", "src/jobs/load.py"));
        assert!(!matches("src/*.py", "app/src/load.py"));
        assert!(matches("v?.sql", "v1.sql") && !matches("v?.sql", "v10.sql"));
        assert!(matches("[ab-d].py", "c.py") && !matches("[!ab-d].py", "c.py"));
        assert!(matches("[]].py", "].py") && matches("[x.py", "[x.py"));
        assert_eq!(matches("*.PY", "load.py"), cfg!(windows));
    }

    #[test]
    fn money_matches_camelcase_without_false_positives() {
        let rules = Rules::new(&Value::Null);
        for risky in [
            "const totalPrice = qty * unitPrice;",
            "const paymentIntent = await stripe.create();",
            "let refundAmount = getInvoiceTotal(billingCycle);",
            "MAX_AMOUNT = 100",
            "total_cost = 0",
        ] {
            assert_eq!(
                rules.risk_of("app.ts", risky).as_deref(),
                Some("calculates money"),
                "{risky}"
            );
        }
        for safe in ["accost()", "const costume = 'owl';", "const COSTLY = false;"] {
            assert_eq!(rules.risk_of("app.ts", safe), None, "{safe}");
        }
    }

    #[test]
    fn orm_fs_and_rust_attributes_are_detected() {
        let rules = Rules::new(&Value::Null);
        assert_eq!(
            rules
                .risk_of("routes/tickets.js", "await db.ticket.create({ data: { eventId } });")
                .as_deref(),
            Some("writes or deletes data")
        );
        assert_eq!(
            rules
                .risk_of("routes/tickets.js", "app.post('/buy', requireLogin, handler)")
                .as_deref(),
            Some("handles access or secrets")
        );
        assert_eq!(
            rules.risk_of("src/files.rs", "fs::remove_file(&path)?;").as_deref(),
            Some("writes or deletes data")
        );
        assert_eq!(
            rules.risk_of("src/mcp.rs", "#[rmcp::tool(description = \"run\")]").as_deref(),
            Some("gives an agent a tool")
        );
        assert_eq!(rules.risk_of("job.py", "# DELETE FROM users"), None);
    }

    #[test]
    fn custom_patterns_and_validation() {
        let text = r#"{"mode": "strict", "patterns": [{"label": "touches ledger", "match": "LedgerEntry\\."}]}"#;
        let json: Value = serde_json::from_str(text).unwrap();
        let rules = Rules::new(&json);
        assert_eq!(
            rules.risk_of("app.py", "LedgerEntry.post(x)").as_deref(),
            Some("touches ledger")
        );
        assert!(validate_settings(text).is_empty());
        assert!(!validate_settings("{broken").is_empty());
        assert!(!validate_settings(r#"{"mode": "loud", "ignored": ["a"]}"#).is_empty());
        assert!(!validate_settings(r#"{"patterns": [{"label": "x", "match": "["}]}"#).is_empty());
    }
}
