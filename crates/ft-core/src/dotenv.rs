//! Reading a pasted `.env`, and writing one back out.
//!
//! Nobody types sixteen variables into a form. They paste the file they already
//! have — with `export ` in front of some lines, quotes around some values,
//! comments, and a blank line at the end — and it has to come out the way they
//! meant it.

/// A variable and what it is set to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub value: String,
}

/// Why a line couldn't be used, in words that name the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejected {
    pub line: usize,
    pub reason: String,
}

/// What a paste turned into: what will be stored, and what was skipped.
#[derive(Debug, Default)]
pub struct Parsed {
    pub variables: Vec<Variable>,
    pub rejected: Vec<Rejected>,
}

/// Read a `.env`.
///
/// Later definitions win, the way the shell and every dotenv library treat a
/// repeated name.
pub fn parse(text: &str) -> Parsed {
    let mut out = Parsed::default();

    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        // `export FOO=bar` is what a file meant to be sourced looks like.
        let line = line.strip_prefix("export ").unwrap_or(line).trim_start();

        let Some((name, value)) = line.split_once('=') else {
            out.rejected.push(Rejected {
                line: n + 1,
                reason: format!("no `=` in `{}`", clipped(line)),
            });
            continue;
        };

        let name = name.trim();
        if let Err(reason) = check(name) {
            out.rejected.push(Rejected {
                line: n + 1,
                reason,
            });
            continue;
        }

        let value = unquote(value.trim());

        // Later wins, so a file that sets something twice behaves the way it
        // does everywhere else.
        if let Some(existing) = out.variables.iter_mut().find(|v| v.name == name) {
            existing.value = value;
        } else {
            out.variables.push(Variable {
                name: name.to_string(),
                value,
            });
        }
    }

    out
}

/// Names a session may not be given, and what each of them does.
///
/// **A variable name is the same kind of thing as a grant.** The worker runs a
/// setup script with `sh -lc` — a login shell — and hands the agent the same
/// environment, so a name on this list turns "store a variable" into "run my
/// code in somebody else's session" with no script involved at all. That was
/// survivable while a repository's variables were one person's own; an
/// environment is shared, so the author and the person whose machine runs it
/// are no longer the same person.
///
/// Grouped by what reading the value makes something do, because that sentence
/// is what the refusal says. Exact names, case sensitively: a shell reads
/// `BASH_ENV` and nothing else, so folding would refuse `Bash_Env`, which does
/// nothing, and teach somebody the rule is about spelling.
///
/// **What is deliberately not here.** Anything whose value merely *names a
/// place* a program already looks — `PATH`, `PYTHONPATH`, `GEM_PATH`,
/// `NODE_PATH`. Each is ordinary configuration, each is set in real `.env`
/// files every day, and a list long enough to hold them is a list somebody
/// deletes. What is here either *is* code, or decides which code is loaded in
/// place of the code that was meant to run.
const REFUSED: &[(&str, &[&str])] = &[
    (
        // `BASH_ENV` is sourced by a non-interactive bash, which is exactly
        // `sh -c`. `ENV` is the POSIX spelling that `dash` and `ksh` read.
        // `SHELLOPTS` and `BASHOPTS` arrive as already-set shell options, and
        // `xtrace` among them makes `PS4` an expanded string — command
        // substitution and all — in front of every line the script runs.
        "changes what a shell runs at startup",
        &[
            "BASH_ENV",
            "ENV",
            "SHELLOPTS",
            "BASHOPTS",
            "PS4",
            "PROMPT_COMMAND",
            "ZDOTDIR",
        ],
    ),
    (
        // The dynamic linker loads these before the program's own `main`.
        // `LD_LIBRARY_PATH` and the `DYLD_` search paths are on this list and
        // `PATH` is not, because shadowing one symbol of libc is not the same
        // kind of act as adding a directory of executables: a program told to
        // load a different `libc` is a program whose own code never decided
        // anything.
        "changes what code a program loads",
        &[
            "LD_PRELOAD",
            "LD_AUDIT",
            "LD_LIBRARY_PATH",
            "DYLD_INSERT_LIBRARIES",
            "DYLD_LIBRARY_PATH",
            "DYLD_FRAMEWORK_PATH",
            "DYLD_FALLBACK_LIBRARY_PATH",
            "DYLD_FALLBACK_FRAMEWORK_PATH",
        ],
    ),
    (
        // Each of these is read before the first line of the program somebody
        // asked for. `NODE_OPTIONS` is the one with ordinary uses —
        // `--max-old-space-size` is in half the Node repositories there are —
        // and it is still here, because `--require` is in the same field.
        "can tell an interpreter to run code at startup",
        &["PYTHONSTARTUP", "NODE_OPTIONS", "PERL5OPT", "RUBYOPT"],
    ),
    (
        // A value git hands to a shell. No fetch, no push and no agent is
        // needed to reach them: `git status` runs the first.
        "names a command another tool runs",
        &["GIT_SSH_COMMAND", "GIT_EXTERNAL_DIFF", "GIT_PROXY_COMMAND"],
    ),
];

/// The same, for families whose members cannot be listed.
///
/// A prefix rather than the names under it, because each of these is open:
/// bash will import any `BASH_FUNC_*`, git numbers `GIT_CONFIG_KEY_n` as high
/// as it is told to, and Firetower's own set grows every time a session is
/// given something new to know. A guard written as the names that exist today
/// is a guard that stops guarding the moment one is added — see the second
/// section of `AGENTS.md`.
const REFUSED_PREFIXES: &[(&str, &str)] = &[
    // Shellshock's shape: bash reads an exported function out of the
    // environment. The suffix modern bash uses (`BASH_FUNC_x%%`) cannot pass
    // the character rule below, and the prefix is what covers the spellings
    // that can.
    ("BASH_FUNC_", "is read by a shell as a function to define"),
    // `GIT_CONFIG_COUNT` with `GIT_CONFIG_KEY_0=core.pager` is a git
    // configuration written entirely in variables, and `GIT_CONFIG_GLOBAL`
    // points at a file of one.
    (
        "GIT_CONFIG_",
        "sets git configuration, which can name a command to run",
    ),
    // `FIRETOWER_AGENT_SETTINGS` carries the sandbox a session runs under.
    // These are how the control plane tells a worker what a session may do,
    // and they travel in the environment because the worker already inherits
    // one — so a configured variable of the same name is somebody answering a
    // question that was asked of Firetower.
    (
        "FIRETOWER_",
        "is how Firetower tells a session what it may do",
    ),
];

/// Whether this is a name a shell would accept, and one it may be given.
///
/// Two questions with one answer, because they are asked at the same moment
/// and the caller does the same thing with either refusal. The first is
/// syntax: the alternative is a variable that is stored, listed, and silently
/// absent from every session — `tmux -e` will not take `my-var`. The second is
/// [`REFUSED`], and it is the one that matters when the variable is shared.
pub fn check(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("a variable needs a name".into());
    }

    let mut chars = name.chars();
    let first = chars.next().unwrap_or_default();
    if !(first.is_ascii_alphabetic() || first == '_') {
        return Err(format!(
            "`{}` can't start with `{first}` — a name starts with a letter or `_`",
            clipped(name)
        ));
    }

    if let Some(bad) = chars.find(|c| !(c.is_ascii_alphanumeric() || *c == '_')) {
        return Err(format!(
            "`{}` can't contain `{bad}` — names are letters, digits and `_`",
            clipped(name)
        ));
    }

    if let Some(why) = refused(name) {
        return Err(format!("`{name}` {why}, so it isn't stored"));
    }

    Ok(())
}

/// What this name makes something do, if it is one of the ones that do.
///
/// Public because refusing on write is not the whole of it: the
/// `environment:<id>` vault scope is reachable by a route that never passes
/// through here, so the resolver that reads it back asks this again before
/// putting a name into a shell. One list, asked at both ends.
pub fn refused(name: &str) -> Option<&'static str> {
    for (why, names) in REFUSED {
        if names.contains(&name) {
            return Some(why);
        }
    }
    REFUSED_PREFIXES
        .iter()
        .find(|(prefix, _)| name.starts_with(prefix))
        .map(|(_, why)| *why)
}

/// Write the file back out, quoted so that reading it returns what went in.
pub fn render(variables: &[Variable]) -> String {
    let mut out = String::from(
        "# Written by Firetower when this session started.\n\
         # Edits are lost the next time a session on this repository starts.\n",
    );

    for v in variables {
        out.push_str(&v.name);
        out.push('=');
        out.push_str(&quoted(&v.value));
        out.push('\n');
    }

    out
}

/// Single quotes where they work, double quotes where they must.
///
/// Inside single quotes a value is literal to every reader: `$HOME` stays
/// `$HOME`, a `#` is not a comment. That covers almost everything. It cannot
/// cover a value that itself contains a single quote or a newline — the shell
/// trick for that (`'\''`) is a shell trick, and a dotenv library reading this
/// file would hand back the escaping along with the value. Those get double
/// quotes and the escapes `unquote` below understands.
fn quoted(value: &str) -> String {
    if !value.contains('\'') && !value.contains('\n') {
        return format!("'{value}'");
    }

    format!(
        "\"{}\"",
        value
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
    )
}

/// Strip the quotes a file was written with, if it was written with any.
///
/// Inside double quotes `\n` means a newline, because that is the only way a
/// multi-line value survives a file whose format is one line each. Inside
/// single quotes nothing does.
fn unquote(value: &str) -> String {
    let mut chars = value.chars();
    match (chars.next(), value.chars().last()) {
        (Some('\''), Some('\'')) if value.len() >= 2 => value[1..value.len() - 1].to_string(),
        (Some('"'), Some('"')) if value.len() >= 2 => value[1..value.len() - 1]
            .replace("\\n", "\n")
            .replace("\\\"", "\"")
            .replace("\\\\", "\\"),
        // Unquoted: a trailing comment is a comment, the way dotenv readers
        // treat one. `KEY=value # why` is not a value ending in "# why".
        _ => match value.split_once(" #") {
            Some((before, _)) => before.trim_end().to_string(),
            None => value.to_string(),
        },
    }
}

/// Enough of it to recognise, in a message that has to fit on a line.
fn clipped(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(40) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(parsed: &Parsed) -> Vec<&str> {
        parsed.variables.iter().map(|v| v.name.as_str()).collect()
    }

    #[test]
    fn a_real_file_survives_being_pasted() {
        let parsed = parse(
            r#"
# database
DATABASE_URL=postgres://user:pass@localhost:5432/app

export STRIPE_KEY="sk_test_abc123"
QUOTED='single quoted # not a comment'
NODE_ENV=test # the comment goes
EMPTY=
"#,
        );

        assert_eq!(
            names(&parsed),
            ["DATABASE_URL", "STRIPE_KEY", "QUOTED", "NODE_ENV", "EMPTY"]
        );
        assert_eq!(
            parsed.variables[0].value,
            "postgres://user:pass@localhost:5432/app"
        );
        assert_eq!(parsed.variables[1].value, "sk_test_abc123");
        assert_eq!(parsed.variables[2].value, "single quoted # not a comment");
        assert_eq!(parsed.variables[3].value, "test");
        assert_eq!(parsed.variables[4].value, "");
        assert!(parsed.rejected.is_empty());
    }

    /// A value with an `=` in it is the common case for a URL or a base64 key.
    #[test]
    fn only_the_first_equals_separates() {
        let parsed = parse("TOKEN=abc=def==");
        assert_eq!(parsed.variables[0].value, "abc=def==");
    }

    #[test]
    fn a_name_a_shell_would_refuse_is_said_rather_than_stored() {
        let parsed = parse("my-var=1\n2FA=x\njust a sentence\nGOOD=1");

        assert_eq!(names(&parsed), ["GOOD"]);
        assert_eq!(parsed.rejected.len(), 3);
        assert_eq!(parsed.rejected[0].line, 1);
        assert!(
            parsed.rejected[0].reason.contains('-'),
            "the message says what is wrong with it: {}",
            parsed.rejected[0].reason
        );
        assert_eq!(parsed.rejected[2].reason, "no `=` in `just a sentence`");
    }

    /// **The standing known-positive for the denylist.** Every name on it,
    /// individually, because a list is only as good as its entries and the one
    /// that silently fell out is the one somebody sets.
    ///
    /// Through `parse` rather than `check`, so the paste route is covered too:
    /// the two are a `check` apart today and a refusal that only the typed form
    /// enforced would be a refusal with a file-shaped way around it.
    #[test]
    fn a_name_that_makes_something_run_code_is_refused() {
        let every: Vec<&str> = REFUSED
            .iter()
            .flat_map(|(_, names)| names.iter().copied())
            .chain(["BASH_FUNC_x", "GIT_CONFIG_COUNT", "FIRETOWER_SESSION"])
            .collect();
        assert!(
            every.len() >= 25,
            "the list emptied out: {} entries",
            every.len()
        );

        for name in every {
            let parsed = parse(&format!("KEPT=1\n{name}=anything\nALSO=2"));

            assert_eq!(
                names(&parsed),
                ["KEPT", "ALSO"],
                "{name} was stored and would reach a shell"
            );
            let reason = &parsed.rejected[0].reason;
            assert!(
                reason.contains(name),
                "the refusal has to say which name: {reason}"
            );
            assert!(
                reason.ends_with("so it isn't stored"),
                "and what happened to it: {reason}"
            );
        }
    }

    /// **The bait**, for the negative half of the rule above. A denylist that
    /// grew until it caught ordinary configuration would be deleted by the
    /// first person it cost an afternoon, so what it does *not* refuse is as
    /// much a part of it as what it does.
    ///
    /// `ENV` is refused and `APP_ENV` is not, which is the pair that says the
    /// rule is about the exact name a shell reads.
    #[test]
    fn ordinary_configuration_is_still_stored() {
        let parsed = parse(
            "DATABASE_URL=postgres://localhost/app\n\
             NODE_ENV=production\n\
             APP_ENV=staging\n\
             PATH_TO_FIXTURES=./fixtures\n\
             PYTHONPATH=./src\n\
             NODE_PATH=./node_modules\n\
             PSQL=psql\n\
             GIT_AUTHOR_NAME=Ana\n\
             ENVIRONMENT=ci\n\
             LD_FLAGS=-lm\n\
             SHELL=/bin/zsh\n\
             FIRE_TOWER=no",
        );

        assert!(
            parsed.rejected.is_empty(),
            "none of this is a way to run code: {:?}",
            parsed.rejected
        );
        assert_eq!(parsed.variables.len(), 12);
    }

    /// A shell reads `BASH_ENV`, not `bash_env`, so the refusal is about the
    /// name a shell would act on rather than about how somebody spelled it.
    /// Folding would refuse a variable that does nothing and say it was
    /// dangerous.
    #[test]
    fn the_rule_is_the_exact_name_a_shell_reads() {
        assert!(check("BASH_ENV").is_err());
        assert!(check("bash_env").is_ok());
        assert!(check("BASH_ENV_FILE").is_ok());
    }

    /// The same list, asked for by a reader rather than a writer.
    ///
    /// `check` runs where a name is accepted, and the `environment:<id>` vault
    /// scope has a route into it that never passes through one — so the
    /// resolver asks again. Both ends have to be the same list, which is what
    /// this pins.
    #[test]
    fn a_reader_can_ask_the_same_question() {
        assert_eq!(
            refused("LD_PRELOAD"),
            Some("changes what code a program loads")
        );
        assert_eq!(refused("DATABASE_URL"), None);
    }

    #[test]
    fn the_last_definition_wins() {
        let parsed = parse("A=1\nA=2");
        assert_eq!(parsed.variables.len(), 1);
        assert_eq!(parsed.variables[0].value, "2");
    }

    /// What is written has to read back identically, or a password with a
    /// quote in it quietly becomes a different password.
    #[test]
    fn writing_and_reading_are_the_same_round_trip() {
        let awkward = vec![
            Variable {
                name: "PLAIN".into(),
                value: "simple".into(),
            },
            Variable {
                name: "SPACES".into(),
                value: "two words".into(),
            },
            Variable {
                name: "QUOTE".into(),
                value: "it's mine".into(),
            },
            Variable {
                name: "HASH".into(),
                value: "a#b".into(),
            },
            Variable {
                name: "DOLLAR".into(),
                value: "$HOME and `date`".into(),
            },
            Variable {
                name: "EMPTY".into(),
                value: String::new(),
            },
            Variable {
                name: "KEY".into(),
                value: "-----BEGIN-----\nline two\n-----END-----".into(),
            },
            Variable {
                name: "BACKSLASH".into(),
                value: "C:\\path\\to".into(),
            },
        ];

        let back = parse(&render(&awkward));
        assert_eq!(back.variables, awkward);
        assert!(back.rejected.is_empty());
    }
}
