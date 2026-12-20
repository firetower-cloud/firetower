//! Keeping a session's own secrets out of what the worker writes down.
//!
//! The worker is handed the environment a session carries, so it is the one
//! place that can recognise one of its values in text it is about to persist.
//! Nothing else can: the control plane sees the text after the fact, and
//! `worker.db` is append-only and never pruned, so a secret that reaches it is
//! there for the life of the machine.
//!
//! **The environment is not all of it, so it is not all this is built from.**
//! A session's variables also go into `.env` files inside its checkouts, and
//! three configurations put a value in one of those that never reaches the
//! environment. All three are in `ft_server::api::sessions`, where the launch
//! environment is assembled: two repositories setting the same variable keep
//! one value between them and the loser is still written to its own file; a
//! repository that sets the agent's own key variable has it taken out of the
//! environment entirely and written to its file all the same; and a project's
//! environment sets a variable that a repository then overrides, which leaves
//! the environment's value in every *other* checkout's file and in no process
//! at all. A setup script whose tooling reads that file — which is what the
//! file is for — can print any of them into a failure, and a failure is a
//! stored event.
//!
//! So [`Secrets::carried_by`] is given the files as well as the environment.
//! The first two were measured and recorded here while they were open; the
//! third would have joined them, and
//! `a_value_written_into_a_file_is_hidden_too` is what holds all three shut.
//!
//! **This replaces whole values and nothing else.** Not a prefix, not a
//! substring, not a pattern that looks like a key. That is a deliberate
//! limit rather than an unfinished one, and it is what keeps the replacement
//! from being useful to somebody probing it: a redactor that answered "yes,
//! that fragment was a secret" is an equality oracle, and one that answers
//! only for the complete value makes a guess exactly as expensive as guessing
//! the secret outright. The floor below exists for the same reason from the
//! other direction — a variable whose value is `true` or `8080` would
//! otherwise turn every line of ordinary output into confetti and teach
//! nobody anything.
//!
//! It follows that this is a guard against *accidental* disclosure — a tool
//! echoing its configuration, a connection string inside a database error,
//! `set -x`. A script written to extract a secret can print half of it, or
//! its base64, and this will not see it. That is the authorisation problem,
//! and it is not solved here.

use std::borrow::Cow;

/// The shortest value worth replacing.
///
/// Under this a value is far more likely to be `true`, `8080`, `main` or
/// `dev` than a credential, and replacing those costs the reader every line
/// they appear in. A secret shorter than this is not protected — which is a
/// real gap, and the right fix for it is a longer secret.
const SHORTEST: usize = 12;

/// Shannon entropy, in bits per character, under which a value is ordinary.
///
/// The length floor is the one that matters; this is the cheap second
/// opinion that catches what length alone lets through — `0.0.0.0:8080` is
/// twelve characters drawn from four, and a token of the same length is not.
///
/// **Deliberately low, and it does not separate a long ordinary word from a
/// token.** Measured on this repository: tokens land at 4.3–4.6 bits,
/// `xterm-256color` at 3.5 and `Europe/Paris` at 3.4, so a threshold tight
/// enough to spare those would sit near 4.0 — and `7hQ2vLp9XeRt`, a
/// perfectly good twelve-character password, is 3.6. Raising it buys
/// tidier output and pays for it in secrets that stay in the database. The
/// trade only runs one way: see `a_long_ordinary_value_is_replaced_too`.
const LEAST_ENTROPY: f64 = 2.5;

/// How much of a failing script's output is kept.
///
/// The end, because that is where the error is. Unbounded, this lands in an
/// append-only database and in the control plane's cache, and a script that
/// loops printing is a session that fills a disk somebody else is using.
pub const KEEP: usize = 4 * 1024;

/// The values a session carries that are worth hiding.
///
/// Built once per use and reused, because the scan is per-value: handing this
/// an environment on every line of output would be the expensive way round.
pub struct Secrets {
    /// Longest value first.
    ///
    /// Two variables can hold values where one contains the other — a
    /// password and the connection string built from it is the ordinary case
    /// — and replacing the short one first leaves the long one shredded into
    /// a placeholder and the remains of a URL. Longest first replaces the
    /// whole thing while it is still whole.
    values: Vec<(String, String)>,
}

impl Secrets {
    /// Everything in this environment whose value clears the floor.
    ///
    /// By value, never by name: a worker has no list of which variables are
    /// credentials, every such list is one somebody forgets to add to, and
    /// the repository that names a key `TOKEN` is not the one that leaks.
    ///
    /// `paths` is the one exception, and it runs the other way round — the
    /// names the caller has *just pushed itself*, whose values are therefore
    /// known to be filesystem paths. A worker pushes `PATH`, the worker root,
    /// the agent's home and the cgroup parent into every session's
    /// environment, and the worker root is a *prefix* of every path a setup
    /// script will ever print, so without the exemption one failing build
    /// renders as `[redacted: FIRETOWER_WORKER_ROOT]/worktrees/...` on every
    /// line.
    ///
    /// **Exempt by provenance, not by shape.** What this replaced asked
    /// whether the value *looked* like a path — every `:`-separated part
    /// empty or starting with `/` or `~/` — which decided on the first
    /// character and tested nothing else, so any secret beginning with one
    /// was stored whole. The base64 alphabet contains `/`, so roughly one
    /// base64 secret in sixty-four opens with it while the same value
    /// redacted correctly the other sixty-three times: a leak that could not
    /// be observed from its output. See
    /// `a_secret_that_opens_like_a_path_is_still_a_secret`.
    ///
    /// Two things are given up for it, and both are deliberate. A path
    /// variable pushed later is covered only if it is named here too, which
    /// is why the list is declared beside the pushes rather than in this
    /// module. And a session variable that happens to carry one of these
    /// names is exempt alongside the worker's own — the worker pushes last
    /// and a process environment takes the last, so what a script can print
    /// is the worker's value, not the session's.
    ///
    /// `written` is everything this session was handed in a **file** rather
    /// than in its environment, which the module header explains is not the
    /// same set. **The `paths` exemption does not reach it**, and that is the
    /// point of it being a second argument rather than more of the first: the
    /// exemption is by provenance — the names this worker pushed itself — and
    /// nothing in a `.env` was pushed by this worker. A repository whose file
    /// sets `PATH` has that value replaced in its build output, which is
    /// noise rather than a leak, and is the right way round.
    pub fn carried_by(
        env: &[(String, String)],
        paths: &[&str],
        written: &[(String, String)],
    ) -> Self {
        let mut values: Vec<(String, String)> = env
            .iter()
            .filter(|(name, value)| !paths.contains(&name.as_str()) && worth_hiding(value))
            .chain(written.iter().filter(|(_, value)| worth_hiding(value)))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();

        values.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
        // Two variables holding the same value are one replacement. Which
        // name it is announced under is then alphabetical rather than
        // whichever order the environment happened to arrive in, so the same
        // session says the same thing twice.
        values.dedup_by(|a, b| a.1 == b.1);

        Self { values }
    }

    /// The same text with every one of those values replaced by its name.
    ///
    /// Named rather than starred out, which is the house answer elsewhere —
    /// `tmux::too_long` names the variable and its size and never its value.
    /// A reader who can see *which* variable their script printed can go and
    /// fix the script; one who sees `***` can only guess. The name is not the
    /// secret, and a reader of this event could already list the variables
    /// the session was given.
    pub fn scrub<'t>(&self, text: &'t str) -> Cow<'t, str> {
        let mut out = Cow::Borrowed(text);
        for (name, value) in &self.values {
            if out.contains(value.as_str()) {
                out = Cow::Owned(out.replace(value.as_str(), &format!("[redacted: {name}]")));
            }
        }
        out
    }

    /// Whether anything here would ever be replaced.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

/// The last `limit` bytes, saying how much came before.
///
/// Says *earlier*, because which end was kept is the first thing somebody
/// reading a truncated log needs and the one thing they cannot work out for
/// themselves. The amount is named and the content is not, which is the same
/// rule the rest of this module follows.
pub fn tail(text: &str, limit: usize) -> Cow<'_, str> {
    if text.len() <= limit {
        return Cow::Borrowed(text);
    }

    let mut from = text.len() - limit;
    while !text.is_char_boundary(from) {
        from += 1;
    }

    Cow::Owned(format!(
        "… {} of earlier output not kept\n{}",
        crate::tmux::size(from),
        &text[from..]
    ))
}

/// Whether replacing this value would protect more than it destroys.
///
/// Nothing here asks what the value looks like beyond how long and how varied
/// it is. Which variables are exempt is [`Secrets::carried_by`]'s question,
/// and it answers it from where they came from.
fn worth_hiding(value: &str) -> bool {
    value.len() >= SHORTEST && entropy(value) >= LEAST_ENTROPY
}

/// Shannon entropy of the value's own characters, in bits per character.
///
/// Over the value rather than over an alphabet, so it measures how much
/// variety is actually there: `0.0.0.0:8080` is twelve characters drawn from
/// four, and a token of the same length is not.
fn entropy(value: &str) -> f64 {
    let mut counts = std::collections::HashMap::new();
    let mut total = 0f64;
    for ch in value.chars() {
        *counts.entry(ch).or_insert(0usize) += 1;
        total += 1.0;
    }
    if total == 0.0 {
        return 0.0;
    }

    -counts
        .values()
        .map(|&n| {
            let p = n as f64 / total;
            p * p.log2()
        })
        .sum::<f64>()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    /// The standing known-positive. If this ever stops replacing, nothing
    /// else in this module is worth anything.
    #[test]
    fn a_token_is_replaced_by_the_name_of_the_variable_holding_it() {
        let secrets = Secrets::carried_by(
            &env(&[("STRIPE_KEY", "sk_live_51QxR7mKv9ZtB3nWfA8")]),
            &[],
            &[],
        );
        let said = secrets.scrub("Error: no such key sk_live_51QxR7mKv9ZtB3nWfA8 on this account");

        assert_eq!(
            said, "Error: no such key [redacted: STRIPE_KEY] on this account",
            "the value goes, the sentence around it stays"
        );
    }

    /// The failure mode this floor exists for: a session carrying ordinary
    /// configuration must not have its build output turned into confetti.
    #[test]
    fn ordinary_configuration_is_not_a_secret() {
        let ordinary = env(&[
            ("NODE_ENV", "production"),
            ("RAILS_ENV", "development"),
            ("PORT", "8080"),
            ("DEBUG", "true"),
            ("BIND", "0.0.0.0:8080"),
            ("LANG", "en_US.UTF-8"),
            ("DB_HOST", "postgres"),
        ]);

        assert!(
            Secrets::carried_by(&ordinary, &[], &[]).is_empty(),
            "nothing here is worth hiding"
        );
    }

    /// **The floor is not a classifier, and this is the direction it errs
    /// in.** A long value drawn from a wide alphabet is replaced whether or
    /// not it is a credential, because the alternative is tuning the
    /// threshold up until real passwords fall through it.
    ///
    /// Written down as a test rather than a caveat in a comment, because it
    /// is the thing somebody will meet in a build log and think is a bug.
    /// What makes it survivable is that the replacement names itself: the
    /// line is still read, and the reader can see exactly which variable
    /// stood there.
    #[test]
    fn a_long_ordinary_value_is_replaced_too() {
        let secrets = Secrets::carried_by(
            &env(&[("COMPOSE_PROJECT_NAME", "ft-s_01ma7gbs6w227s0efv3zv43btp")]),
            &[],
            &[],
        );

        assert_eq!(
            secrets.scrub("network ft-s_01ma7gbs6w227s0efv3zv43btp_default not found"),
            "network [redacted: COMPOSE_PROJECT_NAME]_default not found",
            "over-redaction has to stay legible, since it is the safe direction"
        );
    }

    /// A worker puts its own root into every session's environment, and it is
    /// the prefix of every path a setup script will print. Replacing it
    /// rewrites every line of a build log for no gain at all.
    ///
    /// All four of the names the worker declares, because each is a separate
    /// push at the injection site and a list is only as good as its entries.
    /// What exempts them is the declaration and not the shape of their values:
    /// the test below carries values of exactly this shape that nothing
    /// declared, and every one of those is replaced.
    #[test]
    fn a_path_the_worker_injected_does_not_rewrite_the_whole_log() {
        let secrets = Secrets::carried_by(
            &env(&[
                ("PATH", "/usr/local/bin:/usr/bin:/bin"),
                ("FIRETOWER_WORKER_ROOT", "/Users/t/.firetower/worker"),
                ("FIRETOWER_CGROUP_PARENT", "/firetower-9f3c2a1b8d4e5f60"),
                (
                    "CODEX_HOME",
                    "/Users/t/.firetower/worker/worktrees/s_01/.agentd/agent-home-s_01",
                ),
            ]),
            &[
                "PATH",
                "FIRETOWER_WORKER_ROOT",
                "FIRETOWER_CGROUP_PARENT",
                "CODEX_HOME",
            ],
            &[],
        );

        let line = "/Users/t/.firetower/worker/worktrees/s_01/acme/package.json: not found";
        assert_eq!(secrets.scrub(line), line);
        assert!(
            secrets.is_empty(),
            "a declared path is not in the secret set at all"
        );
    }

    /// **The leak this exemption used to be.** The shape it tested — every
    /// `:`-separated part empty or starting with `/` or `~/` — decided on the
    /// first character and tested nothing else, so a credential that merely
    /// began with one was stored in `worker.db` verbatim.
    ///
    /// The base64 alphabet contains `/`, so roughly one base64 secret in
    /// sixty-four opens with it: AWS secret access keys, `openssl rand -base64
    /// 32`, Rails `secret_key_base`, many JWT signing keys. The second row is
    /// what made it unobservable — the same key without the slash was replaced
    /// — so one generator's output redacted correctly sixty-three times in
    /// sixty-four and nobody ever met the run that did not.
    ///
    /// The Slack webhook is not a near miss at all: there the path *is* the
    /// credential, which "a key's location is not the key" never covered.
    #[test]
    fn a_secret_that_opens_like_a_path_is_still_a_secret() {
        for (name, value) in [
            // An AWS secret access key whose first character is a slash.
            (
                "AWS_SECRET_ACCESS_KEY",
                "/JalrXUtnFEMI7K8MDENGbPxRfiCYEXAMPLEKEY",
            ),
            // The same key without it, which was replaced all along. The pair
            // is the point: one character decided the whole question.
            (
                "AWS_SECRET_ACCESS_KEY",
                "JalrXUtnFEMI7K8MDENGbPxRfiCYEXAMPLEKEY",
            ),
            // `openssl rand -base64 32`, on the one run in sixty-four.
            (
                "SECRET_KEY_BASE",
                "/8kQnT2pVx9LmZaWd3Ry7Fg5HjKsEuN1bCvXo4P6tA=",
            ),
            // A Slack webhook, where the path is the credential.
            (
                "SLACK_WEBHOOK_PATH",
                "/services/T024BE7LD/B01UBEXAMPLE/aBcDeFgHiJkLmNoPqRsTuVwX",
            ),
            // And `~/`, which the shape accepted for the same reason.
            ("SIGNING_KEY", "~/8kQnT2pVx9LmZaWd3Ry7Fg5HjKsEuN1bCvXo4P"),
        ] {
            let secrets = Secrets::carried_by(&env(&[(name, value)]), &[], &[]);

            assert_eq!(
                secrets.scrub(&format!("error: rejected {value} (401)")),
                format!("error: rejected [redacted: {name}] (401)"),
                "{value} reached the database"
            );
        }
    }

    /// **The gap this module used to record and not close.** A value can be
    /// written into a `.env` inside a checkout without ever reaching the
    /// session's environment, and a setup script reading that file — which is
    /// what the file is for — prints it into a failure that is stored forever.
    ///
    /// Three configurations do it, and each is one row here. The bait is that
    /// the environment holds *nothing*: with the files left out, every one of
    /// these came back unchanged.
    #[test]
    fn a_value_written_into_a_file_is_hidden_too() {
        for (name, value) in [
            // Two repositories set the same variable. One value reaches the
            // environment; the loser is still written to its own file.
            ("DATABASE_URL", "postgres://app:Qm4vT8xLe2Rd@db:5432/web"),
            // A repository sets the agent's own key variable, which is taken
            // out of the environment entirely and written to the file anyway.
            ("ANTHROPIC_API_KEY", "sk-ant-api03-7hQ2vLp9XeRtK4mZ"),
            // A project's environment sets a variable a repository overrides,
            // which leaves the environment's value in every other checkout's
            // file and in no process at all.
            ("STRIPE_KEY", "sk_live_51QxR7mKv9ZtB3nWfA8"),
        ] {
            let secrets = Secrets::carried_by(&[], &[], &env(&[(name, value)]));

            assert_eq!(
                secrets.scrub(&format!("error: rejected {value} (401)")),
                format!("error: rejected [redacted: {name}] (401)"),
                "{value} reached the database"
            );
        }
    }

    /// The `paths` exemption is about what this worker pushed, so it stops at
    /// the environment. A repository's file setting one of those names is
    /// somebody's configuration and is replaced like anything else — noisy,
    /// and the safe direction.
    #[test]
    fn a_declared_path_name_in_a_file_is_not_exempt() {
        let secrets = Secrets::carried_by(
            &env(&[("PATH", "/usr/local/bin:/usr/bin:/bin")]),
            &["PATH"],
            &env(&[("PATH", "/opt/Qm4vT8xLe2Rd/bin")]),
        );

        assert_eq!(
            secrets.scrub("sh: /opt/Qm4vT8xLe2Rd/bin/node: not found"),
            "sh: [redacted: PATH]/node: not found"
        );
        assert_eq!(
            secrets.scrub("sh: /usr/local/bin/node: not found"),
            "sh: /usr/local/bin/node: not found",
            "the worker's own push is still exempt"
        );
    }

    /// A password and the connection string built around it are both
    /// variables. Replacing the password first leaves the URL in pieces —
    /// host, user and database still readable — which is the half-redaction
    /// that reads as safe and is not.
    #[test]
    fn the_longest_value_is_replaced_while_it_is_still_whole() {
        let secrets = Secrets::carried_by(
            &env(&[
                ("DB_PASSWORD", "7hQ2vLp9XeRt"),
                (
                    "DATABASE_URL",
                    "postgres://app:7hQ2vLp9XeRt@db.internal:5432/billing",
                ),
            ]),
            &[],
            &[],
        );

        assert_eq!(
            secrets
                .scrub("could not connect to postgres://app:7hQ2vLp9XeRt@db.internal:5432/billing"),
            "could not connect to [redacted: DATABASE_URL]",
            "the host and the database name are part of the secret too"
        );
    }

    /// **Full values only, on purpose.** Anything that can ask this whether a
    /// fragment was replaced can test a guess against it; answering only for
    /// the complete value makes that exactly as expensive as guessing the
    /// secret. This pins the decision so that "improve" does not quietly
    /// become "substring".
    #[test]
    fn a_fragment_of_a_secret_is_not_an_answer() {
        let secrets =
            Secrets::carried_by(&env(&[("TOKEN", "sk_live_51QxR7mKv9ZtB3nWfA8")]), &[], &[]);

        for guess in ["sk_live_51QxR7mKv9Z", "51QxR7mKv9ZtB3nWfA8", "sk_live_"] {
            assert_eq!(
                secrets.scrub(guess),
                guess,
                "{guess} told somebody something"
            );
        }
    }

    /// Two names for one value replace once, and always under the same name.
    #[test]
    fn one_value_under_two_names_says_one_of_them() {
        let both = env(&[
            ("B_TOKEN", "sk_live_51QxR7mKv9ZtB3nWfA8"),
            ("A_TOKEN", "sk_live_51QxR7mKv9ZtB3nWfA8"),
        ]);

        assert_eq!(
            Secrets::carried_by(&both, &[], &[]).scrub("key sk_live_51QxR7mKv9ZtB3nWfA8"),
            "key [redacted: A_TOKEN]"
        );
    }

    /// Text with nothing to replace is handed back rather than rebuilt, which
    /// is what makes this cheap enough to put on a per-line path.
    #[test]
    fn text_holding_no_secret_is_not_copied() {
        let secrets =
            Secrets::carried_by(&env(&[("TOKEN", "sk_live_51QxR7mKv9ZtB3nWfA8")]), &[], &[]);

        assert!(matches!(
            secrets.scrub("npm ERR! code ELIFECYCLE"),
            Cow::Borrowed(_)
        ));
    }

    #[test]
    fn a_tail_keeps_the_end_and_says_how_much_came_before() {
        let long = format!("{}the last line\n", "noise\n".repeat(2_000));
        let kept = tail(&long, KEEP);

        assert!(kept.starts_with("… "), "{kept:.40}");
        assert!(kept.contains("of earlier output not kept"));
        assert!(
            kept.ends_with("the last line\n"),
            "the end is the part with the error in it"
        );
        assert!(kept.len() < long.len());
    }

    #[test]
    fn output_short_enough_to_keep_is_left_alone() {
        assert!(matches!(
            tail("npm ERR! ELIFECYCLE", KEEP),
            Cow::Borrowed(_)
        ));
    }

    /// A build log is not always ASCII, and a cut landing inside a character
    /// would panic on a path that only runs when something is already broken.
    #[test]
    fn a_cut_lands_on_a_character_boundary() {
        let wide = "é".repeat(4_000);
        let kept = tail(&wide, 4_095);

        assert!(kept.contains("of earlier output not kept"));
        assert!(kept.ends_with('é'));
    }
}
