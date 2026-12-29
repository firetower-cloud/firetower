//! **The stanza that keeps `firetower-worker` buildable on macOS is still
//! there.**
//!
//! `[profile.release.build-override] strip = "none"` in the workspace
//! `Cargo.toml` is what stops Cargo applying `[profile.release] strip = true`
//! to host build artifacts — among them the proc-macro `.dylib`s rustc has to
//! `dlopen`. Through 1.97 the Apple strip path can leave one of those with a
//! 4-byte-aligned LINKEDIT string pool, and the dyld on macOS 27 refuses to
//! load it. The comment above the stanza has the arithmetic and the toolchain
//! version it may be deleted at.
//!
//! **Why this test exists.** The `worker` job in `.github/workflows/release.yml`
//! is the only thing that builds that binary for an Apple target, and it runs
//! only when a release is cut. So both macOS legs failed on 26 jobs across 13
//! releases before anybody noticed, and four of those releases shipped with no
//! worker tarball for any platform. What protected the stanza afterwards was
//! prose. Delete it and nothing goes red until the next release, by which time
//! no customer can install a Mac worker.
//!
//! **What this does and does not prove.** It proves the stanza is present, on
//! every pull request that touches `Cargo.toml`, for free and on Linux —
//! `backend-ci.yml` already runs the workspace suite on that path. It proves
//! nothing about whether the stanza still *works*: that needs a real Apple
//! build, which is `.github/workflows/worker-build.yml`, dispatchable and
//! scheduled so it does not cost a macOS runner on every pull request.
//!
//! Parsed structurally rather than with a `contains`, so a mention in a
//! comment or a stanza whose key somebody changed cannot satisfy it. A TOML
//! parser would be better still and is not worth a workspace dependency for
//! fifteen lines.

const WORKSPACE_MANIFEST: &str = include_str!("../../../Cargo.toml");

/// The section and the key it has to carry.
const SECTION: &str = "[profile.release.build-override]";
const KEY: &str = "strip";
const VALUE: &str = "\"none\"";

/// The one condition under which this may be deleted, so the failure says it
/// rather than making somebody go and find it.
const WHEN_IT_MAY_GO: &str = "rust-toolchain.toml pinning 1.98 or later — \
                              1.97.1 still writes a mis-aligned pool and \
                              1.98.1 is the first clean one";

#[test]
fn the_worker_still_builds_on_macos_because_host_artifacts_are_not_stripped() {
    let mut lines = WORKSPACE_MANIFEST
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'));

    assert!(
        lines.any(|line| line == SECTION),
        "`{SECTION}` is gone from the workspace Cargo.toml. Without it \
         `[profile.release] strip = true` is inherited by host build \
         artifacts, and stripping a proc-macro .dylib on this toolchain \
         produces one macOS 27 refuses to dlopen — which failed both macOS \
         legs of the release worker job 26 times across 13 releases. It may \
         go with {WHEN_IT_MAY_GO}."
    );

    // The first thing after the header, because a key under the *next*
    // section is not under this one.
    let set = lines.next().unwrap_or_default();
    let (key, value) = set.split_once('=').unwrap_or((set, ""));
    assert_eq!(
        (key.trim(), value.trim()),
        (KEY, VALUE),
        "`{SECTION}` is still there but does not set `{KEY} = {VALUE}` — it \
         says `{set}`. Anything else leaves host artifacts stripped, which is \
         the state that broke the macOS worker. It may go with \
         {WHEN_IT_MAY_GO}."
    );
}
