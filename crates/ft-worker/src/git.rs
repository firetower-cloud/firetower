//! Mirrors and worktrees.
//!
//! Each host keeps one bare mirror per repository and cuts a worktree per
//! session from it. The first session on a repository pays for the clone; every
//! session after gets a worktree in well under a second, which is what makes
//! launching feel free.

use crate::askpass::Askpass;
use anyhow::{bail, Context, Result};
use ft_core::WorkSummary;
use ft_proto::{Credential, ProbeFailure, RemoteInfo};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tokio::process::Command;

/// A remote that answers slowly is indistinguishable from one that never will,
/// and someone is watching a spinner. Give up and say so.
const PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

/// Where a host keeps its git state.
#[derive(Debug, Clone)]
pub struct GitRoot {
    mirrors: PathBuf,
    worktrees: PathBuf,
}

/// Print a path with a character outside ASCII as itself, rather than as the
/// octal escapes `core.quotePath` defaults to.
///
/// The review sheet reads the file names back out of the diff and sends them to
/// `git add`, so a name that arrives escaped is a commit that cannot be made.
/// `split_diff` unescapes what git still quotes — a tab or a quote in a name —
/// but an accent is the common case and this keeps it plain.
const QUOTE_PATH: &str = "core.quotePath=false";

/// The empty tree. Every git repository has it without being told, which is
/// what makes it the thing to compare against when there is no commit to
/// compare against — a branch that is its own root reads as all additions,
/// which is what it is.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// What a checkout was cut from.
///
/// A name on its own was enough until a repository with no commits in it could
/// be worked on. There is no trunk in one, so the name is of a branch that does
/// not exist yet, and every count and diff against it has to measure from
/// nothing instead. That is a fact about how the worktree was cut, so it is
/// carried with the name rather than guessed at each read: "this ref does not
/// resolve" is *also* what a deleted branch and a mistyped base look like, and
/// measuring those from nothing would report the whole repository as the work
/// of one session.
#[derive(Debug, Clone)]
pub struct Base {
    /// The branch the session was cut from, as it was recorded.
    pub name: String,
    /// Whether that branch had no commits — no trunk to cut from.
    pub unborn: bool,
}

impl Base {
    /// A base that exists, which is every ordinary session.
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            unborn: false,
        }
    }
}

/// What to measure a checkout against, once the refs have been asked.
enum Against {
    /// A ref that resolves here.
    Ref(String),
    /// Nothing at all: the branch is its own root, so there is no base commit
    /// and the comparison is against the empty tree.
    Root,
}

/// A worktree, as cut.
#[derive(Debug)]
pub struct Cut {
    pub path: PathBuf,
    /// The branch it is on, which is not always the one asked for: two sessions
    /// from one prompt want the same name and only the first can have it.
    pub branch: String,
    /// Whether it was cut with no trunk to cut from, so the first commit on it
    /// will be a root commit and the first push is what creates the trunk.
    pub unborn: bool,
}

impl GitRoot {
    pub fn new(base: impl AsRef<Path>) -> Self {
        let base = base.as_ref();
        Self {
            mirrors: base.join("repos"),
            worktrees: base.join("worktrees"),
        }
    }

    /// `github.com-acme-backend.git` — flat, collision-free, and readable when
    /// you're looking at the directory wondering what's on disk.
    pub fn mirror_path(&self, slug: &str) -> PathBuf {
        let flat: String = slug
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        self.mirrors.join(format!("{flat}.git"))
    }

    /// Where a named workspace lives.
    pub fn worktree_path(&self, name: &str) -> PathBuf {
        self.worktrees.join(name)
    }

    /// Can we reach this repository, and what is its default branch?
    ///
    /// `ls-remote` answers both in one round trip without cloning, which is what
    /// makes it usable while someone is still looking at the form. Reading the
    /// branch here is also how a repository whose trunk isn't called `main`
    /// stops being broken by an assumption.
    pub async fn probe(
        &self,
        remote: &str,
        credential: Option<Credential>,
    ) -> Result<RemoteInfo, ProbeFailure> {
        let env = cred_env(credential).await.map_err(|e| {
            tracing::error!("preparing credentials: {e:#}");
            ProbeFailure::Unreachable
        })?;

        // No `HEAD` argument: naming a ref restricts the output to that ref,
        // and the branch list has to come out of this same call.
        let args = ["ls-remote", "--symref", remote];
        let probe = run_env(Path::new("."), "git", &args, &env.vars);

        let output = match tokio::time::timeout(PROBE_TIMEOUT, probe).await {
            Ok(Ok(out)) => out,
            Ok(Err(e)) => {
                // What git said, kept where someone can read it. The frame
                // carries a category and nothing else, and `Unreachable` is
                // also where everything unrecognised lands — so without this
                // line a failure we have no case for is indistinguishable from
                // a network that is genuinely down.
                let said = format!("{e:#}");
                tracing::warn!(remote, "ls-remote failed: {said}");
                return Err(classify(&said));
            }
            Err(_) => {
                tracing::warn!(remote, "ls-remote gave up after {PROBE_TIMEOUT:?}");
                return Err(ProbeFailure::Unreachable);
            }
        };

        // ref: refs/heads/trunk\tHEAD
        // 5f3a…\tHEAD
        let default_branch = output
            .lines()
            .find_map(|l| l.strip_prefix("ref: refs/heads/"))
            .and_then(|l| l.split_whitespace().next())
            .unwrap_or("main")
            .to_string();

        let mut branches: Vec<String> = output
            .lines()
            .filter_map(|l| l.split_once("\trefs/heads/"))
            .map(|(_, name)| name.trim().to_string())
            .collect();
        branches.sort();
        branches.dedup();

        Ok(RemoteInfo {
            default_branch,
            branches,
            // No object lines means no commits, so there is nothing to branch
            // from — worth saying now rather than failing during the clone.
            empty: !output
                .lines()
                .any(|l| !l.starts_with("ref:") && !l.trim().is_empty()),
        })
    }

    /// Clone the mirror if it's cold, fetch if it's warm.
    ///
    /// Returns the mirror path and whether it had to clone, so the caller can
    /// say "fetched from the mirror" versus "cloned" in the event log.
    pub async fn ensure_mirror(
        &self,
        remote: &str,
        slug: &str,
        credential: Option<Credential>,
        progress: Option<Progress<'_>>,
    ) -> Result<(PathBuf, bool)> {
        let path = self.mirror_path(slug);
        let env = cred_env(credential).await?;

        if path.join("HEAD").exists() {
            // Repairs a mirror made by an older build as well as configuring a
            // new one; setting it is idempotent.
            self.set_refspec(&path).await?;
            transferring(
                &self.mirrors,
                &[
                    "--git-dir",
                    path.to_str().unwrap(),
                    "fetch",
                    "--all",
                    "--prune",
                    "--progress",
                ],
                &env.vars,
                progress,
            )
            .await
            .with_context(|| format!("fetching {slug}"))?;
            return Ok((path, false));
        }

        tokio::fs::create_dir_all(&self.mirrors)
            .await
            .with_context(|| format!("creating {}", self.mirrors.display()))?;

        transferring(
            &self.mirrors,
            &[
                "clone",
                "--bare",
                "--progress",
                remote,
                path.to_str().unwrap(),
            ],
            &env.vars,
            progress,
        )
        .await
        .with_context(|| format!("cloning {remote}"))?;

        self.set_refspec(&path).await?;

        // A bare clone puts the remote's branches in `refs/heads/*` and creates
        // no remote-tracking refs at all. One fetch with the refspec now set
        // populates `refs/remotes/origin/*`, so the first session branches from
        // the same place as every session after it.
        transferring(
            &self.mirrors,
            &[
                "--git-dir",
                path.to_str().unwrap(),
                "fetch",
                "--prune",
                "--progress",
                "origin",
            ],
            &env.vars,
            progress,
        )
        .await
        .with_context(|| format!("fetching {slug} after cloning"))?;

        Ok((path, true))
    }

    /// Fetch the remote's branches into `refs/remotes/origin/*`.
    ///
    /// A bare clone configures no refspec at all, so every later fetch is a
    /// no-op and the mirror silently freezes at the moment it was made. The
    /// obvious repair — cloning with `--mirror` — is worse: that maps
    /// `+refs/*:refs/*`, so fetching tries to overwrite local branches, and git
    /// refuses outright as soon as one of them is checked out by a worktree.
    /// One live session would break every session after it.
    ///
    /// The ordinary refspec is the answer. Remote branches land somewhere that
    /// never collides with the branches sessions work on.
    async fn set_refspec(&self, mirror: &Path) -> Result<()> {
        run(
            &self.mirrors,
            "git",
            &[
                "--git-dir",
                mirror.to_str().unwrap(),
                "config",
                "remote.origin.fetch",
                "+refs/heads/*:refs/remotes/origin/*",
            ],
        )
        .await
        .context("configuring the mirror's fetch")?;
        Ok(())
    }

    /// Cut a worktree on a new branch from `base`.
    ///
    /// Two sessions started from the same prompt want the same branch name, so
    /// the first one gets it and the rest are numbered. Keeping the clean name
    /// for the common case matters: this is what shows up on the pull request.
    ///
    /// Returns where it landed, the branch actually used, and whether there was
    /// a trunk to cut from at all.
    pub async fn add_worktree(
        &self,
        mirror: &Path,
        branch: &str,
        base: &str,
        workspace: &str,
    ) -> Result<Cut> {
        let dest = self.worktree_path(workspace);
        self.add_worktree_at(mirror, branch, base, &dest).await
    }

    /// The same, at a path the caller has already decided.
    ///
    /// A workspace holds a checkout per repository now, so where one goes is
    /// the caller's business — and one of them may be the workspace itself, for
    /// a session laid out before that was true.
    pub async fn add_worktree_at(
        &self,
        mirror: &Path,
        branch: &str,
        base: &str,
        dest: &Path,
    ) -> Result<Cut> {
        let dest = dest.to_path_buf();
        tokio::fs::create_dir_all(&self.worktrees).await?;
        if let Some(parent) = dest.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }

        // Before anything is called taken, drop what only looks taken. A
        // workspace removed by hand — or by a host that died mid-clean-up —
        // leaves an administrative entry behind that git still counts, and
        // pruning it is what turns "everything breaks" into "nothing happened".
        // Best effort: a mirror too old to have a worktree list is not a reason
        // to refuse to make one.
        let _ = run(
            &self.worktrees,
            "git",
            &["--git-dir", mirror.to_str().unwrap(), "worktree", "prune"],
        )
        .await;

        let dest = self.free_path(dest).await?;

        let (from, unborn) = self.cut_from(mirror, base).await?;
        let from = from.as_str();

        // What git says is taken, rather than what git says when it refuses.
        // The retry below still reads the error text, because two sessions
        // starting together can both find a name free and only one can have it
        // — but a name that is already taken when we look should never reach
        // that path, and never depends on git's wording or the machine's
        // locale to be recognised.
        let taken = self.branches_in_use(mirror).await;

        let mut last_error = None;
        for attempt in 1..=20u32 {
            let candidate = if attempt == 1 {
                branch.to_string()
            } else {
                format!("{branch}-{attempt}")
            };

            if taken.contains(&candidate) {
                continue;
            }

            match run(
                &self.worktrees,
                "git",
                &[
                    "--git-dir",
                    mirror.to_str().unwrap(),
                    "worktree",
                    "add",
                    "-b",
                    &candidate,
                    dest.to_str().unwrap(),
                    from,
                ],
            )
            .await
            {
                Ok(_) => {
                    // The scaffolding comes back out. Deleting the branch ref
                    // while HEAD is a symbolic ref to it is what leaves the
                    // worktree on a branch that does not exist yet — the state
                    // `git worktree add --orphan` would have made — so the
                    // agent's first commit is a root commit with nothing of
                    // ours behind it.
                    if unborn {
                        run(
                            &dest,
                            "git",
                            &["update-ref", "-d", &format!("refs/heads/{candidate}")],
                        )
                        .await
                        .with_context(|| format!("leaving {candidate} unborn after cutting it"))?;
                    }
                    return Ok(Cut {
                        path: dest,
                        branch: candidate,
                        unborn,
                    });
                }
                Err(e) => {
                    if !name_is_taken(&e.to_string()) {
                        return Err(e)
                            .with_context(|| format!("creating worktree {candidate} from {from}"));
                    }
                    last_error = Some(e);
                }
            }
        }

        // `last_error` is absent when every candidate was already taken at the
        // moment we looked, so none of them reached git. Unwrapping it here
        // panicked the worker; saying what happened does not.
        match last_error {
            Some(e) => {
                Err(e).with_context(|| format!("every name from {branch} onwards was taken"))
            }
            None => bail!("every name from {branch} onwards is already taken"),
        }
    }

    /// The commit-ish to cut a worktree from, and whether it is scaffolding.
    ///
    /// Ordinarily the base's remote-tracking ref — `origin/main` rather than
    /// `main`, because the local ref is whatever the clone saw once while the
    /// remote-tracking one is what the last fetch found.
    ///
    /// A repository with no commits in it has neither, and `git worktree add`
    /// needs *something* to cut from. `--orphan` does exactly this and arrived
    /// in git 2.42; the image this ships in carries 2.39 and a worker installed
    /// on somebody's own machine can be older still, so it is done by hand: a
    /// commit holding the empty tree, written into this mirror's object store
    /// and never pushed anywhere. The caller cuts from it and then deletes the
    /// branch ref, which leaves the worktree where `--orphan` would have.
    ///
    /// A base that simply is not here — a branch deleted upstream, a name
    /// somebody mistyped — is handed back as written, so git refuses it by
    /// name the way it always has. Only a repository with no refs at all gets
    /// the root treatment, because only that one has no trunk to be wrong
    /// about.
    async fn cut_from(&self, mirror: &Path, base: &str) -> Result<(String, bool)> {
        let tracking = format!("origin/{base}");
        if self.resolves(mirror, &tracking).await {
            return Ok((tracking, false));
        }
        if self.resolves(mirror, base).await {
            return Ok((base.to_string(), false));
        }
        if !self.has_refs(mirror).await {
            let seed = run(
                &self.worktrees,
                "git",
                &[
                    "--git-dir",
                    mirror.to_str().unwrap(),
                    // An identity is required even for a commit nothing will
                    // ever read, and this container has none.
                    "-c",
                    &format!("user.name={}", UNATTRIBUTED.name),
                    "-c",
                    &format!("user.email={}", UNATTRIBUTED.email),
                    "commit-tree",
                    EMPTY_TREE,
                    "-m",
                    "scaffolding for a repository with no commits; deleted immediately",
                ],
            )
            .await
            .context("making something to cut an unborn branch from")?;
            return Ok((seed.trim().to_string(), true));
        }
        Ok((base.to_string(), false))
    }

    /// Whether a ref or commit-ish is in this repository.
    async fn resolves(&self, git_dir: &Path, what: &str) -> bool {
        run(
            &self.worktrees,
            "git",
            &[
                "--git-dir",
                git_dir.to_str().unwrap(),
                "rev-parse",
                "--verify",
                "--quiet",
                what,
            ],
        )
        .await
        .is_ok()
    }

    /// Whether this mirror holds any ref at all.
    ///
    /// False for the mirror of a repository nobody has pushed to yet, which is
    /// the one case with no trunk to cut from. True — the benefit of the doubt
    /// — when git cannot be asked, so a mirror that cannot be read fails at
    /// the worktree with git's own words rather than being treated as empty.
    async fn has_refs(&self, mirror: &Path) -> bool {
        run(
            &self.worktrees,
            "git",
            &[
                "--git-dir",
                mirror.to_str().unwrap(),
                "for-each-ref",
                "--count=1",
                "--format=%(refname)",
            ],
        )
        .await
        .map(|out| !out.trim().is_empty())
        .unwrap_or(true)
    }

    /// A directory nothing is in, starting from the one asked for.
    ///
    /// An empty directory is not in the way — the workspace is made before
    /// anything is checked into it, and a checkout that *is* the workspace
    /// would otherwise refuse on the directory holding it.
    ///
    /// One that is genuinely occupied used to end the session. It is numbered
    /// instead, the way a taken branch name is: the caller is told the path it
    /// got, records that, and the session runs.
    async fn free_path(&self, dest: PathBuf) -> Result<PathBuf> {
        for attempt in 1..=20u32 {
            let candidate = if attempt == 1 {
                dest.clone()
            } else {
                let name = dest
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "worktree".to_string());
                dest.with_file_name(format!("{name}-{attempt}"))
            };

            let occupied = match tokio::fs::read_dir(&candidate).await {
                Ok(mut entries) => entries.next_entry().await.ok().flatten().is_some(),
                Err(_) => candidate.exists(),
            };
            if !occupied {
                return Ok(candidate);
            }
        }
        bail!(
            "every directory from {} onwards is already in use",
            dest.display()
        )
    }

    /// Every branch name this mirror cannot hand out again.
    ///
    /// Local branches and the branches its worktrees are on. Empty when git
    /// cannot be asked, which leaves the retry loop to find out the slow way
    /// rather than refusing to start.
    async fn branches_in_use(&self, mirror: &Path) -> std::collections::HashSet<String> {
        let mut taken = std::collections::HashSet::new();

        if let Ok(out) = run(
            &self.worktrees,
            "git",
            &[
                "--git-dir",
                mirror.to_str().unwrap(),
                "for-each-ref",
                "--format=%(refname:short)",
                "refs/heads",
            ],
        )
        .await
        {
            taken.extend(
                out.lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty()),
            );
        }

        // A branch checked out by a worktree is refused even where the ref
        // itself would have been free, so both lists matter.
        if let Ok(out) = run(
            &self.worktrees,
            "git",
            &[
                "--git-dir",
                mirror.to_str().unwrap(),
                "worktree",
                "list",
                "--porcelain",
            ],
        )
        .await
        {
            taken.extend(
                out.lines()
                    .filter_map(|l| l.strip_prefix("branch "))
                    .map(|r| r.trim().trim_start_matches("refs/heads/").to_string()),
            );
        }

        taken
    }

    /// Whether a worktree's branch can be moved, and why not when it cannot.
    ///
    /// A branch is cut before anybody has said what the work is — the first
    /// line of a prompt is all there is at `t=0` — and the agent's first turn
    /// is where that is finally known. This is what decides whether the branch
    /// may still catch up.
    ///
    /// **Local, on its first commit, and still the one checked out here.** Each
    /// of the three is a way the move would surprise somebody rather than help
    /// them:
    ///
    /// * **Pushed** — the name is on a remote, in somebody's clone, and
    ///   possibly in a pull request. Moving the local one leaves the pushed
    ///   branch behind as a copy nothing updates.
    /// * **Carries commits** — `git branch -m` takes them with it and loses
    ///   nothing, so this is not about safety. It is about the branch having
    ///   become something somebody has worked on and looked at under a name.
    ///   At turn one there are none, which is when this is meant to happen.
    /// * **Not the branch we recorded** — somebody checked something else out
    ///   in here. Moving the current branch would then move *theirs*, and
    ///   moving the recorded one would move a branch that is not checked out.
    pub async fn branch_can_move(
        &self,
        dest: &Path,
        from: &str,
        base: &Base,
    ) -> Result<Option<&'static str>> {
        let on = run(dest, "git", &["symbolic-ref", "--short", "HEAD"])
            .await
            .map(|out| out.trim().to_string())
            .unwrap_or_default();
        if on != from {
            return Ok(Some("the worktree is on a different branch"));
        }

        if self.on_the_remote(dest, from).await {
            return Ok(Some("it has been pushed"));
        }
        if self.summary(dest, from, base).await?.commits.unwrap_or(0) > 0 {
            return Ok(Some("it has commits on it"));
        }
        Ok(None)
    }

    /// Whether a branch of this name is on the remote.
    ///
    /// Deliberately not [`WorkSummary::pushed`], which asks whether the branch
    /// has an upstream at all — and `git worktree add -b` from `origin/main`
    /// gives a branch one the moment it is cut, before anybody has pushed
    /// anything. The question that matters here is whether *this name* is on
    /// the far end, because that is the name a move would leave behind as a
    /// copy nothing updates.
    ///
    /// Read from the worktree, which shares the mirror's refs: a push sets
    /// `refs/remotes/origin/<branch>` and so does a fetch that finds somebody
    /// else's branch of the same name, and either is a reason to leave it.
    async fn on_the_remote(&self, dest: &Path, branch: &str) -> bool {
        run(
            dest,
            "git",
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("refs/remotes/origin/{branch}"),
            ],
        )
        .await
        .is_ok()
    }

    /// Move a worktree's branch, numbering the name if it is taken.
    ///
    /// Numbered by the rule [`Self::add_worktree_at`] already uses — the first
    /// session to want a name gets it and the rest are `-2`, `-3`. Reused
    /// rather than restated: two schemes for the same collision is two answers
    /// to "what is my branch called".
    ///
    /// An unborn branch moves with `symbolic-ref` rather than `branch -m`. It
    /// has no ref to rename — `add_worktree_at` deleted it on purpose, so the
    /// first commit is a root commit — and `branch -m` fails on one.
    ///
    /// Call [`Self::branch_can_move`] first. This does not ask again.
    pub async fn move_branch(&self, mirror: &Path, dest: &Path, to: &str) -> Result<String> {
        let taken = self.branches_in_use(mirror).await;
        let name = (1..=20u32)
            .map(|n| {
                if n == 1 {
                    to.to_string()
                } else {
                    format!("{to}-{n}")
                }
            })
            .find(|candidate| !taken.contains(candidate))
            .context("every name from that one onwards is already taken")?;

        if born(dest).await {
            run(dest, "git", &["branch", "-m", &name]).await
        } else {
            // Nothing to rename: the ref was deleted to leave this worktree
            // where `git worktree add --orphan` would have. Point HEAD at the
            // new name instead, and the first commit creates it.
            run(
                dest,
                "git",
                &["symbolic-ref", "HEAD", &format!("refs/heads/{name}")],
            )
            .await
        }
        .with_context(|| format!("moving a branch to {name}"))?;

        Ok(name)
    }

    /// Remove a worktree and forget it. Safe to call when it's already gone.
    pub async fn remove_worktree(&self, mirror: &Path, name: &str) -> Result<()> {
        let dest = self.worktree_path(name);
        self.remove_worktree_at(mirror, &dest).await
    }

    /// The same, for a worktree at a path the caller already knows.
    pub async fn remove_worktree_at(&self, mirror: &Path, dest: &Path) -> Result<()> {
        let dest = dest.to_path_buf();
        if !dest.exists() {
            return Ok(());
        }
        run(
            &self.worktrees,
            "git",
            &[
                "--git-dir",
                mirror.to_str().unwrap(),
                "worktree",
                "remove",
                "--force",
                dest.to_str().unwrap(),
            ],
        )
        .await?;
        Ok(())
    }

    /// What is in the workspace that isn't safely elsewhere yet.
    ///
    /// This is what makes ending a session a decision rather than a gamble:
    /// uncommitted files and unpushed commits are exactly what would be lost.
    pub async fn summary(&self, dest: &Path, branch: &str, base: &Base) -> Result<WorkSummary> {
        // The same stale-ref problem the diff has, and the same answer: counted
        // against the bare name, `ahead` and `commits` included everything
        // anyone else had merged since this mirror was made.
        let against = self.against(dest, base).await;
        let dirty = run(dest, "git", &["status", "--porcelain"]).await?;
        let uncommitted = dirty.lines().filter(|l| !l.trim().is_empty()).count() as u32;

        // `@{upstream}` rather than `origin/<branch>`: these worktrees hang off
        // a mirror, where fetched refs live under `refs/heads/*` and there is
        // no `refs/remotes/origin/*` to compare against. The upstream is what
        // the push actually set, so it is what knows.
        let pushed = run(dest, "git", &["rev-parse", "--verify", "@{upstream}"])
            .await
            .is_ok();

        // A branch with nothing on it yet is not a revision, so every range
        // below would be read by git as a path that does not exist. Counted as
        // the nothing it is instead, and `uncommitted` above still says what is
        // in the workspace — which on a session this new is all of it.
        let (ahead, commits) = if !born(dest).await {
            (0, Some(0))
        } else {
            match &against {
                Against::Ref(base) => {
                    let range = if pushed {
                        "@{upstream}..HEAD".to_string()
                    } else {
                        // Never pushed: everything this session did is at risk.
                        format!("{base}..HEAD")
                    };
                    (
                        count(dest, &range).await.unwrap_or(0),
                        // Always against the base, whatever the push state.
                        // `ahead` stops answering this the moment a branch is
                        // pushed, and a pushed branch holding nothing is
                        // exactly the case that looked ready to open a pull
                        // request from and had nothing to open one for.
                        count(dest, &format!("{base}..HEAD")).await,
                    )
                }
                // No trunk to count against, so the whole branch is the count:
                // every commit on it is one the base does not have, because
                // there is no base.
                Against::Root => {
                    let range = if pushed {
                        "@{upstream}..HEAD".to_string()
                    } else {
                        "HEAD".to_string()
                    };
                    (
                        count(dest, &range).await.unwrap_or(0),
                        count(dest, "HEAD").await,
                    )
                }
            }
        };

        Ok(WorkSummary {
            branch: branch.to_string(),
            uncommitted,
            ahead,
            pushed,
            commits,
            // What the refs say now, not what was true when this was cut.
            // Pushing one of these sessions is what creates the trunk, and from
            // then on this is an ordinary branch with an ordinary base — so
            // whoever is drawing a button gets a current answer rather than one
            // it has to date itself.
            unborn: matches!(against, Against::Root),
        })
    }

    /// Commit whatever the agent left behind, including new files.
    /// Commit the workspace, or only the paths somebody chose.
    ///
    /// `paths` empty means everything, which is what an unattended session
    /// wants and what this always used to do. A list means exactly those, and
    /// exactly those — anything already staged from an earlier attempt is
    /// unstaged first, or unticking a file in the review sheet would not
    /// actually leave it out.
    ///
    /// Paths are passed after `--`, so a file called `-f` is a file rather than
    /// an argument.
    pub async fn commit(
        &self,
        dest: &Path,
        message: &str,
        paths: &[String],
        author: Option<&ft_proto::Author>,
    ) -> Result<String> {
        if paths.is_empty() {
            run(dest, "git", &["add", "-A"]).await?;
        } else {
            // Start from nothing staged. A previous run, or the agent itself,
            // may have staged something nobody asked to include.
            run(dest, "git", &["reset"]).await?;
            let mut args = vec!["add", "--"];
            args.extend(paths.iter().map(String::as_str));
            run(dest, "git", &args).await?;
        }

        let staged = run(dest, "git", &["diff", "--cached", "--name-only"]).await?;
        if staged.trim().is_empty() {
            bail!("there is nothing to commit");
        }

        // Given on the command rather than written to a config file. A worker
        // is shared by every session on a host, so a global identity would be
        // one person's name on another person's commit — and this container
        // has no identity at all, which is the error git gives instead of a
        // commit: "Author identity unknown".
        let author = author.unwrap_or(&UNATTRIBUTED);
        let name = format!("user.name={}", author.name);
        let email = format!("user.email={}", author.email);
        run(
            dest,
            "git",
            &["-c", &name, "-c", &email, "commit", "-m", message],
        )
        .await?;
        let count = staged.lines().filter(|l| !l.trim().is_empty()).count();
        Ok(format!(
            "committed {count} {}",
            if count == 1 { "file" } else { "files" }
        ))
    }

    /// Send the branch to the remote, so the work survives the workspace.
    ///
    /// For a session cut from a repository with no commits, this is also what
    /// creates the trunk. Nothing else can: a pull request needs a branch to go
    /// into, and a host whose repository is empty names its default branch
    /// after the first ref it is given — so the trunk goes first, under the
    /// name the session was cut against, and the branch follows it.
    ///
    /// That push is best effort. If a trunk appeared while this session was
    /// running, git refuses it as not a fast-forward, which is the right answer
    /// — the branch still goes up and the ordinary pull request is the way out.
    pub async fn push(
        &self,
        dest: &Path,
        branch: &str,
        base: &Base,
        credential: Option<Credential>,
    ) -> Result<String> {
        let env = cred_env(credential).await?;

        let mut created = None;
        if base.unborn
            && born(dest).await
            && matches!(self.against(dest, base).await, Against::Root)
        {
            let trunk = format!("HEAD:refs/heads/{}", base.name);
            match run_env(dest, "git", &["push", "origin", &trunk], &env.vars).await {
                Ok(_) => created = Some(base.name.clone()),
                Err(e) => {
                    tracing::warn!(base = %base.name, "could not create the trunk: {e:#}");
                }
            }
        }

        run_env(
            dest,
            "git",
            &["push", "--set-upstream", "origin", branch],
            &env.vars,
        )
        .await
        .with_context(|| format!("pushing {branch}"))?;

        Ok(match created {
            Some(trunk) => format!("pushed {branch} and created {trunk}"),
            None => format!("pushed {branch}"),
        })
    }

    /// The base branch, as a ref that is actually current.
    ///
    /// `refs/heads/main` in the mirror is written once, by the `clone --bare`
    /// that made it, and never again: fetches carry the refspec
    /// `+refs/heads/*:refs/remotes/origin/*`, so what they move is
    /// `refs/remotes/origin/main`. The bare name therefore still points at
    /// whatever main was on the day this machine first saw the repository.
    ///
    /// Everything merged into main since then sits between that ref and any
    /// branch cut afterwards — so a session was credited with every change
    /// anyone else had landed in the meantime. It showed up as a review sheet
    /// full of files the agent had never touched, and it got worse the longer
    /// the mirror had been there.
    ///
    /// Falls back to the name as given, which is what a base that is not a
    /// remote branch — a local test fixture, a detached ref — needs.
    ///
    /// And for a session cut from a repository with no commits, to nothing at
    /// all. The name is asked for first even then: pushing one of these
    /// sessions is what creates the trunk, so from the next read onwards there
    /// is a real base here and the ordinary answer is the right one.
    async fn against(&self, dest: &Path, base: &Base) -> Against {
        let tracking = format!("refs/remotes/origin/{}", base.name);
        if run(
            dest,
            "git",
            &["rev-parse", "--verify", "--quiet", &tracking],
        )
        .await
        .is_ok()
        {
            return Against::Ref(tracking);
        }
        if !base.unborn
            || run(
                dest,
                "git",
                &["rev-parse", "--verify", "--quiet", &base.name],
            )
            .await
            .is_ok()
        {
            return Against::Ref(base.name.clone());
        }
        Against::Root
    }

    /// The unified diff of the work so far.
    ///
    /// Computed here rather than on the control plane: less traffic, and it
    /// works when the laptop has no clone of the repository at all.
    pub async fn diff(&self, dest: &Path, base: &Base) -> Result<String> {
        self.diff_since(dest, base, ft_core::DiffSince::Base).await
    }

    /// The diff from the base, or only what the last commit does not hold.
    pub async fn diff_since(
        &self,
        dest: &Path,
        base: &Base,
        since: ft_core::DiffSince,
    ) -> Result<String> {
        if since == ft_core::DiffSince::Head {
            // What is not committed yet: the working tree against HEAD, plus
            // the files git does not know about at all.
            //
            // Nothing committed means no HEAD to hold anything back, so all of
            // it is in the untracked half.
            let out = if born(dest).await {
                run(dest, "git", &["-c", QUOTE_PATH, "diff", "HEAD"]).await?
            } else {
                String::new()
            };
            let untracked = self.untracked_diff(dest).await.unwrap_or_default();
            return Ok(format!("{out}{untracked}"));
        }
        let base = &match self.against(dest, base).await {
            Against::Ref(base) => base,
            // No base to come from, so everything on the branch is an
            // addition — which is what comparing against the empty tree says.
            Against::Root => EMPTY_TREE.to_string(),
        };
        // One comparison, from where the branch left the base to what is on
        // disk right now.
        //
        // This was three diffs concatenated — `base...HEAD`, then `git diff`,
        // then the untracked files. A file the agent committed and then edited
        // again appeared in the first two, so the sheet listed it twice, added
        // its line counts together, and offered two rows that were the same
        // file and could be left out separately.
        //
        // `base...HEAD` means merge-base(base, HEAD)..HEAD, so resolving that
        // merge base ourselves gives the same starting point to compare the
        // working tree against — committed and uncommitted work in one diff,
        // each file mentioned once.
        let from = run(dest, "git", &["merge-base", base, "HEAD"])
            .await
            .map(|sha| sha.trim().to_string())
            // No shared history to find — an unborn branch, or a base that is
            // not a ref here. Comparing against what we were given is closer
            // than comparing against nothing.
            .unwrap_or_else(|_| base.to_string());

        let out = run(dest, "git", &["-c", QUOTE_PATH, "diff", &from]).await?;
        let untracked = self.untracked_diff(dest).await.unwrap_or_default();
        Ok(format!("{out}{untracked}"))
    }

    /// Which files changed and by how much, without asking git for the hunks.
    ///
    /// The file tree marks each file added or modified and reads nothing else,
    /// and it was being handed every byte of every patch on an eight-second
    /// poll to do it. `--numstat` and `--name-status` answer the same question
    /// in about a thousandth of the bytes, and git never has to build the diff.
    ///
    /// `-z` on both, because the names are about to be used as paths: without
    /// it git escapes anything outside ASCII and the escaped name is not a file
    /// that exists.
    pub async fn changed_since(
        &self,
        dest: &Path,
        base: &Base,
        since: ft_core::DiffSince,
    ) -> Result<Vec<ft_core::FileDiff>> {
        let from = match since {
            // The empty tree when there is no HEAD yet: nothing is committed,
            // so nothing is being held back, and the untracked pass below is
            // where every file in the workspace turns up.
            ft_core::DiffSince::Head if !born(dest).await => EMPTY_TREE.to_string(),
            ft_core::DiffSince::Head => "HEAD".to_string(),
            ft_core::DiffSince::Base => match self.against(dest, base).await {
                Against::Ref(base) => run(dest, "git", &["merge-base", &base, "HEAD"])
                    .await
                    .map(|sha| sha.trim().to_string())
                    .unwrap_or(base),
                Against::Root => EMPTY_TREE.to_string(),
            },
        };

        let counts = run(
            dest,
            "git",
            &["-c", QUOTE_PATH, "diff", "--numstat", "-z", &from],
        )
        .await?;
        let states = run(
            dest,
            "git",
            &["-c", QUOTE_PATH, "diff", "--name-status", "-z", &from],
        )
        .await?;

        let mut files: Vec<ft_core::FileDiff> = Vec::new();
        let mut counted = numstat(&counts);
        for (path, status) in name_status(&states) {
            let (added, removed) = counted.remove(&path).unwrap_or((0, 0));
            files.push(ft_core::FileDiff {
                path,
                added,
                removed,
                // Not asked for, so not sent — and not `truncated`, which means
                // a patch that was cut rather than one nobody wanted.
                patch: String::new(),
                fresh: status == 'A',
                truncated: false,
            });
        }

        // Untracked files are not in either listing — the same reason the full
        // diff has to go and find them. Every one of them is new, and all of it
        // is added; counting the lines means reading the file, which is still
        // far less work than diffing it against nothing.
        for path in self.untracked(dest).await? {
            let added = tokio::fs::read(dest.join(&path))
                .await
                .map(|bytes| {
                    if bytes.contains(&0) {
                        // Binary. `--numstat` says `-` for these and the sheet
                        // draws no number, so nor does this.
                        0
                    } else {
                        bytes.iter().filter(|b| **b == b'\n').count() as u32
                    }
                })
                .unwrap_or(0);
            files.push(ft_core::FileDiff {
                path,
                added,
                removed: 0,
                patch: String::new(),
                fresh: true,
                truncated: false,
            });
        }

        Ok(files)
    }

    /// The untracked files git would not otherwise mention, as paths.
    async fn untracked(&self, dest: &Path) -> Result<Vec<String>> {
        let listed = run(
            dest,
            "git",
            &["ls-files", "-z", "--others", "--exclude-standard"],
        )
        .await?;
        Ok(listed
            .split('\0')
            .filter(|p| !p.is_empty())
            .map(str::to_string)
            .collect())
    }

    /// New files, which `git diff` says nothing about until they are tracked.
    ///
    /// An agent's first act is often to create something, and a diff that
    /// silently omits new files is worse than no diff — it looks complete.
    ///
    /// Done by comparing each against nothing rather than with `add -N`, which
    /// would write intent-to-add entries into an index the agent is also using.
    async fn untracked_diff(&self, dest: &Path) -> Result<String> {
        // Names come back NUL-separated because they are about to be used as
        // paths. Without `-z` git quotes and escapes anything outside ASCII,
        // and the escaped name is not a file that exists — an untracked
        // `média.webm` was listed, diffed as nothing, and went missing from the
        // sheet altogether.
        let listed = run(
            dest,
            "git",
            &["ls-files", "-z", "--others", "--exclude-standard"],
        )
        .await?;

        let mut out = String::new();
        for path in listed.split('\0').filter(|p| !p.is_empty()) {
            // `--no-index` exits 1 when the files differ, which here is always.
            let shown = Command::new("git")
                .args([
                    "-c",
                    QUOTE_PATH,
                    "diff",
                    "--no-index",
                    "--",
                    "/dev/null",
                    path,
                ])
                .current_dir(dest)
                .output()
                .await;

            if let Ok(shown) = shown {
                out.push_str(&String::from_utf8_lossy(&shown.stdout));
            }
        }
        Ok(out)
    }
}

/// `git diff --numstat -z`, as lines added and removed against each path.
///
/// One record is `added \t removed \t path NUL`. A rename is the odd one:
/// the path field is empty and two more NUL-terminated fields follow, the name
/// before and the name after — and the name after is the one to key on, because
/// it is the one `--name-status` and the patch both call the file.
///
/// A binary file's counts are `-`, which is not a number and is reported as no
/// lines rather than as zero lines of nothing.
fn numstat(out: &str) -> HashMap<String, (u32, u32)> {
    let mut counts = HashMap::new();
    let mut records = out.split('\0');
    while let Some(record) = records.next() {
        if record.is_empty() {
            continue;
        }
        let mut parts = record.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let count = |n: &str| n.parse::<u32>().unwrap_or(0);
        let path = if path.is_empty() {
            // A rename: `from` then `to` follow as their own records.
            let _from = records.next();
            match records.next() {
                Some(to) if !to.is_empty() => to.to_string(),
                // A record the read stopped in the middle of; there is no name
                // to key the counts on, so there is nothing to record.
                _ => continue,
            }
        } else {
            path.to_string()
        };
        counts.insert(path, (count(added), count(removed)));
    }
    counts
}

/// `git diff --name-status -z`, as a path and the letter git gave it.
///
/// One record is `status NUL path NUL`, and a rename or copy is
/// `R100 NUL from NUL to NUL` — three fields, of which the last is the name the
/// file now has.
fn name_status(out: &str) -> Vec<(String, char)> {
    let mut files = Vec::new();
    let mut records = out.split('\0');
    while let Some(status) = records.next() {
        if status.is_empty() {
            continue;
        }
        let letter = status.chars().next().unwrap_or('M');
        let Some(path) = records.next() else { break };
        let path = if matches!(letter, 'R' | 'C') {
            match records.next() {
                Some(to) => to,
                None => break,
            }
        } else {
            path
        };
        // A record the read stopped in the middle of. Pushing it would put a
        // file with no name in the sheet, which offers to commit `""`.
        if path.is_empty() {
            break;
        }
        files.push((path.to_string(), letter));
    }
    files
}

/// Run a command, capturing stdout and turning a non-zero exit into an error
/// that carries stderr — otherwise every git failure looks the same.
async fn run(cwd: &Path, program: &str, args: &[&str]) -> Result<String> {
    run_env(cwd, program, args, &[]).await
}

/// Whatever a git invocation needs in its environment, plus the credential
/// server that has to outlive the command.
struct CredEnv {
    vars: Vec<(String, String)>,
    _serving: Option<Askpass>,
}

/// Stand up a credential server if there is a credential, and describe how git
/// should reach it. With no credential this is just the settings that stop git
/// from blocking on a prompt nobody can answer.
async fn cred_env(credential: Option<Credential>) -> Result<CredEnv> {
    let mut vars = vec![
        ("GIT_TERMINAL_PROMPT".to_string(), "0".to_string()),
        // ssh has its own way of hanging on a passphrase. This is the same
        // instruction in ssh's language.
        (
            "GIT_SSH_COMMAND".to_string(),
            "ssh -oBatchMode=yes".to_string(),
        ),
    ];

    let Some(credential) = credential else {
        return Ok(CredEnv {
            vars,
            _serving: None,
        });
    };

    let helper = std::env::current_exe().context("locating this binary for git to call back")?;
    let serving = Askpass::start(credential, &helper).await?;
    vars.extend(serving.env());

    // **And nothing else may answer for this remote.** `GIT_ASKPASS` is only
    // consulted when git has to prompt, and it asks its *credential helpers*
    // first — so a machine with `credential.helper = osxkeychain` in a global
    // config, or a `store` file somebody left in a home directory, answered
    // ahead of the credential we were handed. The push went up as whoever set
    // that helper up, which is the machine's identity rather than this
    // session's owner, and nothing said so because a helper answering is the
    // ordinary case.
    //
    // An empty `credential.helper` resets the list, and config from these
    // variables is read after every file, so this empties whatever the files
    // asked for. Only when there is a credential: with none, the machine's
    // own configuration is all there is and is the right answer.
    vars.push(("GIT_CONFIG_COUNT".to_string(), "1".to_string()));
    vars.push((
        "GIT_CONFIG_KEY_0".to_string(),
        "credential.helper".to_string(),
    ));
    vars.push(("GIT_CONFIG_VALUE_0".to_string(), String::new()));

    Ok(CredEnv {
        vars,
        _serving: Some(serving),
    })
}

async fn run_env(
    cwd: &Path,
    program: &str,
    args: &[&str],
    env: &[(String, String)],
) -> Result<String> {
    run_watched(cwd, program, args, env, None).await
}

/// A git command that moves data: retried once when the network drops it, and
/// never allowed to run forever.
///
/// `curl 92`, `early EOF` and `unexpected disconnect` are the network giving up
/// partway through, not the server saying no. They are worth one more attempt —
/// a repository that doesn't exist, or that we can't read, says so the first
/// time and says the same thing every time after, so those are not retried.
async fn transferring(
    cwd: &Path,
    args: &[&str],
    env: &[(String, String)],
    progress: Option<Progress<'_>>,
) -> Result<String> {
    // Generous, because a first clone of a large repository legitimately takes
    // minutes. It exists so that a stalled transfer eventually becomes an error
    // someone can read rather than a session that waits forever.
    const CEILING: std::time::Duration = std::time::Duration::from_secs(30 * 60);

    let mut last = match attempt(cwd, args, env, progress, CEILING).await {
        Ok(out) => return Ok(out),
        Err(e) => e,
    };

    if !is_transient(&last.to_string()) {
        return Err(last);
    }

    if let Some(report) = progress {
        report("the connection dropped — trying once more".to_string());
    }
    tracing::warn!("retrying git after a dropped transfer: {last:#}");
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;

    match attempt(cwd, args, env, progress, CEILING).await {
        Ok(out) => Ok(out),
        Err(e) => {
            last = e;
            Err(last)
        }
    }
}

async fn attempt(
    cwd: &Path,
    args: &[&str],
    env: &[(String, String)],
    progress: Option<Progress<'_>>,
    ceiling: std::time::Duration,
) -> Result<String> {
    match tokio::time::timeout(ceiling, run_watched(cwd, "git", args, env, progress)).await {
        Ok(result) => result,
        Err(_) => bail!("git gave up after {} minutes", ceiling.as_secs() / 60),
    }
}

/// Whether the network dropped it, as opposed to the far end refusing.
fn is_transient(error: &str) -> bool {
    let e = error.to_ascii_lowercase();
    [
        "early eof",
        "unexpected disconnect",
        "rpc failed",
        "connection reset",
        "the remote end hung up",
        "operation timed out",
        "could not read from remote repository",
    ]
    .iter()
    .any(|marker| e.contains(marker))
}

/// What a long git command says about itself while it runs.
///
/// `git` writes progress to stderr as carriage-return-separated lines —
/// "Receiving objects:  61% (1234/2000)". Reading them as they arrive is the
/// difference between a fetch that looks frozen for eight minutes and one that
/// is visibly downloading something large.
pub type Progress<'a> = &'a (dyn Fn(String) + Send + Sync);

async fn run_watched(
    cwd: &Path,
    program: &str,
    args: &[&str],
    env: &[(String, String)],
    progress: Option<Progress<'_>>,
) -> Result<String> {
    use tokio::io::AsyncReadExt;

    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(if cwd.exists() { cwd } else { Path::new(".") })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (k, v) in env {
        command.env(k, v);
    }

    let mut child = command
        .spawn()
        .with_context(|| format!("running {program}"))?;

    let mut out = child.stdout.take().context("no stdout")?;
    let mut err = child.stderr.take().context("no stderr")?;

    // Both pipes are drained concurrently. Reading one at a time deadlocks the
    // moment the other fills its buffer, which for a chatty clone is quickly.
    let stdout = async {
        let mut buf = Vec::new();
        let _ = out.read_to_end(&mut buf).await;
        buf
    };

    let stderr = async {
        let mut collected = Vec::new();
        let mut line = Vec::new();
        let mut byte = [0u8; 1];

        while err.read_exact(&mut byte).await.is_ok() {
            collected.push(byte[0]);
            // Progress lines end in \r and overwrite each other; ordinary
            // messages end in \n. Both terminate a line for our purposes.
            if byte[0] == b'\r' || byte[0] == b'\n' {
                if let Some(report) = progress {
                    let text = String::from_utf8_lossy(&line).trim().to_string();
                    if !text.is_empty() {
                        report(text);
                    }
                }
                line.clear();
            } else {
                line.push(byte[0]);
            }
        }
        collected
    };

    let (stdout, stderr) = tokio::join!(stdout, stderr);
    let status = child.wait().await.context("waiting for git")?;

    if !status.success() {
        bail!(
            "{program} {} failed: {}",
            args.join(" "),
            what_went_wrong(&String::from_utf8_lossy(&stderr))
        );
    }

    Ok(String::from_utf8_lossy(&stdout).to_string())
}

/// The part of git's stderr worth showing someone.
///
/// Asking for `--progress` means stderr is mostly progress: hundreds of
/// carriage-return-separated counters that overwrite each other on a terminal
/// and pile up in a buffer anywhere else. One failed fetch produced an
/// eighteen-thousand-character message, of which four lines mattered — and
/// those four were at the end, past everything a person would give up reading.
///
/// So progress is dropped and the tail is kept. If nothing survives the filter,
/// the raw tail is better than saying nothing at all.
fn what_went_wrong(stderr: &str) -> String {
    const KEEP: usize = 8;

    let lines: Vec<&str> = stderr
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|line| !line.is_empty() && !is_progress(line))
        .collect();

    if lines.is_empty() {
        return stderr
            .trim()
            .chars()
            .rev()
            .take(400)
            .collect::<String>()
            .chars()
            .rev()
            .collect();
    }

    lines[lines.len().saturating_sub(KEEP)..].join("\n")
}

/// A counter, not a message.
fn is_progress(line: &str) -> bool {
    let l = line.trim_start_matches("remote: ");
    [
        "Enumerating objects",
        "Counting objects",
        "Compressing objects",
        "Receiving objects",
        "Resolving deltas",
        "Updating files",
        "Cloning into",
    ]
    .iter()
    .any(|marker| l.starts_with(marker))
}

/// Whether git refused because this branch name is spoken for.
///
/// It has two ways of saying so and they are not interchangeable: a branch that
/// merely exists, and a branch checked out by another worktree. Only matching
/// the first meant a second session on the same prompt failed outright instead
/// of taking the next number — which is the whole point of the loop.
fn name_is_taken(error: &str) -> bool {
    let e = error.to_ascii_lowercase();
    e.contains("already exists") || e.contains("already used by worktree")
}

/// Who a commit belongs to when nothing better is known.
///
/// A commit that happened is worth more than a commit refused for want of a
/// name, and `.invalid` is reserved precisely so it can never be somebody's
/// real address.
/// Whether this checkout has a commit on it yet.
///
/// False on a branch cut from a repository with no commits and not committed
/// to since. Worth asking rather than assuming: an unborn HEAD is not a
/// revision, and git reads every range naming it as a path that is not there.
async fn born(dest: &Path) -> bool {
    run(dest, "git", &["rev-parse", "--verify", "--quiet", "HEAD"])
        .await
        .is_ok()
}

/// How many commits are in a range, or `None` when git would not say.
async fn count(dest: &Path, range: &str) -> Option<u32> {
    run(dest, "git", &["rev-list", "--count", range])
        .await
        .ok()
        .and_then(|c| c.trim().parse().ok())
}

static UNATTRIBUTED: std::sync::LazyLock<ft_proto::Author> =
    std::sync::LazyLock::new(|| ft_proto::Author {
        name: "Firetower".to_string(),
        email: "firetower@localhost.invalid".to_string(),
    });

/// Turn git's stderr into something the interface can act on.
///
/// Note that a private repository you have no access to and one that does not
/// exist are deliberately indistinguishable to an unauthenticated caller, so
/// "not found" is reported as denied — telling someone to check their access is
/// right far more often than telling them they typed the name wrong.
fn classify(stderr: &str) -> ProbeFailure {
    let e = stderr.to_ascii_lowercase();

    if e.contains("no such file or directory") && e.contains("git") && e.contains("running git") {
        return ProbeFailure::GitMissing;
    }
    if e.contains("authentication failed")
        || e.contains("could not read username")
        || e.contains("permission denied")
        || e.contains("access denied")
        || e.contains("repository not found")
        || e.contains("403")
        || e.contains("401")
    {
        return ProbeFailure::Denied;
    }
    if e.contains("could not resolve host")
        || e.contains("connection refused")
        || e.contains("connection timed out")
        || e.contains("network is unreachable")
        || e.contains("no such file or directory")
    {
        return ProbeFailure::Unreachable;
    }
    if e.contains("does not appear to be a git repository") || e.contains("not a git repository") {
        return ProbeFailure::NotARepository;
    }

    ProbeFailure::Unreachable
}

#[cfg(test)]
mod message_tests {
    use super::what_went_wrong;

    /// The real one: 18,526 characters of counters wrapped around four useful
    /// lines, sent to a screen that has to render it next to a step.
    #[test]
    fn progress_is_dropped_and_the_failure_is_kept() {
        let mut noise = String::from("remote: Enumerating objects: 1132, done.\n");
        for percent in 0..100 {
            noise.push_str(&format!(
                "remote: Counting objects: {percent}% (7/633)        \r"
            ));
            noise.push_str(&format!(
                "Receiving objects:  {percent}% (24/1132), 5.00 MiB\r"
            ));
        }
        noise.push_str(
            "error: RPC failed; curl 56 Recv failure: Connection reset by peer\n\
             error: 5484 bytes of body are still expected\n\
             fatal: early EOF\n\
             fatal: fetch-pack: invalid index-pack output\n",
        );

        let shown = what_went_wrong(&noise);

        assert!(shown.len() < 400, "still {} characters", shown.len());
        assert!(shown.contains("Connection reset by peer"));
        assert!(shown.contains("fatal: early EOF"));
        assert!(!shown.contains("Counting objects"));
        assert!(!shown.contains("Receiving objects"));
    }

    #[test]
    fn a_short_refusal_survives_intact() {
        let refused = "remote: Repository not found.\nfatal: repository not found";
        assert_eq!(what_went_wrong(refused), refused);
    }

    /// Nothing but progress, and it still failed. Saying nothing would be worse
    /// than saying something unhelpful.
    #[test]
    fn something_is_always_said() {
        let only_noise = "Receiving objects: 50% (1/2)\rReceiving objects: 99% (1/2)\r";
        assert!(!what_went_wrong(only_noise).is_empty());
    }
}

#[cfg(test)]
mod retry_tests {
    use super::is_transient;

    /// The failure that cost a real session: a dropped transfer, which is worth
    /// trying again.
    #[test]
    fn a_dropped_transfer_is_worth_retrying() {
        for message in [
            "error: RPC failed; curl 92 HTTP/2 stream 7 was not closed cleanly: CANCEL (err 8)\n             fatal: early EOF",
            "fetch-pack: unexpected disconnect while reading sideband packet",
            "fatal: the remote end hung up unexpectedly",
            "Connection reset by peer",
            "ssh: connect to host example.com port 22: Operation timed out",
        ] {
            assert!(is_transient(message), "should retry: {message}");
        }
    }

    /// A refusal says the same thing every time. Retrying it wastes a minute
    /// and tells the person nothing new.
    #[test]
    fn a_refusal_is_not() {
        for message in [
            "remote: Repository not found.",
            "fatal: Authentication failed for 'https://github.com/acme/backend.git/'",
            "error: pathspec 'nope' did not match any file(s) known to git",
            "fatal: destination path already exists and is not an empty directory",
        ] {
            assert!(!is_transient(message), "should not retry: {message}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    /// **Nothing on the machine may answer for a credential we were handed.**
    ///
    /// Git asks its credential helpers before it ever reaches `GIT_ASKPASS`,
    /// so a global `credential.helper` — osxkeychain, or a `store` file in
    /// somebody's home directory — answered first and the transfer went up
    /// under whoever configured it. That is the machine's identity, shared by
    /// every session on it, and a helper answering is the ordinary case so
    /// nothing logged it.
    ///
    /// Only with a credential: with none, the machine's own configuration is
    /// all there is, which is right for a local path or a host nobody has
    /// authorized.
    #[tokio::test]
    async fn a_handed_credential_is_the_only_one_git_may_use() {
        let bare = cred_env(None).await.unwrap();
        assert!(
            !bare.vars.iter().any(|(k, _)| k == "GIT_CONFIG_COUNT"),
            "with no credential the machine's own configuration is the answer"
        );

        let ours = cred_env(Some(Credential {
            username: "x-access-token".into(),
            secret: "ghs_example".into(),
        }))
        .await
        .unwrap();
        let by = |key: &str| {
            ours.vars
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
        };
        assert_eq!(by("GIT_CONFIG_COUNT").as_deref(), Some("1"));
        assert_eq!(by("GIT_CONFIG_KEY_0").as_deref(), Some("credential.helper"));
        assert_eq!(
            by("GIT_CONFIG_VALUE_0").as_deref(),
            Some(""),
            "an empty value is what resets the helper list"
        );
        assert!(by("GIT_ASKPASS").is_some(), "ours is still the one asked");
    }

    /// A base ref that has not moved since the mirror was made must not make
    /// everyone else's merges look like this session's work.
    ///
    /// `refs/heads/main` is written by the `clone --bare` and never again —
    /// fetches move `refs/remotes/origin/main`. Comparing against the bare name
    /// therefore starts the diff wherever main was on the day this machine
    /// first saw the repository, and hands the session every change that has
    /// landed since. That is a review sheet full of files the agent never
    /// touched, growing with the age of the mirror.
    #[tokio::test]
    async fn work_already_on_the_base_is_not_this_sessions() {
        let dest = tempfile::tempdir().unwrap();
        let git = GitRoot::new(dest.path());
        let at = dest.path();

        for args in [
            vec!["init", "-q", "--initial-branch=main"],
            vec!["config", "user.email", "a@b"],
            vec!["config", "user.name", "t"],
        ] {
            run(at, "git", &args).await.unwrap();
        }

        // Where main was when this machine first cloned.
        std::fs::write(at.join("README.md"), "start").unwrap();
        run(at, "git", &["add", "."]).await.unwrap();
        run(at, "git", &["commit", "-qm", "first"]).await.unwrap();
        let stale = run(at, "git", &["rev-parse", "HEAD"]).await.unwrap();

        // Somebody else's work, merged into main since.
        std::fs::write(at.join("theirs.md"), "not mine").unwrap();
        run(at, "git", &["add", "."]).await.unwrap();
        run(at, "git", &["commit", "-qm", "theirs"]).await.unwrap();
        let current = run(at, "git", &["rev-parse", "HEAD"]).await.unwrap();

        // The session's own branch, cut from main as it is now. Made before
        // main is moved back, so that moving it does not drag HEAD with it —
        // which is what a worktree on `agent/…` looks like on a real host.
        run(at, "git", &["checkout", "-q", "-b", "agent/mine"])
            .await
            .unwrap();

        // The mirror as it actually ends up: the bare name left behind at the
        // clone, the remote-tracking ref where fetches have moved it.
        run(at, "git", &["update-ref", "refs/heads/main", stale.trim()])
            .await
            .unwrap();
        run(
            at,
            "git",
            &["update-ref", "refs/remotes/origin/main", current.trim()],
        )
        .await
        .unwrap();

        // This session: cut from current main, one new file of its own.
        std::fs::write(at.join("mine.py"), "print('hi')\n").unwrap();

        let diff = git.diff(at, &Base::named("main")).await.unwrap();

        assert!(
            diff.contains("mine.py"),
            "the file this session added should be in the diff:\n{diff}"
        );
        assert!(
            !diff.contains("theirs.md"),
            "work already on the base is not this session's:\n{diff}"
        );

        // And the counts that sit beside it say the same thing.
        let summary = git
            .summary(at, "agent/mine", &Base::named("main"))
            .await
            .unwrap();
        assert_eq!(
            summary.commits,
            Some(0),
            "nothing is committed on this branch that the base does not have"
        );
    }

    #[tokio::test]
    async fn only_the_chosen_files_are_committed() {
        // Unticking a file in the review sheet has to actually leave it out —
        // including when something else already staged it, which an agent
        // often has.
        let dest = tempfile::tempdir().unwrap();
        let git = GitRoot::new(dest.path());
        run(dest.path(), "git", &["init", "-q"]).await.unwrap();
        run(dest.path(), "git", &["config", "user.email", "a@b"])
            .await
            .unwrap();
        run(dest.path(), "git", &["config", "user.name", "t"])
            .await
            .unwrap();

        std::fs::write(dest.path().join("wanted.txt"), "keep").unwrap();
        std::fs::write(dest.path().join("not-wanted.txt"), "drop").unwrap();
        // Already staged by somebody else, and still not wanted.
        run(dest.path(), "git", &["add", "not-wanted.txt"])
            .await
            .unwrap();

        git.commit(dest.path(), "only one", &["wanted.txt".to_string()], None)
            .await
            .unwrap();

        let inside = run(
            dest.path(),
            "git",
            &["show", "--name-only", "--format=", "HEAD"],
        )
        .await
        .unwrap();
        assert!(inside.contains("wanted.txt"), "{inside:?}");
        assert!(!inside.contains("not-wanted.txt"), "{inside:?}");
    }

    #[tokio::test]
    async fn work_can_be_pushed_back_to_where_it_came_from() {
        let (origin_dir, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();

        let Cut {
            path: dest, branch, ..
        } = git
            .add_worktree(&mirror, "agent/work", "main", "s_push")
            .await
            .unwrap();

        tokio::fs::write(dest.join("new.txt"), "from the agent\n")
            .await
            .unwrap();
        git.commit(&dest, "Add a file", &[], None).await.unwrap();
        git.push(&dest, &branch, &Base::named("main"), None)
            .await
            .unwrap();

        // the branch reached the origin, which is what makes ending a session
        // safe rather than destructive
        let branches = run(origin_dir.path(), "git", &["branch", "--list", &branch])
            .await
            .unwrap();
        assert!(branches.contains(&branch), "{branches:?}");

        let after = git
            .summary(&dest, &branch, &Base::named("main"))
            .await
            .unwrap();
        assert_eq!(after.uncommitted, 0);
        assert_eq!(after.ahead, 0, "nothing should be left behind");
        assert!(after.pushed);
    }

    /// The branch is cut at `t=0` from the first line of a prompt, which is
    /// the only thing anybody has said at that point. The agent's first turn
    /// is where the work gets a short name, and this is the branch catching up
    /// to it.
    #[tokio::test]
    async fn a_branch_moves_on_the_turn_the_work_is_named() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();

        let Cut {
            path: dest, branch, ..
        } = git
            .add_worktree(
                &mirror,
                "agent/okay-so-there-is-a-team-that-is-working-security",
                "main",
                "s_rename",
            )
            .await
            .unwrap();

        let base = Base::named("main");
        assert_eq!(
            git.branch_can_move(&dest, &branch, &base).await.unwrap(),
            None,
            "a local branch on its first commit is the case this exists for"
        );

        let moved = git
            .move_branch(&mirror, &dest, "agent/security-design-review")
            .await
            .unwrap();
        assert_eq!(moved, "agent/security-design-review");

        // What is on disk is the authority, so that is what is asked.
        let on = run(&dest, "git", &["symbolic-ref", "--short", "HEAD"])
            .await
            .unwrap();
        assert_eq!(on.trim(), "agent/security-design-review");

        // And the old name is gone rather than left behind as a copy.
        let left = git.branches_in_use(&mirror).await;
        assert!(!left.contains(&branch), "{branch} should not still be here");

        // The directory did not move. It is derived from the branch at
        // creation and an agent keys its conversation history by working
        // directory, so renaming it would cost the agent its memory of the
        // session — see `ft_core::workspace_name`.
        assert!(dest.ends_with("s_rename"), "{}", dest.display());
        assert!(dest.is_dir());
    }

    /// Two sessions named the same thing want the same branch, and only the
    /// first can have it. The same numbering `add_worktree_at` uses, because
    /// two schemes for one collision is two answers to "what is my branch
    /// called".
    #[tokio::test]
    async fn a_name_already_taken_is_numbered_rather_than_refused() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();

        // Somebody else is already on the name this session is about to want.
        git.add_worktree(&mirror, "agent/hello", "main", "s_first")
            .await
            .unwrap();

        let Cut { path: dest, .. } = git
            .add_worktree(&mirror, "agent/second-prompt", "main", "s_second")
            .await
            .unwrap();

        assert_eq!(
            git.move_branch(&mirror, &dest, "agent/hello")
                .await
                .unwrap(),
            "agent/hello-2"
        );

        // And a third, so the number really is being counted.
        let Cut { path: third, .. } = git
            .add_worktree(&mirror, "agent/third-prompt", "main", "s_third")
            .await
            .unwrap();
        assert_eq!(
            git.move_branch(&mirror, &third, "agent/hello")
                .await
                .unwrap(),
            "agent/hello-3"
        );
    }

    /// A pushed branch is in somebody's clone and possibly in a pull request.
    /// Moving the local one leaves the pushed name behind as a copy nothing
    /// updates.
    #[tokio::test]
    async fn a_pushed_branch_stays_where_it_was() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();

        let Cut {
            path: dest, branch, ..
        } = git
            .add_worktree(&mirror, "agent/work", "main", "s_pushed")
            .await
            .unwrap();
        let base = Base::named("main");

        tokio::fs::write(dest.join("new.txt"), "from the agent\n")
            .await
            .unwrap();
        git.commit(&dest, "Add a file", &[], None).await.unwrap();

        // Committed and not pushed is already a refusal: the branch has become
        // something somebody has worked on under a name.
        assert_eq!(
            git.branch_can_move(&dest, &branch, &base).await.unwrap(),
            Some("it has commits on it")
        );

        git.push(&dest, &branch, &base, None).await.unwrap();
        assert_eq!(
            git.branch_can_move(&dest, &branch, &base).await.unwrap(),
            Some("it has been pushed")
        );
    }

    /// Somebody checked something else out in here. Moving the current branch
    /// would move theirs; moving the recorded one would move a branch that is
    /// not checked out.
    #[tokio::test]
    async fn a_worktree_on_a_different_branch_stays_where_it_was() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();

        let Cut {
            path: dest, branch, ..
        } = git
            .add_worktree(&mirror, "agent/work", "main", "s_switched")
            .await
            .unwrap();

        run(&dest, "git", &["checkout", "-q", "-b", "scratch"])
            .await
            .unwrap();

        assert_eq!(
            git.branch_can_move(&dest, &branch, &Base::named("main"))
                .await
                .unwrap(),
            Some("the worktree is on a different branch")
        );
    }

    /// A repository with no commits in it. The branch ref was deleted on
    /// purpose, so `git branch -m` has nothing to rename and fails — HEAD is
    /// pointed at the new name instead, and the first commit creates it.
    #[tokio::test]
    async fn an_unborn_branch_moves_too() {
        let (_origin, remote) = empty_origin_on_branch("main").await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/fresh", None, None)
            .await
            .unwrap();

        let Cut {
            path: dest,
            branch,
            unborn,
        } = git
            .add_worktree(
                &mirror,
                "agent/first-thing-anybody-said",
                "main",
                "s_unborn",
            )
            .await
            .unwrap();
        assert!(unborn, "a repository with no commits has no trunk");

        let base = Base {
            name: "main".into(),
            unborn: true,
        };
        assert_eq!(
            git.branch_can_move(&dest, &branch, &base).await.unwrap(),
            None
        );

        let moved = git
            .move_branch(&mirror, &dest, "agent/seed-the-repository")
            .await
            .unwrap();
        assert_eq!(moved, "agent/seed-the-repository");

        let on = run(&dest, "git", &["symbolic-ref", "--short", "HEAD"])
            .await
            .unwrap();
        assert_eq!(on.trim(), "agent/seed-the-repository");

        // Still unborn, which is the whole point: the first commit on it is a
        // root commit and the first push is what creates the trunk.
        tokio::fs::write(dest.join("README.md"), "# new\n")
            .await
            .unwrap();
        git.commit(&dest, "First", &[], None).await.unwrap();
        let on = run(&dest, "git", &["rev-parse", "--abbrev-ref", "HEAD"])
            .await
            .unwrap();
        assert_eq!(on.trim(), "agent/seed-the-repository");
    }

    #[tokio::test]
    async fn a_fresh_mirror_has_something_to_branch_from() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());

        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();

        // The very first session branches from this, so it has to exist before
        // anyone has fetched a second time.
        run(&mirror, "git", &["rev-parse", "--verify", "origin/main"])
            .await
            .expect("a fresh mirror should have remote-tracking refs");
    }

    #[tokio::test]
    async fn fetching_works_while_a_session_holds_a_branch() {
        let (origin_dir, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();

        // One session is live and holding its branch checked out.
        git.add_worktree(&mirror, "agent/busy", "main", "s_busy")
            .await
            .unwrap();

        // Someone pushes, and a second session starts. Fetching must not refuse
        // just because the first session exists.
        tokio::fs::write(origin_dir.path().join("more.txt"), "more\n")
            .await
            .unwrap();
        run(origin_dir.path(), "git", &["add", "."]).await.unwrap();
        run(origin_dir.path(), "git", &["commit", "-m", "more"])
            .await
            .unwrap();

        git.ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .expect("a live worktree must not block fetching");

        git.add_worktree(&mirror, "agent/next", "main", "s_next")
            .await
            .expect("a second session should still start");
    }

    #[tokio::test]
    async fn a_warm_mirror_actually_picks_up_new_commits() {
        let (origin_dir, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());

        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();
        let before = run(&mirror, "git", &["rev-parse", "origin/main"])
            .await
            .unwrap();

        // someone pushes
        let origin_path = origin_dir.path();
        tokio::fs::write(origin_path.join("second.txt"), "more\n")
            .await
            .unwrap();
        run(origin_path, "git", &["add", "."]).await.unwrap();
        run(origin_path, "git", &["commit", "-m", "second"])
            .await
            .unwrap();

        let (mirror, cloned) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();
        assert!(!cloned, "the second call should fetch, not clone");

        let after = run(&mirror, "git", &["rev-parse", "origin/main"])
            .await
            .unwrap();
        assert_ne!(
            before, after,
            "a mirror that never moves means every session branches from stale work"
        );
    }

    #[test]
    fn both_of_gits_ways_of_saying_taken_are_recognised() {
        assert!(name_is_taken(
            "fatal: a branch named 'agent/x' already exists"
        ));
        assert!(name_is_taken(
            "fatal: 'agent/x' is already used by worktree at '/tmp/other'"
        ));
        // Anything else is a real failure and must not be retried away.
        assert!(!name_is_taken("fatal: invalid reference: nonsense"));
    }

    #[tokio::test]
    async fn a_live_worktree_holding_the_branch_does_not_fail_the_next_session() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();

        // The first session is still running, so its worktree still holds the
        // branch — which is a different refusal from "the branch exists".
        let Cut { branch: first, .. } = git
            .add_worktree(&mirror, "agent/hello", "main", "s_first")
            .await
            .unwrap();
        assert_eq!(first, "agent/hello");

        let Cut { branch: second, .. } = git
            .add_worktree(&mirror, "agent/hello", "main", "s_second")
            .await
            .unwrap();
        assert_eq!(second, "agent/hello-2", "the second one takes a number");
    }

    #[tokio::test]
    async fn probing_reads_the_real_default_branch() {
        let (_origin, remote) = origin_on_branch("trunk").await;
        let dir = TempDir::new().unwrap();
        let git = GitRoot::new(dir.path());

        let info = git.probe(&remote, None).await.unwrap();
        assert_eq!(info.default_branch, "trunk", "assuming main is the bug");
        assert!(!info.empty);
        assert_eq!(info.branches, vec!["trunk"], "sessions pick from these");
    }

    #[tokio::test]
    async fn probing_something_that_is_not_a_repository_says_which_it_is() {
        let dir = TempDir::new().unwrap();
        let git = GitRoot::new(dir.path());

        let failure = git.probe("/definitely/not/a/repo", None).await.unwrap_err();
        assert_eq!(failure, ProbeFailure::NotARepository);
    }

    #[tokio::test]
    async fn probing_a_host_that_does_not_exist_does_not_hang() {
        let dir = TempDir::new().unwrap();
        let git = GitRoot::new(dir.path());

        // No credential and no terminal, so git must fail rather than sit
        // waiting for a password nobody can type.
        let failure = git
            .probe("https://firetower.invalid/acme/backend.git", None)
            .await
            .unwrap_err();
        assert_eq!(failure, ProbeFailure::Unreachable);
    }

    #[tokio::test]
    async fn an_empty_repository_is_reported_as_empty_not_broken() {
        let dir = TempDir::new().unwrap();
        let bare = dir.path().join("empty.git");
        tokio::process::Command::new("git")
            .args([
                "init",
                "--bare",
                "--initial-branch=main",
                bare.to_str().unwrap(),
            ])
            .output()
            .await
            .unwrap();

        let git = GitRoot::new(dir.path());
        let info = git.probe(bare.to_str().unwrap(), None).await.unwrap();
        assert!(
            info.empty,
            "a repository with no commits has nothing to branch from"
        );
    }

    #[test]
    fn a_private_repository_reads_as_denied_not_missing() {
        // Hosts hide private repositories behind "not found" so that names
        // can't be enumerated. Telling someone to check access is the more
        // useful of the two readings.
        assert_eq!(
            classify("remote: Repository not found."),
            ProbeFailure::Denied
        );
        assert_eq!(
            classify("fatal: Authentication failed for 'https://x/'"),
            ProbeFailure::Denied
        );
        assert_eq!(
            classify("ssh: Could not resolve hostname nope"),
            ProbeFailure::Unreachable
        );
    }

    /// A real repository with one commit on `main`, to clone from.
    pub(super) async fn origin() -> (TempDir, String) {
        origin_on_branch("main").await
    }

    async fn origin_on_branch(branch: &str) -> (TempDir, String) {
        let dir = TempDir::new().unwrap();
        let path = dir.path().to_path_buf();

        run(
            &path,
            "git",
            &["init", &format!("--initial-branch={branch}"), "."],
        )
        .await
        .unwrap();
        run(
            &path,
            "git",
            &["config", "user.email", "test@firetower.dev"],
        )
        .await
        .unwrap();
        run(&path, "git", &["config", "user.name", "Test"])
            .await
            .unwrap();
        tokio::fs::write(path.join("README.md"), "# fixture\n")
            .await
            .unwrap();
        run(&path, "git", &["add", "."]).await.unwrap();
        run(&path, "git", &["commit", "-m", "first"]).await.unwrap();

        let remote = path.to_str().unwrap().to_string();
        (dir, remote)
    }

    /// A remote nobody has pushed to: made, named, and holding nothing.
    ///
    /// `--bare`, because a push to a non-bare repository's checked-out branch
    /// is refused — and the trunk these tests create is exactly that push.
    pub(super) async fn empty_origin_on_branch(branch: &str) -> (TempDir, String) {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("origin.git");
        run(
            dir.path(),
            "git",
            &[
                "init",
                "--bare",
                &format!("--initial-branch={branch}"),
                path.to_str().unwrap(),
            ],
        )
        .await
        .unwrap();
        let remote = path.to_str().unwrap().to_string();
        (dir, remote)
    }

    #[tokio::test]
    async fn the_first_session_clones_and_the_next_one_fetches() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());

        let (path, cloned) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();
        assert!(cloned, "a cold mirror has to clone");
        assert!(path.join("HEAD").exists());

        let (again, cloned) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();
        assert!(!cloned, "a warm mirror fetches instead");
        assert_eq!(path, again);
    }

    #[tokio::test]
    async fn a_slug_becomes_a_readable_directory() {
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let path = git.mirror_path("acme/backend");
        assert_eq!(path.file_name().unwrap(), "acme-backend.git");
    }

    #[tokio::test]
    async fn a_worktree_is_cut_on_its_own_branch() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());

        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();
        let Cut {
            path: tree,
            branch: branch_used,
            ..
        } = git
            .add_worktree(&mirror, "agent/fix-retries", "main", "s_test")
            .await
            .unwrap();
        assert_eq!(branch_used, "agent/fix-retries");

        assert!(
            tree.join("README.md").exists(),
            "the worktree has the repo in it"
        );

        let branch = run(&tree, "git", &["rev-parse", "--abbrev-ref", "HEAD"])
            .await
            .unwrap();
        assert_eq!(branch.trim(), "agent/fix-retries");
    }

    /// The four variables git reads *ahead of* `user.name` and `user.email`,
    /// unset for as long as this is held and put back when it is dropped.
    ///
    /// A Firetower session exports all four into every process it starts, so
    /// an agent running this suite has an ambient identity on it — and git's
    /// environment outranks the `-c user.name=` that `commit` puts on the
    /// command line. A test that names an author and reads it back is then
    /// really reading the session owner's name, which is why #345 passed in CI
    /// and failed for every agent that ran it.
    ///
    /// This is process-global and `cargo test` runs the binary's tests in
    /// parallel, so the window is worth being sure about rather than sorry.
    /// Nothing else in the crate reads these four, and the suite passes both
    /// with them set and with them unset — so no test's result turns on them:
    /// every fixture that commits names an identity in the repository's own
    /// config, or on the command line. A mutex would serialise nothing worth
    /// serialising, the tests sharing the window being exactly the ones that
    /// never touch this guard.
    struct NoAmbientIdentity([(&'static str, Option<String>); 4]);

    impl NoAmbientIdentity {
        fn new() -> Self {
            Self(
                [
                    "GIT_AUTHOR_NAME",
                    "GIT_AUTHOR_EMAIL",
                    "GIT_COMMITTER_NAME",
                    "GIT_COMMITTER_EMAIL",
                ]
                .map(|name| {
                    let held = std::env::var(name).ok();
                    std::env::remove_var(name);
                    (name, held)
                }),
            )
        }
    }

    impl Drop for NoAmbientIdentity {
        fn drop(&mut self) {
            for (name, held) in &self.0 {
                match held {
                    Some(value) => std::env::set_var(name, value),
                    None => std::env::remove_var(name),
                }
            }
        }
    }

    /// A container has no `user.email` anywhere, and git refuses to commit
    /// rather than guessing one — "Author identity unknown". So the identity
    /// travels with the commit, and this is what proves it arrives.
    #[tokio::test]
    async fn a_commit_is_authored_by_whoever_was_named() {
        // Nothing ambient may answer for the author. The gitconfig guard below
        // only covers the files; a session names its owner in the environment,
        // which git reads first of all.
        let _identity = NoAmbientIdentity::new();

        let dest = tempfile::tempdir().unwrap();
        let git = GitRoot::new(dest.path());
        run(dest.path(), "git", &["init", "-q"]).await.unwrap();

        // Deliberately different from anything this machine has configured, so
        // a pass cannot come from the developer's own global gitconfig.
        let author = ft_proto::Author {
            name: "Someone Else".to_string(),
            email: "1234+someone@users.noreply.github.com".to_string(),
        };

        std::fs::write(dest.path().join("a.txt"), "x").unwrap();
        git.commit(dest.path(), "a change", &[], Some(&author))
            .await
            .unwrap();

        let who = run(dest.path(), "git", &["log", "-1", "--format=%an <%ae>"])
            .await
            .unwrap();
        assert_eq!(
            who.trim(),
            "Someone Else <1234+someone@users.noreply.github.com>"
        );
    }

    /// Nothing named, and it still has to commit: the fallback is what stops a
    /// worker with no identity refusing every commit anybody asks it for.
    #[tokio::test]
    async fn a_commit_with_nobody_named_still_happens() {
        let dest = tempfile::tempdir().unwrap();
        let git = GitRoot::new(dest.path());
        run(dest.path(), "git", &["init", "-q"]).await.unwrap();

        // No user.name or user.email here, and none inherited: this is the
        // container's situation, reproduced.
        std::fs::write(dest.path().join("a.txt"), "x").unwrap();
        git.commit(dest.path(), "a change", &[], None)
            .await
            .expect("a commit must not fail for want of a name");

        let who = run(dest.path(), "git", &["log", "-1", "--format=%an"])
            .await
            .unwrap();
        assert!(!who.trim().is_empty(), "somebody has to be on it");
    }

    /// The signal the interface needs to stop offering a pull request for a
    /// branch that holds nothing: measured against the base, whatever the
    /// push state, unlike `ahead`.
    #[tokio::test]
    async fn a_branch_reports_whether_it_carries_anything() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();

        let Cut {
            path: tree, branch, ..
        } = git
            .add_worktree(&mirror, "agent/empty", "main", "s_empty")
            .await
            .unwrap();

        // Cut and left alone: identical to the base.
        let fresh = git
            .summary(&tree, &branch, &Base::named("main"))
            .await
            .unwrap();
        assert_eq!(
            fresh.commits,
            Some(0),
            "an untouched branch carries nothing"
        );
        assert_eq!(fresh.uncommitted, 0);

        // A file, and then a commit holding it.
        tokio::fs::write(tree.join("new.txt"), "x").await.unwrap();
        let dirty = git
            .summary(&tree, &branch, &Base::named("main"))
            .await
            .unwrap();
        assert_eq!(dirty.uncommitted, 1);
        assert_eq!(dirty.commits, Some(0), "uncommitted is not yet a commit");

        git.commit(&tree, "add a file", &[], None).await.unwrap();
        let done = git
            .summary(&tree, &branch, &Base::named("main"))
            .await
            .unwrap();
        assert_eq!(done.commits, Some(1), "now there is something to open");
    }

    /// A directory in the way used to end the session. It is numbered instead,
    /// and the caller is told where the checkout actually went.
    #[tokio::test]
    async fn an_occupied_directory_is_worked_around_rather_than_fatal() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();

        // Something unrelated is already sitting where the checkout would go.
        let taken = git.worktree_path("s_blocked");
        tokio::fs::create_dir_all(&taken).await.unwrap();
        tokio::fs::write(taken.join("in-the-way.txt"), "x")
            .await
            .unwrap();

        let Cut { path, branch, .. } = git
            .add_worktree(&mirror, "agent/blocked", "main", "s_blocked")
            .await
            .expect("an occupied directory must not fail the session");

        assert_ne!(path, taken, "it must not check out over what was there");
        assert!(path.join(".git").exists(), "{path:?} is not a checkout");
        assert!(
            taken.join("in-the-way.txt").exists(),
            "what was already there must survive"
        );
        // Nothing was contending for the name, so it kept the clean one.
        assert_eq!(branch, "agent/blocked");
    }

    /// The branch is numbered by asking git what it holds, not by reading the
    /// wording of the error it returns when it refuses.
    #[tokio::test]
    async fn a_taken_branch_is_numbered_without_reading_gits_prose() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();

        let taken = git.branches_in_use(&mirror).await;
        assert!(
            taken.contains("main"),
            "the mirror's own branches have to count as taken: {taken:?}"
        );

        let Cut { branch: first, .. } = git
            .add_worktree(&mirror, "agent/same", "main", "s_a")
            .await
            .unwrap();
        let Cut { branch: second, .. } = git
            .add_worktree(&mirror, "agent/same", "main", "s_b")
            .await
            .unwrap();

        assert_eq!(first, "agent/same");
        assert_eq!(second, "agent/same-2");
        assert!(git.branches_in_use(&mirror).await.contains("agent/same-2"));
    }

    #[tokio::test]
    async fn two_sessions_get_independent_worktrees() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();

        let Cut { path: a, .. } = git
            .add_worktree(&mirror, "agent/one", "main", "s_one")
            .await
            .unwrap();
        let Cut { path: b, .. } = git
            .add_worktree(&mirror, "agent/two", "main", "s_two")
            .await
            .unwrap();

        assert_ne!(a, b);
        tokio::fs::write(a.join("only-in-a.txt"), "x")
            .await
            .unwrap();
        assert!(
            !b.join("only-in-a.txt").exists(),
            "worktrees must not share a checkout"
        );
    }

    #[tokio::test]
    async fn a_second_session_on_the_same_prompt_gets_a_numbered_branch() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();

        let Cut { branch: first, .. } = git
            .add_worktree(&mirror, "agent/retries", "main", "s_one")
            .await
            .unwrap();
        let Cut { branch: second, .. } = git
            .add_worktree(&mirror, "agent/retries", "main", "s_two")
            .await
            .unwrap();

        assert_eq!(
            first, "agent/retries",
            "the first session keeps the clean name"
        );
        assert_eq!(second, "agent/retries-2");
    }

    #[tokio::test]
    async fn removing_a_worktree_is_safe_to_repeat() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();
        git.add_worktree(&mirror, "agent/gone", "main", "s_gone")
            .await
            .unwrap();

        git.remove_worktree(&mirror, "s_gone").await.unwrap();
        assert!(!git.worktree_path("s_gone").exists());
        // destroying a session twice shouldn't be an error
        git.remove_worktree(&mirror, "s_gone").await.unwrap();
    }

    #[tokio::test]
    async fn a_failing_git_command_says_why() {
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let err = git
            .ensure_mirror("/definitely/not/a/repo", "acme/nope", None, None)
            .await
            .unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains("cloning"), "{msg}");
    }

    #[tokio::test]
    async fn diff_reports_work_in_progress() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();
        let Cut { path: tree, .. } = git
            .add_worktree(&mirror, "agent/edit", "main", "s_diff")
            .await
            .unwrap();

        assert_eq!(
            git.diff(&tree, &Base::named("main")).await.unwrap(),
            "",
            "nothing changed yet"
        );

        tokio::fs::write(tree.join("README.md"), "# fixture\nedited\n")
            .await
            .unwrap();
        let diff = git.diff(&tree, &Base::named("main")).await.unwrap();
        assert!(diff.contains("+edited"), "{diff}");
    }

    #[tokio::test]
    async fn a_commit_leaves_the_branch_diff_and_empties_the_working_tree_diff() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();
        let Cut { path: tree, .. } = git
            .add_worktree(&mirror, "agent/commit", "main", "s_since")
            .await
            .unwrap();

        tokio::fs::write(tree.join("NOTES.md"), "written by the agent\n")
            .await
            .unwrap();
        for since in [ft_core::DiffSince::Base, ft_core::DiffSince::Head] {
            let diff = git
                .diff_since(&tree, &Base::named("main"), since)
                .await
                .unwrap();
            assert!(diff.contains("+written by the agent"), "{since:?}: {diff}");
        }

        run(&tree, "git", &["add", "NOTES.md"]).await.unwrap();
        run(
            &tree,
            "git",
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@x",
                "commit",
                "-qm",
                "notes",
            ],
        )
        .await
        .unwrap();

        let branch = git
            .diff_since(&tree, &Base::named("main"), ft_core::DiffSince::Base)
            .await
            .unwrap();
        assert!(branch.contains("+written by the agent"), "{branch}");
        let pending = git
            .diff_since(&tree, &Base::named("main"), ft_core::DiffSince::Head)
            .await
            .unwrap();
        assert_eq!(pending, "", "committed, so nothing is pending");
    }

    #[tokio::test]
    async fn a_file_the_agent_created_shows_up_in_the_diff() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();
        let Cut { path: tree, .. } = git
            .add_worktree(&mirror, "agent/new-file", "main", "s_new")
            .await
            .unwrap();

        // Untracked, which is what every file an agent writes starts out as.
        tokio::fs::write(tree.join("NOTES.md"), "written by the agent\n")
            .await
            .unwrap();

        let diff = git.diff(&tree, &Base::named("main")).await.unwrap();
        assert!(
            diff.contains("NOTES.md"),
            "a new file must not be invisible"
        );
        assert!(diff.contains("+written by the agent"), "{diff}");
    }

    /// The shape that had the sheet listing fifty files twice each: work that
    /// was committed on the branch and then edited again.
    #[tokio::test]
    async fn a_file_committed_then_edited_again_is_mentioned_once() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();
        let Cut { path: tree, .. } = git
            .add_worktree(&mirror, "agent/twice", "main", "s_twice")
            .await
            .unwrap();

        tokio::fs::write(tree.join("README.md"), "# fixture\ncommitted\n")
            .await
            .unwrap();
        run(&tree, "git", &["add", "README.md"]).await.unwrap();
        run(&tree, "git", &["commit", "-m", "first"]).await.unwrap();

        // Then edited again, without committing.
        tokio::fs::write(
            tree.join("README.md"),
            "# fixture\ncommitted\nand then more\n",
        )
        .await
        .unwrap();

        let diff = git.diff(&tree, &Base::named("main")).await.unwrap();
        let files = ft_core::split_diff(&diff, usize::MAX);
        let readme: Vec<_> = files.iter().filter(|f| f.path == "README.md").collect();

        assert_eq!(files.len(), 1, "one file changed, one entry: {diff}");
        assert_eq!(readme.len(), 1, "README.md listed more than once: {diff}");
        assert!(
            diff.contains("+committed"),
            "the committed work is in it: {diff}"
        );
        assert!(
            diff.contains("+and then more"),
            "the uncommitted work is in it: {diff}"
        );
    }

    /// The shape that could not be committed at all: an agent adds a poster and
    /// a video, and the review sheet offers them as `a/x b/x` because a binary
    /// file has no `+++` line to read the name from. Ticking them and pressing
    /// commit met "pathspec did not match any files".
    ///
    /// The whole round trip, because the unit test on `split_diff` cannot see
    /// the part that actually failed — git rejecting the path it was handed.
    #[tokio::test]
    async fn a_binary_file_commits_under_the_path_the_sheet_shows() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();
        let Cut { path: tree, .. } = git
            .add_worktree(&mirror, "agent/media", "main", "s_media")
            .await
            .unwrap();

        // A byte git will not print, which is all it takes to be binary. The
        // names carry a space and an accent too — both of them arrive escaped
        // or tab-terminated, and both were the same kind of unusable pathspec.
        tokio::fs::create_dir_all(tree.join("public/demo"))
            .await
            .unwrap();
        for name in [
            "public/demo/demo-0.9.avif",
            "public/demo/demo clip.mp4",
            "public/demo/démo.webm",
        ] {
            tokio::fs::write(tree.join(name), [0x00, 0x01, 0xff, 0x00])
                .await
                .unwrap();
        }

        let diff = git.diff(&tree, &Base::named("main")).await.unwrap();
        let files = ft_core::split_diff(&diff, usize::MAX);
        let mut paths: Vec<String> = files.iter().map(|f| f.path.clone()).collect();
        paths.sort();
        assert_eq!(
            paths,
            [
                "public/demo/demo clip.mp4",
                "public/demo/demo-0.9.avif",
                "public/demo/démo.webm",
            ],
            "the sheet names the files as they are on disk: {diff}"
        );

        // Exactly what the review sheet sends back.
        let said = git
            .commit(&tree, "add the demo media", &paths, None)
            .await
            .expect("a file the sheet listed can be committed");
        assert!(said.contains('3'), "all three went in: {said}");

        // `-z`, so the accented name is compared as itself rather than as the
        // escapes git prints when it has to quote.
        let tracked = run(&tree, "git", &["ls-files", "-z"]).await.unwrap();
        let tracked: Vec<&str> = tracked.split('\0').filter(|p| !p.is_empty()).collect();
        for name in &paths {
            assert!(
                tracked.contains(&name.as_str()),
                "{name} is not in the commit: {tracked:?}"
            );
        }
    }

    /// The bytes below are what git actually printed, read off `od -c` against
    /// a repository with a rename and a binary file in it — not a guess at the
    /// format. `-z` is the point: every name arrives as itself.
    #[test]
    fn numstat_reads_counts_renames_and_binaries() {
        // `-\t-\tb.bin\0` — a binary file has no line counts.
        // `1\t0\t\0a.txt\0renamed.txt\0` — a rename leaves the path field
        // empty and follows it with the name before and the name after.
        let out = "-\t-\tb.bin\0\
                   4\t2\tsrc/main.rs\0\
                   1\t0\t\0a.txt\0renamed.txt\0";
        let counts = super::numstat(out);

        assert_eq!(counts.get("src/main.rs"), Some(&(4, 2)));
        // Keyed on the name the file has now, which is what `--name-status`
        // and the patch both call it.
        assert_eq!(counts.get("renamed.txt"), Some(&(1, 0)));
        assert!(!counts.contains_key("a.txt"));
        // Not a number, so not a count — the sheet draws nothing for these.
        assert_eq!(counts.get("b.bin"), Some(&(0, 0)));
    }

    #[test]
    fn name_status_reads_the_letter_and_the_name_it_ends_up_with() {
        let out = "M\0b.bin\0A\0new.rs\0R057\0a.txt\0renamed.txt\0D\0gone.rs\0";
        assert_eq!(
            super::name_status(out),
            vec![
                ("b.bin".to_string(), 'M'),
                ("new.rs".to_string(), 'A'),
                ("renamed.txt".to_string(), 'R'),
                // A deleted file is named by what it was called, there being
                // nothing else to call it.
                ("gone.rs".to_string(), 'D'),
            ]
        );
    }

    #[test]
    fn a_truncated_listing_stops_rather_than_inventing_a_file() {
        // A record cut in half by a short read must not become a file with an
        // empty name that the sheet would then offer to commit.
        // A status with no name after it is not a file.
        assert!(super::name_status("A\0").is_empty());
        // A rename missing the name it ended up with, likewise.
        assert!(super::name_status("R100\0only-one-name\0").is_empty());
        assert!(super::numstat("1\t2\t\0only-one-name\0").is_empty());
        // And what is whole before the cut still comes through.
        assert_eq!(
            super::name_status("M\0kept.rs\0A\0"),
            vec![("kept.rs".to_string(), 'M')]
        );
    }

    /// The two ways of asking must agree about what changed.
    ///
    /// `changed_since` is a different pair of git commands from `diff_since`,
    /// so nothing but a test run against a real repository says they see the
    /// same files — and the file tree believes the cheap one.
    #[tokio::test]
    async fn names_only_sees_what_the_whole_diff_sees() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();
        let Cut { path: tree, .. } = git
            .add_worktree(&mirror, "agent/names", "main", "s_names")
            .await
            .unwrap();

        // One of each shape the two commands read differently: a file that was
        // on the base and is renamed, a file created and committed here, a
        // binary, and a file left untracked.
        run(&tree, "git", &["mv", "README.md", "docs.md"])
            .await
            .unwrap();
        tokio::fs::write(tree.join("added.rs"), "fn main() {}\n")
            .await
            .unwrap();
        tokio::fs::write(tree.join("logo.bin"), [0u8, 1, 2, 3])
            .await
            .unwrap();
        run(&tree, "git", &["add", "added.rs", "logo.bin"])
            .await
            .unwrap();
        run(&tree, "git", &["commit", "-m", "added"]).await.unwrap();
        tokio::fs::write(tree.join("untracked.txt"), "one\ntwo\n")
            .await
            .unwrap();

        let whole = ft_core::split_diff(
            &git.diff_since(&tree, &Base::named("main"), ft_core::DiffSince::Base)
                .await
                .unwrap(),
            usize::MAX,
        );
        let names = git
            .changed_since(&tree, &Base::named("main"), ft_core::DiffSince::Base)
            .await
            .unwrap();

        let sorted = |mut v: Vec<String>| {
            v.sort();
            v
        };
        assert_eq!(
            sorted(names.iter().map(|f| f.path.clone()).collect()),
            sorted(whole.iter().map(|f| f.path.clone()).collect()),
            "names-only: {names:#?}\nwhole: {whole:#?}"
        );

        // And they agree about which are new, which is the one bit the tree
        // draws — and the bit the cheap answer cannot read out of a patch.
        for file in &names {
            let same = whole.iter().find(|f| f.path == file.path).unwrap();
            assert_eq!(
                file.fresh, same.fresh,
                "{} is new in one answer and not the other",
                file.path
            );
            assert!(file.patch.is_empty(), "names-only carries no patch");
            assert!(!file.truncated, "nothing was cut; nothing was asked for");
        }

        let named = |path: &str| names.iter().find(|f| f.path == path).unwrap();
        // A rename is the file under the name it now has, and not new: it was
        // on the base, under another name.
        assert!(!named("docs.md").fresh);
        assert!(named("added.rs").fresh);
        assert!(named("logo.bin").fresh);
        // Untracked files are in neither git listing, so they are found the
        // same way the whole diff finds them, and counted by reading them.
        assert!(named("untracked.txt").fresh);
        assert_eq!(named("untracked.txt").added, 2);
    }
}

/// A repository nobody has pushed to.
///
/// Every one of these used to be refused at the moment somebody connected it,
/// and the refusal was right about the mechanics — `git worktree add -b x <dir>
/// main` answers `fatal: invalid reference: main` — and wrong about what to do
/// with them. A repository you have just made is the one you most want to put
/// an agent on.
#[cfg(test)]
mod unborn_tests {
    use super::tests::{empty_origin_on_branch, origin};
    use super::*;
    use tempfile::TempDir;

    /// The cut itself: a branch with no parent, and nothing of ours left behind
    /// in the mirror to have made it with.
    #[tokio::test]
    async fn a_repository_with_no_commits_is_still_cut_from() {
        let (_origin, remote) = empty_origin_on_branch("main").await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/fresh", None, None)
            .await
            .unwrap();

        let cut = git
            .add_worktree(&mirror, "agent/first", "main", "s_fresh")
            .await
            .unwrap();

        assert!(cut.unborn, "there was no trunk to cut from");
        assert_eq!(
            cut.branch, "agent/first",
            "and it got the name it asked for"
        );

        // Unborn in git's own terms: HEAD names a branch that does not exist.
        let head = run(&cut.path, "git", &["symbolic-ref", "HEAD"])
            .await
            .unwrap();
        assert_eq!(head.trim(), "refs/heads/agent/first");
        assert!(
            run(&cut.path, "git", &["rev-parse", "--verify", "HEAD"])
                .await
                .is_err(),
            "a branch with no commits has no HEAD to resolve"
        );

        // The commit that scaffolded this is unreachable, and no ref anywhere
        // points at it. An `Initial commit` of ours in somebody else's history
        // is the thing this whole approach exists to avoid.
        let refs = run(
            &mirror,
            "git",
            &["--git-dir", mirror.to_str().unwrap(), "for-each-ref"],
        )
        .await
        .unwrap();
        assert!(
            refs.trim().is_empty(),
            "no refs, scaffolding included: {refs}"
        );
    }

    /// What the agent commits is the repository's first commit, not its second.
    #[tokio::test]
    async fn the_first_commit_has_no_parent() {
        let (_origin, remote) = empty_origin_on_branch("main").await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/fresh", None, None)
            .await
            .unwrap();
        let cut = git
            .add_worktree(&mirror, "agent/first", "main", "s_fresh")
            .await
            .unwrap();

        tokio::fs::write(cut.path.join("README.md"), "# fresh\n")
            .await
            .unwrap();
        git.commit(&cut.path, "the first one", &[], None)
            .await
            .unwrap();

        let parents = run(&cut.path, "git", &["log", "--format=%P"])
            .await
            .unwrap();
        assert_eq!(
            parents.trim(),
            "",
            "the first commit on an unborn branch is a root commit"
        );
    }

    /// The numbers, which had no base to be counted against and so came out as
    /// zero — and zero is what a finished session looks like.
    #[tokio::test]
    async fn work_with_no_base_is_counted_from_nothing() {
        let (_origin, remote) = empty_origin_on_branch("main").await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/fresh", None, None)
            .await
            .unwrap();
        let cut = git
            .add_worktree(&mirror, "agent/first", "main", "s_fresh")
            .await
            .unwrap();
        let base = Base {
            name: "main".into(),
            unborn: cut.unborn,
        };

        let fresh = git.summary(&cut.path, &cut.branch, &base).await.unwrap();
        assert_eq!(fresh.commits, Some(0), "nothing committed yet");
        assert_eq!(fresh.ahead, 0);
        assert!(!fresh.pushed);
        assert!(fresh.unborn, "and whoever draws this has to know why");

        tokio::fs::write(cut.path.join("README.md"), "# fresh\n")
            .await
            .unwrap();
        let dirty = git.summary(&cut.path, &cut.branch, &base).await.unwrap();
        assert_eq!(dirty.uncommitted, 1, "an untracked file is still unsaved");

        git.commit(&cut.path, "the first one", &[], None)
            .await
            .unwrap();
        let done = git.summary(&cut.path, &cut.branch, &base).await.unwrap();
        assert_eq!(done.commits, Some(1), "one commit the trunk does not have");
        assert_eq!(done.ahead, 1, "and nothing holds it but this workspace");
    }

    /// The review sheet. Against nothing, every line is an addition.
    #[tokio::test]
    async fn a_diff_with_no_base_reads_as_all_additions() {
        let (_origin, remote) = empty_origin_on_branch("main").await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/fresh", None, None)
            .await
            .unwrap();
        let cut = git
            .add_worktree(&mirror, "agent/first", "main", "s_fresh")
            .await
            .unwrap();
        let base = Base {
            name: "main".into(),
            unborn: cut.unborn,
        };

        // Before the first commit there is no HEAD to hold anything back, and
        // `git diff HEAD` answers `fatal: ambiguous argument` rather than a
        // diff. The file is untracked, so the untracked pass is what finds it.
        tokio::fs::write(cut.path.join("README.md"), "# fresh\n")
            .await
            .unwrap();
        let since_head = git
            .diff_since(&cut.path, &base, ft_core::DiffSince::Head)
            .await
            .unwrap();
        assert!(since_head.contains("README.md"), "{since_head}");

        git.commit(&cut.path, "the first one", &[], None)
            .await
            .unwrap();

        let diff = git.diff(&cut.path, &base).await.unwrap();
        assert!(diff.contains("README.md"), "{diff}");
        assert!(diff.contains("+# fresh"), "{diff}");

        let files = git
            .changed_since(&cut.path, &base, ft_core::DiffSince::Base)
            .await
            .unwrap();
        assert_eq!(files.len(), 1, "{files:?}");
        assert_eq!(files[0].path, "README.md");
        assert!(files[0].fresh, "a file the base never had is a new file");
    }

    /// Pushing is what creates the trunk, because nothing else can: a pull
    /// request needs a branch to go into and this repository has none.
    #[tokio::test]
    async fn pushing_an_unborn_branch_creates_the_trunk() {
        let (origin, remote) = empty_origin_on_branch("main").await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/fresh", None, None)
            .await
            .unwrap();
        let cut = git
            .add_worktree(&mirror, "agent/first", "main", "s_fresh")
            .await
            .unwrap();
        let base = Base {
            name: "main".into(),
            unborn: cut.unborn,
        };

        tokio::fs::write(cut.path.join("README.md"), "# fresh\n")
            .await
            .unwrap();
        git.commit(&cut.path, "the first one", &[], None)
            .await
            .unwrap();

        let said = git.push(&cut.path, &cut.branch, &base, None).await.unwrap();
        assert!(said.contains("created main"), "{said}");

        let bare = origin.path().join("origin.git");
        let refs = run(
            &bare,
            "git",
            &[
                "--git-dir",
                bare.to_str().unwrap(),
                "for-each-ref",
                "--format=%(refname)",
            ],
        )
        .await
        .unwrap();
        assert!(
            refs.contains("refs/heads/main"),
            "the trunk now exists: {refs}"
        );
        assert!(refs.contains("refs/heads/agent/first"), "{refs}");

        // And from here it is an ordinary repository: the trunk resolves, so
        // the branch is measured against it rather than against nothing.
        let after = git.summary(&cut.path, &cut.branch, &base).await.unwrap();
        assert!(after.pushed);
        assert!(
            !after.unborn,
            "the trunk exists now, so this is an ordinary branch with a base"
        );
        assert_eq!(
            after.commits,
            Some(0),
            "the trunk has the work, so there is nothing to review against it"
        );
    }

    /// The guard.
    ///
    /// "This ref does not resolve" is also what a branch deleted upstream and a
    /// mistyped base look like, and reading those as a root would report the
    /// whole repository as the work of one session. Only a repository with no
    /// refs at all gets that reading; every other base still fails by name.
    #[tokio::test]
    async fn a_base_that_is_merely_missing_still_fails() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();

        let refused = git
            .add_worktree(&mirror, "agent/typo", "develop", "s_typo")
            .await
            .unwrap_err();
        let said = format!("{refused:#}");
        assert!(said.contains("develop"), "it says which base: {said}");
    }

    /// The same guard, one layer up: a diff against a base that is not here is
    /// an error rather than a comparison with nothing.
    #[tokio::test]
    async fn a_diff_against_a_missing_base_is_not_a_diff_against_nothing() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let git = GitRoot::new(home.path());
        let (mirror, _) = git
            .ensure_mirror(&remote, "acme/backend", None, None)
            .await
            .unwrap();
        let cut = git
            .add_worktree(&mirror, "agent/work", "main", "s_work")
            .await
            .unwrap();
        assert!(!cut.unborn, "this repository has a trunk");

        tokio::fs::write(cut.path.join("new.txt"), "x")
            .await
            .unwrap();
        git.commit(&cut.path, "a change", &[], None).await.unwrap();

        // As far as this mirror is concerned `develop` is a name and nothing
        // else, and a comparison against it cannot be made.
        let missing = Base::named("develop");
        assert!(
            git.diff(&cut.path, &missing).await.is_err(),
            "a base that is not here is a failure, not every file in the repository"
        );
    }
}
