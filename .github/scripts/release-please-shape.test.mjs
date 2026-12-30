/**
 * What release-please's configuration has to keep being true.
 *
 * `release-please-config.json` decides which versions move and which commits
 * move them, and it is JSON: there is nowhere in it to write down why it says
 * what it says, and no reader of it fails when a line is deleted as a tidy-up.
 * Both halves of that matter here, because the one entry most likely to be
 * read as leftover — the root package's `exclude-paths` — is load-bearing in
 * two directions at once and is silent when it is wrong either way.
 *
 * **The thing being guarded is that "desktop" names two different products.**
 * `desktop/src` is the web application: the `Dockerfile`'s `renderer` stage
 * copies it, `pnpm build` turns it into `desktop/dist`, and
 * `crates/ft-server/src/web.rs` embeds that with `RustEmbed`. It is inside the
 * control plane's binary, so a change to it is a change to what the control
 * plane ships, and it has to bump the control plane's version.
 * `desktop/src-tauri` is the native shell. It is a separate Cargo workspace,
 * it is not compiled by anything the server ships, and nothing in CI builds it
 * at all since the installers were taken out — so a change to it must *not*
 * bump the control plane's version.
 *
 * One list expresses both, and neither failure announces itself: a version
 * bump that should not have happened looks like a release, and a release that
 * should have happened and did not looks like a quiet week. So they are
 * asserted, and the second one is asserted against the `Dockerfile` rather
 * than against a list copied out of it — the question is not "is `desktop/src`
 * in the exclusions" but "is anything the image actually compiles in".
 */
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { describe, it } from "node:test";
import { fileURLToPath } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const read = (p) => readFileSync(join(ROOT, p), "utf8");
const json = (p) => JSON.parse(read(p));

const CONFIG = json("release-please-config.json");
const MANIFEST = json(".release-please-manifest.json");
const ROOT_PACKAGE = CONFIG.packages["."];

/**
 * Is `path` excluded by `exclusions`?
 *
 * release-please matches an exclusion against a changed file by path prefix,
 * on path *segments* — `mobile` excludes `mobile/app.tsx` and does not exclude
 * `mobile-release-notes.md`. Reimplemented rather than imported because the
 * alternative is a dependency, and the rule is three lines.
 */
const excluded = (exclusions, path) =>
  exclusions.some((e) => path === e || path.startsWith(`${e}/`));

/**
 * Every path under `desktop/` that the control plane's image is built from,
 * read out of the `Dockerfile` rather than written down here.
 *
 * The `renderer` stage's `COPY desktop/... ` lines, minus their destination.
 * A `tsconfig*.json` keeps its glob: it is matched below against the
 * exclusions by prefix, and no exclusion is ever going to be a file.
 */
function rendererPaths() {
  const dockerfile = read("Dockerfile");
  const paths = [...dockerfile.matchAll(/^COPY (desktop\/\S+(?: \S+)*) \S+$/gm)]
    .flatMap((m) => m[1].split(/\s+/))
    .filter((p) => p.startsWith("desktop/"));
  // A test that passes because the `COPY` lines were reformatted and it
  // matched none of them is worse than no test.
  assert.ok(
    paths.length >= 4,
    `the Dockerfile's renderer stage no longer has COPY desktop/... lines this can read (found ${paths.length}) — this test is reading a file that moved`,
  );
  assert.ok(paths.includes("desktop/src"), `found ${paths.join(", ")}, which does not include desktop/src`);
  return paths;
}

describe("the packages release-please releases", () => {
  it("is the control plane and the phone, and the desktop is not one of them", () => {
    // The desktop's installers are not built, signed or published by anything,
    // so a `desktop-v*` tag would announce a release carrying nothing.
    assert.deepEqual(Object.keys(CONFIG.packages).sort(), [".", "mobile"]);
  });

  it("is the same set the manifest holds a version for", () => {
    // These two files are read together and disagree silently: a package in
    // the config with no manifest entry is released from scratch at its
    // `initial-version`, and a manifest entry with no package is dead weight
    // that reads as though something still moves it.
    assert.deepEqual(Object.keys(MANIFEST).sort(), Object.keys(CONFIG.packages).sort());
  });

  it("leaves the phone exactly as it was", () => {
    // Explicitly out of scope, and it uses the same machinery — so the way
    // this change goes wrong is by taking a second package with it.
    assert.equal(CONFIG.packages.mobile.package_name ?? CONFIG.packages.mobile["package-name"], "firetower-mobile");
    assert.equal(CONFIG.packages.mobile.component, "mobile");
    // **Not the version.** This pins that the phone is *still a package*,
    // which is what taking it along would break. Its version moves with every
    // mobile release and is nothing to do with this change — pinning a
    // literal here made `main` red the next time release-please bumped it,
    // and the failure named this change rather than the release.
    assert.match(MANIFEST.mobile, /^\d+\.\d+\.\d+$/);
  });
});

describe("what a change under desktop/ bumps", () => {
  const exclusions = ROOT_PACKAGE["exclude-paths"] ?? [];

  /**
   * **The decision this file exists to record.** `exclude-paths` reads like
   * scaffolding left over from when `desktop` was a package of its own, and
   * it is not. With the `desktop` package gone, the root package covers
   * everything not named here — so deleting `desktop/src-tauri` from the list
   * would make a commit touching only the native shell bump the control
   * plane's version, publish an image, move `control_plane:beta`, and offer
   * every installation an upgrade to code the server does not contain.
   */
  it("does not bump the control plane for the native shell", () => {
    assert.ok(
      excluded(exclusions, "desktop/src-tauri/src/main.rs"),
      `exclude-paths is ${JSON.stringify(exclusions)}: a change to the Tauri shell would bump the control plane's version for code the server does not ship`,
    );
  });

  /**
   * And the other direction, which is the one a tidy-up reaches for: shorten
   * the entry to `desktop` and every web-application change stops bumping the
   * control plane. The image would still be rebuilt — `images.yml` has its own
   * path list — but no version would be cut, so `control_plane:beta` would
   * never move and no installation would be offered the interface change.
   */
  it("does bump the control plane for every file the image compiles in", () => {
    for (const path of rendererPaths()) {
      assert.ok(
        !excluded(exclusions, path),
        `exclude-paths is ${JSON.stringify(exclusions)}, which excludes ${path} — the Dockerfile's renderer stage copies it into the control plane's binary, so a change to it has to bump the control plane's version`,
      );
    }
  });

  it("does not bump the control plane for the phone", () => {
    assert.ok(excluded(exclusions, "mobile/app/index.tsx"));
  });

  it("names nothing that no longer exists", () => {
    // An exclusion for a path that is not there excludes nothing and reads as
    // though it does — which is exactly how this list would decay if
    // `desktop/src-tauri` were ever deleted without this list being read.
    for (const e of exclusions) {
      assert.ok(existsSync(join(ROOT, e)), `exclude-paths names ${e}, which is not in the repository`);
    }
  });
});

describe("the root package still versions the control plane", () => {
  it("writes the version into Cargo.toml, which every crate inherits", () => {
    assert.deepEqual(ROOT_PACKAGE["extra-files"], ["Cargo.toml"]);
    // The line it rewrites, so this cannot pass against a `Cargo.toml` that
    // stopped carrying the marker.
    assert.match(read("Cargo.toml"), /^version = "\d+\.\d+\.\d+" # x-release-please-version$/m);
  });

  it("agrees with the version in the tree", () => {
    const inCargo = /^version = "(\d+\.\d+\.\d+)" # x-release-please-version$/m.exec(read("Cargo.toml"))[1];
    assert.equal(MANIFEST["."], inCargo);
    assert.equal(MANIFEST["."], read("version.txt").trim());
  });
});
