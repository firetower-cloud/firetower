//! The interface, inside the binary.
//!
//! The application is compiled in here rather than shipped beside the binary.
//! That is what makes a deployment one image and one port: the browser talks to
//! the same origin it loaded the page from, so there is no CORS to configure,
//! no API address baked in at build time, and no second process to keep
//! running and to upgrade in step.
//!
//! **The application** is `desktop/dist` — the renderer, built for the web by
//! Vite. It takes `/`. It is a hash router (`desktop/src/shims/next-navigation.ts`,
//! which also folds bare-path `pushState` writes into the hash), so every route
//! it has lives after a `#` and the browser never sends one. The server owes it
//! exactly two things: its shell at `/`, and the files of its own bundle.
//!
//! **Three old addresses are redirected, and nothing else is.** There used to
//! be a second bundle here: the administration site, a `next build` export
//! from `web/`, whose last three pages were `/login`, `/setup` and `/account`.
//! The renderer carries all three subjects now and the site is deleted, but
//! those addresses are bookmarked, and written into mail and chat nobody can
//! edit, so each is sent to where its subject lives. See [`moved`].
//!
//! **No single-page fallback, deliberately.** It would be the obvious thing to
//! add and it is wrong here: a catch-all would swallow unknown `/api/…` paths,
//! preview routing and artifact routing. A hash router does not need one —
//! there is no path to recover, because there was never a path. The
//! specification's end state is a path router with a catch-all. That is the
//! one follow-up left from deleting the administration site, it is not done
//! here, and when it lands the three redirects become the renderer's own
//! routes.
//!
//! **When the interface was never built**, the embedded folder is empty and
//! every path says so in a sentence naming what to run, rather than 404ing and
//! leaving someone to guess whether the server is broken or a build step was
//! skipped.

use axum::{
    body::Body,
    extract::Request,
    http::{header, HeaderValue, StatusCode, Uri},
    response::{IntoResponse, Response},
    Json,
};
use rust_embed::RustEmbed;
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

/// The application. Empty until `cd desktop && pnpm build`; `just build` fills it.
///
/// The folder is created by `build.rs` rather than committed with something in
/// it, precisely so that this compiles either way — a contributor changing Rust
/// should not have to build a front end first. The tests below are written to
/// that: each one that reads a file out of the bundle skips when it is absent.
#[derive(RustEmbed)]
#[folder = "$CARGO_MANIFEST_DIR/../../desktop/dist"]
struct Renderer;

/// What a page served from here may load, and from where.
///
/// **Derived from the policy the desktop shell already ships**
/// (`desktop/src-tauri/tauri.conf.json`, `app.security.csp`, which
/// `desktop/src/shell-csp.test.ts` asserts) rather than invented, because that
/// string is the one proven against this application in a shipped build. Two
/// things are dropped from it: `ipc:` and `http://ipc.localhost`, which are
/// Tauri's own transport and address nothing over HTTP.
///
/// **This is a production-only failure class, and it has bitten this project
/// before.** `shell-csp.test.ts` exists because of it: Tauri injects its policy
/// only into documents it serves itself, so `pnpm dev` carries none, and
/// `img-src` was once too narrow — a release drew a placeholder for every
/// artifact tile while development drew the picture. Nothing errors. A
/// directive that is too narrow is simply a feature that does not work for
/// everybody except the person who wrote it. So every allowance below is
/// either carried across from that string or measured against the bundle as
/// built, and the bundle was driven in a browser against a non-dev server with
/// the violation reporter wired up before this was committed.
///
/// What each is load-bearing for:
///
/// - `img-src … http: https:` — the incident above. A thumbnail is an `<img>`
///   against whichever control plane the artifact lives on.
/// - `img-src … data: blob:` — a screenshot pasted into the composer, and a
///   picture read through the API with a bearer token.
/// - `connect-src … http: https: ws: wss:` — the API and the event stream.
///   Same-origin now that the control plane serves the page, but
///   multi-installation switching is still in the product and still reaches
///   another Firetower.
/// - `frame-src 'self' http: https:` — `PreviewTab` and `ArtifactTab` both
///   embed an `<iframe>`, and a preview and an artifact are each a whole
///   hostname of their own. Narrowing this would empty both tabs. Neither is
///   reachable on a fresh install with no worker, so neither was driven here;
///   carrying the shipped string across verbatim is what keeps that surface's
///   constraints exactly as they are today.
/// - `style-src 'unsafe-inline'` — React writes `style` attributes and xterm
///   injects a stylesheet. Not optional.
///
/// `fonts.googleapis.com` and `fonts.gstatic.com` are carried across and appear
/// to be referenced by nothing: the application ships its own woff2 and a grep
/// of the built bundle and of its source finds neither host. They are kept
/// anyway, deliberately. Removing an allowance is the direction that fails
/// invisibly in a release, which is the whole subject of this comment, and the
/// saving is two font hosts. They are the first thing to drop for somebody who
/// can watch a real deployment afterwards.
///
/// **`eval` stays blocked, and that was measured rather than assumed.** Driving
/// the bundle turned up one violation and only one, on every page:
/// `script-src blocked eval`, from a zero-argument `Function()` inside a lazy
/// `get value` getter in the vendor chunk — a feature probe. Nothing is thrown,
/// every page renders with live data, signing in works, and a `POST` issued
/// from a page under this policy comes back 200. It is also not a regression:
/// the shell ships `default-src 'self'` with no `script-src` either, which
/// blocks `eval` in exactly the same way, so the renderer has run against this
/// in every release. `'unsafe-eval'` would buy nothing and is in neither policy.
///
/// **`script-src 'self' 'wasm-unsafe-eval'`, and the second word is the whole
/// change.** On-device dictation runs TinyASR's WebAssembly engine, and a page
/// under `default-src 'self'` alone refuses to compile any WebAssembly at all —
/// measured, not assumed: the browser says `Refused to compile or instantiate
/// WebAssembly module because 'unsafe-eval' is not an allowed source`.
/// `'wasm-unsafe-eval'` is the narrow key for exactly that door: it lets a module
/// from this origin compile, and it does **not** allow `eval`, `new Function`,
/// inline script or a script from anywhere else, which `'unsafe-eval'` would.
/// The shell ships the same directive. Scripts are otherwise still `'self'`
/// only — the same arrangement the shell ships, and the same thing
/// `shell-csp.test.ts`'s "does not let anything execute from off the machine"
/// is about. **Nothing served from here may run inline script.** The
/// administration site could not run without it — its static export hydrated
/// from inline `<script>` blocks with no usable nonce — and had a second
/// policy that allowed it. That policy went with the site, and
/// `nothing_may_run_inline_script` keeps it gone.
const POLICY: &str = "default-src 'self'; \
script-src 'self' 'wasm-unsafe-eval'; \
style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; \
font-src 'self' https://fonts.gstatic.com; \
img-src 'self' data: blob: http: https:; \
connect-src 'self' http: https: ws: wss:; \
frame-src 'self' http: https:; \
frame-ancestors 'none'; \
base-uri 'self'; \
object-src 'none'";

/// Whether anything was built into this binary at all.
fn built() -> bool {
    Renderer::iter().next().is_some()
}

/// Whether this name is a content-hashed filename, and so safe to pin forever.
///
/// **Read from where Vite actually writes a hash into a filename**, which is
/// the whole of the rule and is not guessable from the extension: Vite writes
/// `assets/<name>-<hash>.<ext>` and nothing else is hashed — `index.html` names
/// those files, and `public/` is copied through verbatim under its own names
/// (`voice-worklet.js` and the two tab icons today).
///
/// **The prefix is Vite's and nothing else's.** While the administration site
/// was served beside the renderer there were two trees and, for a while, one
/// rule — and the surviving prefix was Next's `_next/static/`, so every file in
/// the renderer's bundle, which is all of its JavaScript, came back `no-cache`
/// and revalidated on every single load. Nothing errors when that happens. It
/// is only slower, forever. `the_cache_rule_holds_with_no_bundle_on_disk`
/// keeps that prefix answering false.
///
/// The shell must keep coming out false, because a pinned shell makes an
/// upgrade invisible until somebody clears their cache. That holds structurally
/// rather than by a second check: the hashed tree contains no `.html` file at
/// all, and `nothing_marks_a_shell_immutable` asserts it over whatever is
/// embedded.
fn hashed(name: &str) -> bool {
    name.starts_with("assets/")
}

fn load(name: &str) -> Option<Asset> {
    let file = Renderer::get(name)?;
    Some(describe(name, file.data.into_owned()))
}

/// The headers a file of this name gets, whatever its bytes turn out to be.
///
/// Split out of [`load`] so that every step from a filename to a
/// `Cache-Control` can be read back with no bundle on disk. That is not a
/// tidiness: `backend-ci` is the only job that runs `cargo test --workspace`
/// and it builds no front end, so a test that has to find a real hashed file to
/// assert anything asserts nothing there — which is the one place it would
/// ever catch somebody. See `the_cache_rule_holds_with_no_bundle_on_disk`.
fn describe(name: &str, body: Vec<u8>) -> Asset {
    Asset {
        content_type: mime_guess::from_path(name)
            .first_or_octet_stream()
            .to_string(),
        immutable: hashed(name),
        body,
    }
}

/// Everything the API did not claim.
pub async fn serve(request: Request) -> Response {
    let path = request.uri().path();

    // An unknown API path is a mistake by something that speaks JSON, and
    // answering it with a page of HTML turns a clear 404 into a parse error in
    // whatever asked.
    if path.starts_with("/api/") {
        return hardened(
            (
                StatusCode::NOT_FOUND,
                Json(crate::api::ApiError::new(
                    crate::api::ErrorCode::NotFound,
                    "no such endpoint",
                )),
            )
                .into_response(),
        );
    }

    // Ahead of the build check: where an old address goes does not depend on
    // what was built, and a binary without the interface still sends it to `/`,
    // which then says why there is nothing there.
    if let Some(to) = moved(path) {
        return hardened((StatusCode::SEE_OTHER, [(header::LOCATION, to)]).into_response());
    }

    if let Some(sentence) = unbuilt(built()) {
        return hardened(
            (
                StatusCode::NOT_FOUND,
                [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
                sentence,
            )
                .into_response(),
        );
    }

    match resolve(request.uri()) {
        Some(file) => file.into_response(),
        // A sentence rather than a blank page, so a mistyped address in a
        // browser says where to go instead. There is no page to send: a hash
        // router cannot be asked for a path it does not have, so the renderer
        // ships no not-found page of its own. 200 would be a lie to anything
        // crawling it.
        None => hardened(
            (
                StatusCode::NOT_FOUND,
                [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
                "Nothing here. Firetower is at /.\n",
            )
                .into_response(),
        ),
    }
}

/// Where an address of the deleted administration site lives now, if this is
/// one.
///
/// `/login` and `/setup` go to `/`, where `Gate` asks whatever is outstanding —
/// signing in, replacing a temporary password, naming the organisation — in the
/// order the server needs it. `/account` goes to the renderer's own Account
/// page, `/#/account`, which holds what the site's did: the password form and
/// the email address.
///
/// **303, not a permanent redirect.** A browser keeps a 301 or a 308 for as
/// long as it likes and asks nothing next time, and the path-router follow-up
/// in the module doc is exactly the change that would want these paths back as
/// routes: a browser that had cached a permanent redirect would keep bouncing
/// to `/` after it shipped, and nothing the server said could stop it. Neither
/// 302 nor 303 is cached unless the response says so. 303 over 302 because it
/// says what this is — not this page moved, but a different resource to be
/// fetched with a GET, whatever method arrived.
///
/// **Exact paths, and only these three.** Not a prefix, not a trailing slash,
/// not a case-insensitive match. The site was a flat export without trailing
/// slashes, so `/login/` was a 404 when it existed and nobody can have saved it;
/// and every pattern wider than the three names is a path the follow-up router
/// would have to take back from here. Anything else under the old site —
/// `/organization/…`, deleted before the site was — stays the 404 it already
/// was. The query string is dropped with the rest of the old address: the
/// renderer reads none of it.
fn moved(path: &str) -> Option<&'static str> {
    match path {
        "/login" | "/setup" => Some("/"),
        "/account" => Some("/#/account"),
        _ => None,
    }
}

/// The sentence to say instead of serving anything, or `None` when the
/// application is here.
///
/// Taking what it found rather than asking means both branches can be read back
/// by a test on a machine that has built nothing, which is every machine
/// running `backend-ci`.
fn unbuilt(renderer: bool) -> Option<&'static str> {
    (!renderer).then_some(
        "This Firetower was built without the interface. Run `just build`, or \
         `cd desktop && pnpm build` and rebuild the server, or use the development server \
         on :5273.\n",
    )
}

/// A short fingerprint of the interface this binary carries.
///
/// **A version number cannot tell two builds apart, and that is what this is
/// for.** `CARGO_PKG_VERSION` names the last release, so every image built
/// from `main` between two releases reports the same one — the `edge` tag is
/// rebuilt on every push and calls itself whatever the previous release was
/// called. A deployment that pulled a new image and a deployment that failed
/// to therefore show the same *Version* on the deployment screen, and the
/// question that screen exists to answer ("is what I deployed actually
/// running?") cannot be answered there.
///
/// Taken from the embedded filenames rather than from git, because git is not
/// present where the answer is needed: `.dockerignore` keeps `.git` out of the
/// build context, so a SHA read at compile time would be blank in exactly the
/// image whose identity is in doubt. Vite writes a content hash into the
/// filenames it emits — which is the same property [`hashed`] relies on to pin
/// them forever — so the set of names changes whenever the interface does, and
/// is available wherever the bundle is.
///
/// Names only, not bodies: the names already carry the hashes, and hashing a
/// few hundred short strings costs nothing beside re-reading several megabytes.
/// Sorted, because `RustEmbed`'s iteration order is not promised to be stable.
///
/// `None` when nothing was built, which is every `cargo test` run and every
/// `cargo run` without a prior `just build`. There is no interface to
/// fingerprint there, and a constant standing in for one would be a lie told
/// on the screen that is meant to settle this.
pub fn interface_build() -> Option<&'static str> {
    static BUILD: OnceLock<Option<String>> = OnceLock::new();
    BUILD
        .get_or_init(|| fingerprint(Renderer::iter()))
        .as_deref()
}

/// The digest itself, over whatever names it is handed.
///
/// Separate from [`interface_build`] so that it can be driven with names: the
/// bundle is absent under `cargo test` — which is the point of [`unbuilt`] — so
/// a test calling the public function could only ever observe the `None`
/// branch, and the properties worth holding are all in this one.
fn fingerprint<'a>(names: impl Iterator<Item = std::borrow::Cow<'a, str>>) -> Option<String> {
    let mut names: Vec<_> = names.collect();
    if names.is_empty() {
        return None;
    }
    // `RustEmbed`'s iteration order is not promised, and two orderings of one
    // interface must not read as two interfaces.
    names.sort_unstable();

    let mut digest = Sha256::new();
    for name in names {
        digest.update(name.as_bytes());
        // A separator, so two different splits of the same concatenated text
        // cannot collide: `ab` + `c` and `a` + `bc` are different sets of
        // files and have to hash differently.
        digest.update([0]);
    }
    // Six bytes of it, as hex. Long enough that two interfaces will not
    // collide, short enough to read off a screen and compare.
    Some(
        digest.finalize()[..6]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    )
}

/// A file from the bundle, and the headers that go with it.
struct Asset {
    body: Vec<u8>,
    content_type: String,
    /// Hashed filenames never change contents; everything else must be
    /// re-checked or an upgrade is invisible until someone clears their cache.
    immutable: bool,
}

/// The headers every response from this module carries, whatever it is.
///
/// Stamped in one place, on the way out, rather than at each of the points
/// that build a response here — the same argument as checking `..` once in
/// [`resolve`]. A header set that has to be remembered per branch is one that
/// will be missing from the branch added next, and "which responses carry a
/// frame rule" is not a question anybody should have to answer by reading.
///
/// **Framing is the one that is genuinely new.** A Tauri window cannot be put
/// in somebody else's page; a web page can, and the page being served is the
/// one with the controls that invite a person and change their role. A
/// clickjacked administrator is the concrete risk, so the frame rule is said
/// twice: `frame-ancestors` for browsers that read the policy, and
/// `X-Frame-Options` for the older ones that only read the header. Neither
/// touches artifacts or previews — those are answered by `preview_first` and
/// `artifact::serve`, before anything reaches this module, and they are
/// embedded *by* the application rather than embedding it.
///
/// **`nosniff` matters here specifically.** [`describe`] falls back to
/// `application/octet-stream` for a name whose type it cannot guess, and a
/// browser left to sniff may conclude something else entirely — which turns an
/// unrecognised file in the bundle into whatever the sniffer decides it is.
///
/// `Referrer-Policy: same-origin` because an address here can carry a session
/// or workspace id in its path, and nothing in the bundle needs a referrer to
/// arrive at another origin. Not `no-referrer`: same-origin requests keep
/// theirs, which costs nothing and leaves ordinary navigation legible in a log.
fn hardened(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(POLICY),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    response
}

impl IntoResponse for Asset {
    fn into_response(self) -> Response {
        let cache = if self.immutable {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };

        let response = Response::builder()
            .header(
                header::CONTENT_TYPE,
                HeaderValue::from_str(&self.content_type)
                    .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream")),
            )
            .header(header::CACHE_CONTROL, HeaderValue::from_static(cache))
            .body(Body::from(self.body))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());

        hardened(response)
    }
}

/// Find what to send for a path.
///
/// `/` is the application's shell. Any other path is the file of exactly that
/// name in the application's bundle, or nothing — no `.html` added, no
/// directory index, because a hash router has no pages to find that way.
///
/// The application's claim is read from its bundle rather than written down
/// here as `/assets/` and `/`, and that is deliberate. `desktop/public/` is
/// copied through to the root of the bundle under its own names, so a prefix
/// list silently 404s whatever is put there: `/voice-worklet.js` is in it
/// today, fetched by `ui/voice/capture.ts` through `addModule`, and the failure
/// would be dictation not working with nothing in the log to connect it to a
/// caching rule in a Rust file.
fn resolve(uri: &Uri) -> Option<Asset> {
    let path = uri.path().trim_start_matches('/');

    // A path that climbs out of the bundle is not a mistake anyone makes by
    // accident. rust-embed would not find anything anyway, since it holds a
    // flat map rather than a filesystem, but refusing here means that stays
    // true if it is ever backed by one.
    if path.split('/').any(|segment| segment == "..") {
        return None;
    }

    // `/` is the one path that is empty after trimming. Spelled out rather
    // than left to the lookup below: an empty name is not in the bundle, so
    // without this the root would 404.
    if path.is_empty() {
        return load("index.html");
    }

    load(path)
}

#[cfg(test)]
mod tests {
    //! Most of these run against whatever is embedded, so each one that reads a
    //! file out of the bundle skips when it is absent — [`built`] is the guard.
    //!
    //! That is not padding. `backend-ci` builds no front end before `cargo test
    //! --workspace`, and a checkout being changed for a Rust reason usually has
    //! not built it either; asserting regardless would fail for a reason that
    //! has nothing to do with the code under test, every time, for everybody.
    //! The ones with nothing to read out of a bundle — the redirects, the
    //! traversal guard, the cache rule, the policy and the sentence — assert
    //! unconditionally.
    use super::*;

    fn resolve_path(path: &str) -> Option<Asset> {
        resolve(&path.parse::<Uri>().unwrap())
    }

    /// A name from the bundle that the rule calls content-hashed.
    ///
    /// Taken from the bundle instead of written out, because a hash is not
    /// something a test can know — it is this build's and nothing else's, and a
    /// name spelled out here would be a test that passed once.
    fn a_hashed_file() -> Option<String> {
        Renderer::iter()
            .find(|name| hashed(name) && name.ends_with(".js"))
            .map(|name| name.into_owned())
    }

    #[test]
    fn the_root_is_the_applications_shell() {
        if !built() {
            return;
        }
        let asset = resolve_path("/").expect("desktop/dist/index.html");
        assert!(asset.content_type.starts_with("text/html"));
        assert!(!asset.immutable, "the shell must be re-checked every load");
        assert_eq!(
            asset.body,
            Renderer::get("index.html").unwrap().data.into_owned(),
            "the root is the application's shell"
        );
    }

    #[test]
    fn a_hashed_application_asset_is_pinned() {
        if !built() {
            return;
        }
        let name = a_hashed_file().expect("Vite writes assets/<name>-<hash>.js");
        assert!(
            load(&name).unwrap().immutable,
            "{name} is content-hashed and must come back immutable"
        );
        // Through `resolve`, not only through `load`: a rule that is right in
        // isolation and unreachable through routing is still the slow build.
        assert!(
            resolve_path(&format!("/{name}")).unwrap().immutable,
            "/{name} must reach the application's bundle"
        );
    }

    #[test]
    fn the_shell_is_not_pinned() {
        if built() {
            assert!(!load("index.html").unwrap().immutable);
        }
    }

    /// The general form of the one above, over everything embedded rather than
    /// over the names this test could think of. An upgrade nobody sees until
    /// they clear their cache is the worst outcome in this file, and it would
    /// arrive as one `.html` file landing inside the hashed tree.
    #[test]
    fn nothing_marks_a_shell_immutable() {
        for name in Renderer::iter() {
            if name.ends_with(".html") {
                assert!(
                    !hashed(&name),
                    "this would pin {name}, and a pinned shell hides an upgrade"
                );
            }
        }
    }

    /// Nothing an unhashed file is served with may be pinned either — the
    /// renderer copies `desktop/public/` through to the root of its bundle
    /// under unchanged names, and `voice-worklet.js` is fetched by that name.
    #[test]
    fn a_passthrough_file_is_not_pinned() {
        if !built() {
            return;
        }
        let asset = resolve_path("/voice-worklet.js").expect("copied from desktop/public");
        assert!(
            !asset.immutable,
            "its name carries no hash, so a new one would never be fetched"
        );
    }

    /// The tab's glyph, under both of the names the shell gives it.
    ///
    /// `favicon.svg` is the one every current browser takes; `favicon.ico` is
    /// the fallback for those that refuse an SVG, and a browser asks for that
    /// name on its own as well, without being told. Both ship in
    /// `desktop/public`. The `.ico` used to be the administration site's — Next
    /// emitted it — and the shell went on naming it there, so deleting the
    /// site without moving it would have left the fallback a 404 that nothing
    /// on the developer's own machine would ever show.
    #[test]
    fn the_tab_icon_is_served_under_both_of_its_names() {
        if !built() {
            return;
        }
        let svg = resolve_path("/favicon.svg").expect("the application ships its icon");
        assert!(
            svg.content_type.contains("svg"),
            "served as {}",
            svg.content_type
        );
        let ico = resolve_path("/favicon.ico").expect("and its fallback, from desktop/public");
        assert!(
            ico.content_type.contains("icon"),
            "served as {}",
            ico.content_type
        );
    }

    /// **And neither is pinned forever.**
    ///
    /// Both names are stable — that is the whole point of them, since the
    /// browser asks for `/favicon.ico` without being told to and the shell
    /// names `/favicon.svg` literally. A stable name carrying `immutable` is a
    /// mark that can never be changed again for anybody who has loaded the page
    /// once, which is the mirror of the bug the caching rule already guards:
    /// hashed names may be pinned precisely *because* changing the file changes
    /// the name, and these two cannot.
    #[test]
    fn the_tab_icon_is_never_pinned() {
        for name in ["favicon.svg", "favicon.ico"] {
            assert!(!hashed(name), "{name} must be allowed to change");
        }
    }

    #[test]
    fn a_path_nobody_built_is_not_served() {
        assert!(resolve_path("/sessions/01J8ZXQ2K3M4N5P6R7S8T9V0W1").is_none());
        assert!(
            resolve_path("/nonsense").is_none(),
            "the bundle does not carry it, and nothing falls back to the shell"
        );
    }

    #[test]
    fn nothing_climbs_out_of_the_bundle() {
        assert!(resolve_path("/../../etc/passwd").is_none());
        assert!(resolve_path("/assets/../../../etc/passwd").is_none());
        // Percent-encoded, which `Uri::path` does not decode — so this is not
        // the `..` guard firing, it is there being no file by that literal
        // name. Asserted anyway: the pair of them is what a scanner sends, and
        // a later change that starts decoding the path has to keep both
        // answers.
        assert!(resolve_path("/assets/..%2f..%2fetc/passwd").is_none());
    }

    /// What the fingerprint is for, stated as the thing that must not happen.
    ///
    /// The defect it answers: an `edge` image built from `main` reports the
    /// previous release's version, so a deployment that pulled it and one that
    /// did not show the same *Version* on the deployment screen. Two different
    /// interfaces must therefore produce two different strings, and one
    /// interface must produce one — whatever order it arrives in.
    mod the_interface_fingerprint {
        use super::super::{built, fingerprint, interface_build};
        use std::borrow::Cow;

        fn of(names: &[&'static str]) -> Option<String> {
            fingerprint(names.iter().map(|name| Cow::Borrowed(*name)))
        }

        /// The assertion a constant would fail. A changed asset name is a
        /// changed interface, which is every rebuild.
        #[test]
        fn two_interfaces_do_not_share_a_fingerprint() {
            assert_ne!(
                of(&["assets/index-a1b2c3.js", "index.html"]),
                of(&["assets/index-d4e5f6.js", "index.html"]),
            );
        }

        /// And one interface is one answer, however it was iterated.
        /// `RustEmbed` promises no order, so an unsorted digest would have
        /// reported a fresh build on a rebuild of identical files.
        #[test]
        fn one_interface_reads_the_same_in_any_order() {
            assert_eq!(of(&["a.js", "b.js", "c.js"]), of(&["c.js", "a.js", "b.js"]),);
        }

        /// The separator earns itself here. Concatenated with nothing between
        /// them, these two different sets of files are the same bytes.
        #[test]
        fn a_differently_split_set_of_names_is_a_different_interface() {
            assert_ne!(of(&["ab", "c"]), of(&["a", "bc"]));
        }

        /// Six bytes, as hex, so it can be read off a screen and compared.
        #[test]
        fn it_is_twelve_hexadecimal_characters() {
            let id = of(&["index.html"]).expect("names were given");
            assert_eq!(id.len(), 12);
            assert!(id.chars().all(|c| c.is_ascii_hexdigit()), "{id}");
        }

        /// **No bundle is no answer**, rather than a constant standing in for
        /// one. A binary built without the interface has nothing to identify,
        /// and the screen this feeds is the one somebody reads to settle what
        /// is deployed — a stable string there would be the lie it exists to
        /// catch. This is the state `unbuilt` already explains in prose.
        #[test]
        fn nothing_built_is_no_fingerprint() {
            assert_eq!(of(&[]), None);
        }

        /// The public function agrees with the bundle it actually has, on
        /// whichever machine this runs: none under `backend-ci`, possibly one
        /// on a laptop that has run `just build`.
        #[test]
        fn the_binary_claims_a_build_exactly_when_it_carries_one() {
            assert_eq!(interface_build().is_some(), built());
        }
    }

    /// **The cache rule, as a rule.** This is the one that has to work on the
    /// branch.
    ///
    /// Every test above that reads a name out of the embed returns early on
    /// `backend-ci`, which runs `cargo test --workspace` and builds no front
    /// end — so they are the developer-machine check and nothing more.
    /// Measured, not assumed: with the bundles absent, re-applying the
    /// `_next/static/` regression to the renderer's rule once passed every
    /// bundle-reading test. The guard written to stop the specification's
    /// silent trap returning was blind in the only place it would ever catch
    /// anybody.
    ///
    /// So the decision is tested where it actually lives. It is a pure
    /// predicate over a filename; these filenames are invented, and the shapes
    /// they are invented in are the shapes Vite really writes.
    #[test]
    fn the_cache_rule_holds_with_no_bundle_on_disk() {
        #[rustfmt::skip]
        let cases = [
            // Vite's content-hashed output, which is the whole of what may be
            // pinned.
            ("assets/index-ZZ5k_kTa.js",            true),
            ("assets/index-CUoiwNfh.css",           true),
            ("assets/xterm-DudyGoOt.js",            true),
            ("assets/archivo-BEIDiHaE.woff2",       true),
            // The shell, and `public/` copied through under its own names.
            // Neither carries a hash, so pinning either strands a browser on a
            // version it can never be told about.
            ("index.html",                          false),
            ("voice-worklet.js",                    false),
            ("favicon.svg",                         false),
            ("favicon.ico",                         false),
            // Next's prefix, from when the administration site was served here
            // too. It means nothing in Vite's tree, and it is the entry that
            // fails first if the rule ever drifts back to it.
            ("_next/static/chunks/main-abc123.js",  false),

            // The prefix is a prefix, not a substring. `starts_with` quietly
            // widened to `contains` would pin a file somebody put inside a
            // directory that merely shares the name.
            ("public/assets/index-ZZ5k_kTa.js",     false),

            // Nothing is not something.
            ("",                                    false),
        ];

        for (name, immutable) in cases {
            assert_eq!(
                hashed(name),
                immutable,
                "{name:?} is wrong: it should{} be pinned",
                if immutable { "" } else { " not" }
            );
        }
    }

    /// And that the decision reaches a header, which is the half of the chain
    /// the predicate above cannot see.
    ///
    /// Through `describe`, so this needs no bundle either — `immutable: false`
    /// written straight into `load` would be the same defect arriving one line
    /// further down, and on `backend-ci` nothing else would notice.
    #[test]
    fn a_name_reaches_its_cache_header_with_no_bundle_on_disk() {
        let cache = |name: &str| {
            describe(name, Vec::new())
                .into_response()
                .headers()
                .get(header::CACHE_CONTROL)
                .expect("every asset says how long it keeps")
                .to_str()
                .unwrap()
                .to_string()
        };

        assert_eq!(
            cache("assets/index-ZZ5k_kTa.js"),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(cache("index.html"), "no-cache");

        // The type comes off the name as well, which is what makes the shell a
        // page rather than a download.
        assert!(describe("index.html", Vec::new())
            .content_type
            .starts_with("text/html"));
    }

    /// The sources a directive names, or nothing if it has no directive.
    ///
    /// Written the way `desktop/src/shell-csp.test.ts` writes it, because this
    /// is the same job on the other side of the same policy: the shipped shell
    /// asserts the string it injects, and this asserts the string the control
    /// plane sends.
    fn sources(policy: &str, directive: &str) -> Vec<String> {
        policy
            .split(';')
            .map(str::trim)
            .find(|d| *d == directive || d.starts_with(&format!("{directive} ")))
            .map(|d| d.split_whitespace().skip(1).map(String::from).collect())
            .unwrap_or_default()
    }

    /// Whether a directive would let a page load an address.
    ///
    /// Only the shapes this policy is written in — a bare scheme, a keyword, an
    /// exact origin — for the reason the shell's copy of this gives: a general
    /// CSP evaluator is a second implementation to be wrong in its own way.
    /// Anything else answers false and the test that cares fails loudly, which
    /// is the right way round.
    fn allows(policy: &str, directive: &str, address: &str) -> bool {
        let scheme = address.split(':').next().unwrap_or_default();
        let origin = address
            .split_once("://")
            .map(|(s, rest)| format!("{s}://{}", rest.split('/').next().unwrap_or_default()));
        sources(policy, directive).iter().any(|src| {
            src == "*" || src == &format!("{scheme}:") || Some(src.as_str()) == origin.as_deref()
        })
    }

    /// **What the application is known to ask for, against the policy it is
    /// actually served under.**
    ///
    /// The point of this test is the sentence at the top of
    /// `desktop/src/shell-csp.test.ts`: a policy reaches only what a shipped
    /// build serves, so every mistake in one is invisible to the person making
    /// it and arrives as a feature that quietly does not work. That already
    /// happened here once — `img-src` was `'self' data: blob:` and a release
    /// drew a placeholder for every artifact tile while development drew the
    /// picture.
    ///
    /// So these are addresses the application really fetches, not a reading of
    /// the directives. Somebody tightening this finds out here rather than from
    /// somebody whose tiles are blank.
    #[test]
    fn the_policy_permits_what_the_application_asks_for() {
        // The incident, both ways: a thumbnail is an `<img>` against whichever
        // control plane the artifact lives on, and most Firetowers are http on
        // a port nobody can predict.
        let poster = "/__firetower/poster/a_01jc-3f2a9c81d0e4b7a6.png?v=v_01jc";
        assert!(allows(
            POLICY,
            "img-src",
            &format!("https://firetower.example.com{poster}")
        ));
        assert!(allows(
            POLICY,
            "img-src",
            &format!("http://10.0.0.4:3000{poster}")
        ));
        // A screenshot pasted into the composer, and a picture read through the
        // API with a bearer token.
        assert!(allows(
            POLICY,
            "img-src",
            "data:image/png;base64,iVBORw0KGgo="
        ));
        assert!(allows(
            POLICY,
            "img-src",
            "blob:http://localhost:4400/8f2c-1d"
        ));

        // The API and the event stream.
        assert!(allows(
            POLICY,
            "connect-src",
            "https://firetower.example.com/api/v1/bootstrap"
        ));
        assert!(allows(
            POLICY,
            "connect-src",
            "wss://firetower.example.com/api/v1/events"
        ));
        assert!(allows(
            POLICY,
            "connect-src",
            "ws://localhost:4400/api/v1/events"
        ));

        // `PreviewTab` and `ArtifactTab` each embed an iframe, and a preview
        // and an artifact are each a hostname of their own.
        assert!(allows(
            POLICY,
            "frame-src",
            "https://s-1-8080-ab12.firetower.example.com/"
        ));
        assert!(allows(POLICY, "frame-src", "http://127.0.0.1:4400/a_01jc"));

        // React writes `style` attributes and xterm injects a stylesheet.
        assert!(
            sources(POLICY, "style-src")
                .iter()
                .any(|s| s == "'unsafe-inline'"),
            "the application writes inline styles"
        );

        // The frame rule, which is the new thing here. Said in the policy and
        // again in a header beside it, for browsers that read only one.
        assert_eq!(sources(POLICY, "frame-ancestors"), ["'none'"]);
        assert_eq!(sources(POLICY, "object-src"), ["'none'"]);
        assert_eq!(sources(POLICY, "base-uri"), ["'self'"]);

        // Tauri's own transport, which addresses nothing over HTTP.
        assert!(!POLICY.contains("ipc:"), "{POLICY}");
        assert!(!POLICY.contains("ipc.localhost"), "{POLICY}");
        // Never: the shell ships without it and so does this.
        assert!(!POLICY.contains("'unsafe-eval'"), "{POLICY}");
    }

    /// The administration site's one exception, gone with it.
    ///
    /// Its static export hydrated from inline `<script>` blocks with no usable
    /// nonce, so it was served under a second policy that allowed them. The
    /// renderer has no inline script at all — its shell is `src=` references —
    /// and it is the surface with the controls that invite a person and change
    /// a role, so the strict rule is the only rule: scripts from this origin
    /// and nothing else. The one addition is `'wasm-unsafe-eval'`, which lets a
    /// WebAssembly module from this origin compile (on-device dictation) and
    /// allows no `eval`, no inline script and no script from off the machine.
    #[test]
    fn nothing_may_run_inline_script() {
        assert_eq!(
            sources(POLICY, "script-src"),
            ["'self'", "'wasm-unsafe-eval'"]
        );
        assert_eq!(sources(POLICY, "default-src"), ["'self'"]);
        // Nor its narrower spellings, which `sources` would not find:
        // `script-src-elem 'unsafe-inline'` is the same exception by another
        // name. There must be none, so the one directive above is the whole of
        // what may execute.
        assert!(
            !POLICY
                .split(';')
                .any(|d| d.trim().starts_with("script-src-")),
            "{POLICY}"
        );
    }

    /// A GET, which is how a browser arrives here.
    fn get(path: &str) -> Request {
        Request::builder()
            .uri(path)
            .body(Body::empty())
            .expect("a request")
    }

    /// Whatever came back carries all four headers, and the module's policy
    /// rather than something invented.
    fn assert_hardened(response: &Response, path: &str) {
        let headers = response.headers();
        let policy = headers
            .get(header::CONTENT_SECURITY_POLICY)
            .unwrap_or_else(|| panic!("{path} left here with no content policy"))
            .to_str()
            .expect("a readable policy");
        assert_eq!(policy, POLICY, "{path} left here with another policy");
        assert_eq!(headers[header::X_FRAME_OPTIONS], "DENY", "{path}");
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff", "{path}");
        assert_eq!(headers[header::REFERRER_POLICY], "same-origin", "{path}");
    }

    /// Every response this module can produce carries the headers, **asked of
    /// [`serve`]**, which is the only way into it.
    ///
    /// **It used to call `hardened` directly and never `serve` at all.** That
    /// is a test of a short function that inserts four headers, which has
    /// never been the part anybody gets wrong: what goes wrong is a branch
    /// that forgets to call it. QA stripped `hardened` from the 404 branch and
    /// this module stayed green while the served page came back with no
    /// policy, no `X-Frame-Options` and no `nosniff` — on the commit whose
    /// whole purpose is these headers.
    ///
    /// So the paths below are one per branch `serve` can take, and the request
    /// goes in at the front door: the API's 404, a redirect, the unbuilt
    /// sentence, a served file, and the not-found sentence. **Which of the last
    /// three are reachable depends on what is embedded**, and that is the point
    /// of asserting on all of them rather than on the one this checkout happens
    /// to have: with the bundle built, `/` is a file and an unknown path is the
    /// not-found sentence; without it — which is every `backend-ci` run — every
    /// non-API path that is not a redirect is the unbuilt sentence. Both are a
    /// branch of `serve`, both are asserted, and neither can be the one nobody
    /// checks.
    #[tokio::test]
    async fn nothing_leaves_here_unhardened() {
        for path in [
            // An API path nothing claimed: JSON, and never a page.
            "/api/nope",
            // The old administration addresses, built or not.
            "/login",
            "/setup",
            "/account",
            // The application's shell, or the sentence where it was not built.
            "/",
            "/index.html",
            // The tab's two icons. A browser asks for `/favicon.ico` on its
            // own, without the page naming it, so it is reached here by more
            // visitors than any route below.
            "/favicon.svg",
            "/favicon.ico",
            // Nothing by that name: the not-found sentence.
            "/assets/nothing-is-here.js",
            "/deep/unknown/path",
        ] {
            assert_hardened(&serve(get(path)).await, path);
        }
    }

    /// **The three old addresses go where their subjects live**, built or not.
    ///
    /// Asked of [`serve`] rather than of [`moved`], because the order inside
    /// `serve` is part of the claim: a redirect that sat behind the build
    /// check would be a 404 sentence on every `backend-ci` run and this would
    /// never have seen it.
    #[tokio::test]
    async fn an_old_address_is_sent_where_its_subject_lives() {
        for (from, to) in [
            ("/login", "/"),
            ("/setup", "/"),
            ("/account", "/#/account"),
            // The query goes with the rest of the old address. A setup link
            // carried one; the renderer reads none of it.
            ("/setup?token=abc", "/"),
            ("/login?next=%2Faccount", "/"),
        ] {
            let response = serve(get(from)).await;
            assert_eq!(response.status(), StatusCode::SEE_OTHER, "{from}");
            assert_eq!(response.headers()[header::LOCATION], to, "{from}");
            assert_hardened(&response, from);
        }
    }

    /// **And nothing else is.** Not a trailing slash, not a prefix, not a
    /// casing, not the pages deleted before the site was: each of those is a
    /// path the follow-up path router would have to take back from here, and
    /// every one was a 404 already.
    #[tokio::test]
    async fn nothing_else_under_the_old_site_is_redirected() {
        for path in [
            "/login/",
            "/setup/",
            "/account/",
            "/account/tokens",
            "/LOGIN",
            "/logins",
            "/organization",
            "/organization/people",
            "/organization/settings",
        ] {
            let response = serve(get(path)).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
            assert!(
                response.headers().get(header::LOCATION).is_none(),
                "{path} must not be redirected"
            );
            assert_hardened(&response, path);
        }
    }

    /// One sentence now, because there is one half: "run `just build`" is the
    /// fix for everybody, and `cd desktop && pnpm build` is the fix for
    /// somebody who would rather not wait for the rest of it.
    ///
    /// Asked rather than told, because a test that could only exercise
    /// whichever state this checkout happens to be in would assert nothing at
    /// all on `backend-ci`, where nothing is built and the only reachable
    /// branch is the one nobody reads.
    #[test]
    fn the_sentence_says_what_to_build() {
        assert!(unbuilt(true).is_none(), "nothing to say");

        let sentence = unbuilt(false).expect("a sentence");
        assert!(sentence.contains("without the interface"), "{sentence}");
        assert!(sentence.contains("just build"), "{sentence}");
        assert!(sentence.contains("cd desktop && pnpm build"), "{sentence}");
        assert!(sentence.contains(":5273"), "{sentence}");
        assert!(!sentence.contains(":3000"), "{sentence}");
    }
}
