/**
 * What `worker-shapes.py` refuses, which is the whole of what it is worth.
 *
 * `worker-build.yml` exists so that a change to the release worker job is
 * found before a release rather than after one, and its header makes a
 * promise: renaming the `worker` job, renaming its `build` step, or changing
 * the step in a way the extraction cannot carry "fails saying so". That
 * promise was a comment. A comment claiming a behaviour is exactly what the
 * pull request this arrived in exists to stop trusting, so it is asserted
 * here instead.
 *
 * **Every case below is a way the guard could have built something other
 * than what a release builds and reported success.** Four of them did: `env`
 * and `working-directory` on the step were read and dropped, and an axis or
 * an `exclude` beside `include` was ignored, so the matrix built was a
 * different set from the one that ships. Silent drift in the thing watching
 * for silent drift.
 *
 * `pipeline.yml` already runs this file on any change to `.github/scripts/**`
 * or to `release.yml`, which is the trigger these need: a check that does not
 * run on the change it is checking is not a check.
 *
 * Driven through the script as a process, against a `release.yml` written to
 * a temporary directory, so what is asserted is the exit code and the
 * annotation a run's summary actually shows.
 */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { describe, it } from "node:test";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const SCRIPT = join(HERE, "worker-shapes.py");

/** The `worker` job as it stands, which every case below starts from. */
const WORKER = {
  needs: "please",
  strategy: {
    "fail-fast": false,
    matrix: {
      include: [
        { os: "depot-macos-latest", target: "aarch64-apple-darwin", asset: "a.tar.gz" },
        { os: "depot-ubuntu-22.04", target: "x86_64-unknown-linux-musl", asset: "b.tar.gz" },
      ],
    },
  },
  steps: [
    { uses: "actions/checkout@v5" },
    { name: "build", run: "cargo build --release --target ${{ matrix.target }}" },
    { name: "pack", run: "tar -czf dist/x.tar.gz ." },
  ],
};

/**
 * Run the script against a `release.yml` built from `worker`.
 *
 * YAML by hand rather than through a library: these documents are a job and a
 * matrix, the repository has no YAML dependency for Node, and a serialiser
 * written here would be a second thing to be wrong. `JSON.stringify` is
 * valid YAML — YAML is a superset — so the flow style below is read by
 * PyYAML exactly as the block style in `release.yml` is.
 */
const run = (worker) => {
  const dir = mkdtempSync(join(tmpdir(), "worker-shapes-"));
  mkdirSync(join(dir, ".github", "workflows"), { recursive: true });
  const doc = { name: "release", on: { push: {} }, jobs: {} };
  if (worker !== null) doc.jobs.worker = worker;
  doc.jobs.image = { "runs-on": "ubuntu-latest", steps: [] };
  writeFileSync(join(dir, ".github", "workflows", "release.yml"), JSON.stringify(doc));

  const out = join(dir, "github-output");
  const done = spawnSync("python3", [SCRIPT, "--github-output", out], {
    cwd: dir,
    encoding: "utf8",
  });
  return {
    status: done.status,
    // The workflow command a run's summary renders, if there is one.
    annotation: (done.stdout.match(/^::error title=(.*)$/m) || [])[1] ?? null,
    stdout: done.stdout,
    wrote: existsSync(out) ? readFileSync(out, "utf8") : "",
  };
};

/** `worker` with one key replaced on its `build` step. */
const buildStepWith = (extra) => ({
  ...WORKER,
  steps: WORKER.steps.map((s) => (s.name === "build" ? { ...s, ...extra } : s)),
});

/** `worker` with its matrix replaced. */
const matrixOf = (matrix) => ({ ...WORKER, strategy: { ...WORKER.strategy, matrix } });

describe("the worker job as it stands", () => {
  it("is read, and both answers are written", () => {
    const got = run(WORKER);
    assert.equal(got.status, 0, got.stdout);
    assert.match(got.wrote, /^matrix<</m);
    assert.match(got.wrote, /^build<</m);
    // `${{ matrix.target }}` becomes shell the legs can run, and `asset` is
    // dropped because nothing here uploads one.
    assert.match(got.wrote, /cargo build --release --target "\$TARGET"/);
    assert.match(got.wrote, /"os": "depot-macos-latest", "target": "aarch64-apple-darwin"/);
    assert.doesNotMatch(got.wrote, /asset/);
  });
});

/**
 * Each of these used to exit 0 with an answer that was not the release's.
 *
 * The assertion is the same three things every time, and all three matter:
 * a non-zero exit, so the `read` job fails and the matrix **skips** rather
 * than going red as the macOS guard; an annotation, so the summary says
 * which; and nothing written, so no half an answer can reach a build leg.
 */
describe("what it refuses rather than building something else", () => {
  const refusals = [
    ["the job renamed", () => null, /No `worker` job/],
    [
      "the build step renamed",
      () => ({
        ...WORKER,
        steps: WORKER.steps.map((s) => (s.name === "build" ? { ...s, name: "compile" } : s)),
      }),
      /no step named `build`/,
    ],
    [
      "an expression it cannot turn into shell",
      () => buildStepWith({ run: "cargo build --features ${{ inputs.extra }}" }),
      /needs a context this cannot give it/,
    ],
    [
      "`env:` on the build step, which changes what the command does",
      () => buildStepWith({ env: { RUSTFLAGS: "-D warnings" } }),
      /carries `env`/,
    ],
    [
      "`working-directory:`, which changes where it does it",
      () => buildStepWith({ "working-directory": "crates/ft-cli" }),
      /carries `working-directory`/,
    ],
    [
      "an axis beside `include`, which multiplies the shapes",
      () => matrixOf({ include: WORKER.strategy.matrix.include, profile: ["release", "dev"] }),
      /more in it than `include`/,
    ],
    [
      "`exclude:`, which removes some of them",
      () =>
        matrixOf({
          include: WORKER.strategy.matrix.include,
          exclude: [{ target: "x86_64-unknown-linux-musl" }],
        }),
      /more in it than `include`/,
    ],
    ["a matrix with no `include` at all", () => matrixOf({ profile: ["release"] }), /no `strategy.matrix.include`/],
  ];

  for (const [what, make, says] of refusals) {
    it(`refuses ${what}`, () => {
      const got = run(make());
      assert.equal(got.status, 1, `exited ${got.status} — it accepted this`);
      assert.notEqual(got.annotation, null, "no ::error for a run summary to show");
      assert.match(got.annotation, says);
      // The alarm this guard raises is "the macOS worker build is broken".
      // Its own failures have to say they are not that.
      assert.match(got.stdout, /[Nn]othing is wrong with the macOS worker build/);
      assert.equal(got.wrote, "", "it wrote a half an answer for a build leg to act on");
    });
  }
});
