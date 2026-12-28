/**
 * A stand-in control plane, for looking at the client.
 *
 * Not a test double and not part of any build — it exists so the desktop app
 * can be driven in a browser without a Postgres, a worker and a real machine
 * with repositories on it. It answers the handful of reads a workspace makes
 * and takes `POST /sessions/{id}/repos` slowly, because a clone is slow and
 * the screen that hides that is the screen that lies.
 *
 *   node scripts/mock-server.mjs [port]
 */
import { createServer } from "node:http";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";

const PORT = Number(process.argv[2] ?? 4401);

const ORG = { id: "o_1", name: "Acme" };
/** On by default, as a fresh install is, and `__reset` puts it back. */
let telemetry = true;
/** Where a person reaches this Firetower in a browser, as `setup_state` says. */
const PUBLIC_URL = "https://firetower.acme.co";
/* `slug` is what every path is keyed on — `u/kevin/…` — and it was missing,
   so `isPersonal` answered false for every session this person owns and the
   panel filed a whole fleet under "Shared with you". */
const USER = { id: "u_1", orgId: "o_1", username: "kevin", slug: "kevin", email: "kevin@acme.co", role: "admin", mustChangePassword: false };

const REPOS = [
  { id: "r_web", slug: "acme/web", remote: "git@github.com:acme/web.git", defaultBranch: "main", env: [] },
  { id: "r_api", slug: "acme/api", remote: "git@github.com:acme/api.git", defaultBranch: "main", env: [] },
  { id: "r_infra", slug: "acme/infra", remote: "git@github.com:acme/infra.git", defaultBranch: "main", env: [] },
  { id: "r_ds", slug: "acme/design-system", remote: "git@github.com:acme/design-system.git", defaultBranch: "main", env: [] },
  { id: "r_docs", slug: "acme/docs", remote: "git@github.com:acme/docs.git", defaultBranch: "trunk", env: [] },
  { id: "r_mobile", slug: "acme/mobile", remote: "git@github.com:acme/mobile.git", defaultBranch: "main", env: [] },
  { id: "r_jobs", slug: "acme/jobs", remote: "git@github.com:acme/jobs.git", defaultBranch: "main", env: [] },
];

/**
 * **What a connected git host offers**, which is not what Firetower holds.
 *
 * `/repos` above is the imported list. This is `/providers/{id}/repos`: the
 * repositories the authorised account can see, which is what both
 * `config/Repos.tsx`'s *Not imported yet* group and the onboarding's `code`
 * step actually mean by *your repositories*.
 *
 * **It existed as `REPOS.map(…)` and that is why a defect got through.**
 * Every row had the same `private: false`, no `pushedAt` at all, and the
 * same `defaultBranch`, so a list sorted by push date was sorted by nothing
 * and every row through it was interchangeable. A fixture whose members
 * differ in nothing can only prove that a loop runs.
 *
 * Three hosts, because the step offers three and a second connected host
 * has to be drivable. Pushed dates out of order on purpose: the newest row
 * is not the first one written.
 *
 * **GitHub has sixteen, and it had five.** The owner reported the `code`
 * step with 15+ repositories on it: the list grew the page and pushed the
 * import button off the bottom of the window, and there was no way to find
 * a repository but to read all of them. Five rows fit on a screen, so a
 * fixture of five could not show either problem and could not show the
 * search doing anything. Two of the sixteen are under a different owner, so
 * a query can narrow rather than only match everything or nothing.
 */
const REMOTE_REPOS = {
  github: [
    { slug: "acme/web", remote: "https://github.com/acme/web.git", defaultBranch: "main", private: false, pushedAt: "2026-12-22T09:14:00Z" },
    { slug: "acme/api", remote: "https://github.com/acme/api.git", defaultBranch: "main", private: true, pushedAt: "2026-12-26T17:41:00Z" },
    { slug: "acme/infra", remote: "https://github.com/acme/infra.git", defaultBranch: "trunk", private: true, pushedAt: "2026-11-30T08:02:00Z" },
    { slug: "acme/design-system", remote: "https://github.com/acme/design-system.git", defaultBranch: "main", private: false, pushedAt: "2026-12-24T13:20:00Z" },
    { slug: "acme/docs", remote: "https://github.com/acme/docs.git", defaultBranch: "trunk", private: false, pushedAt: "2026-10-04T11:55:00Z" },
    { slug: "acme/billing", remote: "https://github.com/acme/billing.git", defaultBranch: "main", private: true, pushedAt: "2026-12-19T06:45:00Z" },
    { slug: "acme/mobile", remote: "https://github.com/acme/mobile.git", defaultBranch: "main", private: true, pushedAt: "2026-12-12T22:08:00Z" },
    { slug: "acme/checkout", remote: "https://github.com/acme/checkout.git", defaultBranch: "trunk", private: true, pushedAt: "2026-12-27T10:02:00Z" },
    { slug: "acme/analytics", remote: "https://github.com/acme/analytics.git", defaultBranch: "main", private: false, pushedAt: "2026-08-14T04:30:00Z" },
    { slug: "acme/notifications", remote: "https://github.com/acme/notifications.git", defaultBranch: "main", private: true, pushedAt: "2026-11-11T15:25:00Z" },
    { slug: "acme/search", remote: "https://github.com/acme/search.git", defaultBranch: "master", private: false, pushedAt: "2026-07-02T12:00:00Z" },
    { slug: "acme/identity", remote: "https://github.com/acme/identity.git", defaultBranch: "main", private: true, pushedAt: "2026-12-05T18:33:00Z" },
    { slug: "acme/terraform", remote: "https://github.com/acme/terraform.git", defaultBranch: "trunk", private: true, pushedAt: "2026-06-21T09:09:00Z" },
    { slug: "acme/ios-widgets", remote: "https://github.com/acme/ios-widgets.git", defaultBranch: "main", private: false, pushedAt: "2026-10-28T19:47:00Z" },
    { slug: "acme/data-pipeline", remote: "https://github.com/acme/data-pipeline.git", defaultBranch: "main", private: true, pushedAt: "2026-09-09T03:15:00Z" },
    /* **Two under another owner**, so a query over the slug can narrow to
       something rather than to all of them or none. */
    { slug: "kevin/dotfiles", remote: "https://github.com/kevin/dotfiles.git", defaultBranch: "main", private: false, pushedAt: "2026-12-02T21:11:00Z" },
    { slug: "kevin/firetower-notes", remote: "https://github.com/kevin/firetower-notes.git", defaultBranch: "main", private: true, pushedAt: "2026-11-17T13:40:00Z" },
  ],
  gitlab_01j: [
    { slug: "platform/infra/deploy", remote: "https://git.acme.internal/platform/infra/deploy.git", defaultBranch: "main", private: true, pushedAt: "2026-12-25T07:30:00Z" },
    { slug: "platform/runner", remote: "https://git.acme.internal/platform/runner.git", defaultBranch: "master", private: true, pushedAt: "2026-12-01T16:10:00Z" },
  ],
  gitea_01k: [
    { slug: "kevin/scratch", remote: "https://code.acme.dev/kevin/scratch.git", defaultBranch: "main", private: false, pushedAt: "2026-09-18T20:00:00Z" },
  ],
};

/**
 * **Which hosts are signed in to, as state rather than as a constant.**
 *
 * It was a literal `connected: true` on GitHub in every scene but three, so
 * *connecting a host* — the act the `code` step is built around — had never
 * once happened in this harness. Authorizing or pasting a token now adds to
 * this, which is what makes the step's second half reachable by driving it
 * rather than by starting in it.
 *
 * `CLOUD` scenes start empty: somebody who signed up twenty minutes ago has
 * connected nothing. That is the state the onboarding is walked in, and it
 * was the one state the mock could not produce.
 */
const CONNECTED_START = () =>
  new Set(CLOUD.includes(scene) || scene === "fresh-install" ? [] : ["github"]);
/* **Null until something asks**, not `CONNECTED_START()` at module load:
   `scene` is assigned below this, and the other scripts in here drive the
   mock without posting `__reset` first. Lazy, so the first read is made
   against the scene that is actually playing. */
let connectedProviders = null;
const nowConnected = () => (connectedProviders ??= CONNECTED_START());

/**
 * **The repositories imported into this Firetower**, as state.
 *
 * A fresh cloud organisation holds none, and `POST /repos` adds one — which
 * is what the onboarding's *Use this one* does with the row somebody picked
 * off their host.
 */
const IMPORTED_START = () =>
  ["no-repos", "no-hosts", "fresh-install", "host-needs-app", ...CLOUD].includes(scene)
    ? []
    : REPOS.map((r) => ({ ...r }));
let importedRepos = null;
const nowImported = () => (importedRepos ??= IMPORTED_START());

/**
 * Environments — the shared answer to what a session starts with.
 *
 * Three, because the picker's two halves and the empty file both need one:
 * two in `d/backend` so a project filed there has something to choose, and one
 * in a personal root so the picker's `Not in d/backend` legend is reachable.
 *
 * `variables` is **names**, which is the whole of what a read returns. There is
 * no route here that hands back a value and there is not meant to be.
 *
 * `acme/web` and `acme/api` set `NODE_ENV` and `DATABASE_URL` of their own —
 * see `REPO_ENV` — which is what puts a struck line under two of these rows.
 */
const ENVIRONMENTS = [
  {
    id: "env_prod",
    path: "d/backend/acme_production",
    name: "Acme production",
    setup: "pnpm install --frozen-lockfile",
    envFile: ".env",
    repos: ["r_web", "r_api"],
    variables: ["NODE_ENV", "DATABASE_URL", "REDIS_HOST", "OTEL_EXPORTER_OTLP_ENDPOINT"],
    projects: 2,
    mayAdminister: true,
    createdAt: "2026-12-01T09:00:00Z",
    updatedAt: "2026-12-18T16:20:00Z",
  },
  {
    id: "env_stage",
    path: "d/backend/acme_staging",
    name: "Acme staging",
    setup: "pnpm install",
    envFile: ".env",
    repos: ["r_web", "r_api"],
    variables: ["NODE_ENV", "DATABASE_URL", "REDIS_HOST"],
    projects: 3,
    mayAdminister: true,
    createdAt: "2026-12-02T09:00:00Z",
    updatedAt: "2026-12-17T11:00:00Z",
  },
  {
    /* In a personal root, so the project picker has something to list under
       `Not in d/backend` — and writing no file, so the absent `File` row is
       reachable. */
    id: "env_sandbox",
    path: "u/kevin/ledger_sandbox",
    name: "Ledger sandbox",
    setup: "pnpm install",
    envFile: null,
    repos: ["r_api"],
    variables: ["NODE_ENV", "DATABASE_URL"],
    projects: 1,
    mayAdminister: true,
    createdAt: "2026-12-03T09:00:00Z",
    updatedAt: "2026-12-16T08:30:00Z",
  },
];

/**
 * What each repository sets for itself.
 *
 * The other half of the strike-through. A repository's own variables are on a
 * deprecation path; until they are gone, an environment that sets the same
 * name overrides them and says so.
 */
const REPO_ENV = {
  r_web: ["NODE_ENV", "DATABASE_URL"],
  r_api: ["DATABASE_URL"],
};

const BRANCH = "agent/auth-refactor";

/** An ISO timestamp this many minutes ago, so ages read as ages. */
const minutesAgo = (n) => new Date(Date.now() - n * 60_000).toISOString();

/** What the workspace came up with. `POST /__reset` puts it back to this. */
const START = () => {
  const web = { slug: "acme/web", repoId: "r_web", base: "main", branch: BRANCH, path: "web", trouble: null, pullRequest: null, pullState: null };
  /* **One checkout, or three.** Ship draws a section per repository the moment
     there is more than one, and the drawing has both — so the scene decides
     which of the two is on screen rather than the fixture always being three. */
  if (scene === "one-repo") return [web];
  if (scene === "merged") return [{ ...web, pullRequest: "https://example.invalid/acme/web/pull/482", pullState: "merged" }];
  return [
    web,
    { slug: "acme/api", repoId: "r_api", base: "main", branch: BRANCH, path: "api", trouble: null, pullRequest: null, pullState: null },
    { slug: "acme/infra", repoId: "r_infra", base: "main", branch: BRANCH, path: "infra", trouble: "github.com did not answer — nothing was cloned", pullRequest: null, pullState: null },
  ];
};

/* `scene` is assigned below, so the first call reads `undefined` and gets the
   default three — which is what a fresh process should have. */
let checkouts = [];

const work = () =>
  checkouts.map((c) => ({
    slug: c.slug,
    path: c.path,
    branch: c.branch,
    base: c.base,
    uncommitted: c.trouble ? null : c.slug === "acme/web" ? 4 : 0,
    commits: c.trouble ? null : c.slug === "acme/api" ? 2 : 0,
    ahead: 0,
    pushed: false,
    pullRequest: null,
    pullState: null,
    trouble: c.trouble,
  }));

const session = () => ({
  id: "s_1",
  owner: "u_1",
  number: 3,
  name: "auth refactor",
  title: "Move session tokens onto the new signing key",
  prompt: "Move session tokens onto the new signing key",
  size: "Medium",
  status: scene.endsWith("-done") ? "HandedBack" : "Working",
  agent: scene.startsWith("codex") ? "Codex" : "ClaudeCode",
  hostId: "h_1",
  workspaceId: "w_1",
  createdAt: "2026-09-21T09:12:00Z",
  updatedAt: "2026-09-21T11:48:00Z",
  share: "equal",
  base: "main",
  branch: BRANCH,
  repo: checkouts[0]?.slug ?? null,
  checkouts,
  steps: ["Fetch", "Worktree", "Workspace", "Setup", "Launch"],
  usage: { cpu: 1.4, memoryMb: 940 },
  note: null,
  pullRequest: null,
  proposedTitle: null,
  proposedBody: null,
  taskKey: null,
  taskUrl: null,
  forgottenAt: null,
});

const HOSTS = [
  /* **The control plane's own container.** `accounts.rs` still calls
     `ensure_host("localhost", ...)`, so `listHosts` really does return this —
     which is the thing the client assumed it would not. Without it in the
     fixture the bug cannot be reproduced here at all. */
  {
    id: "localhost",
    name: "localhost",
    state: "Online",
    compute: { type: "Local" },
    cpus: 8,
    memoryMb: 16384,
    workerVersion: "0.34.1",
    agents: [],
  },
  {
    id: "h_1",
    name: "this Mac",
    state: "Online",
    /* **A machine somebody added, over ssh**, which is the only kind there
       is now. It was `Local` here, so after the retirement every picker read
       the fixture's one real machine as a retired one — which would have
       masked the bug this fixture exists to show. */
    compute: { type: "Server", host: "10.4.0.21", user: "ubuntu", port: 22 },
    cpus: 10,
    memoryMb: 32768,
    docker: { status: "Running", detail: "28.1.1" },
    drained: false,
    reconnecting: false,
    workerVersion: "0.34.1",
  },
];

/* **A machine named the way people actually name machines.** Every host in
   the fixture above is called something short — `localhost`, `this Mac` —
   and `machineLabel` turned the longest of them into `this Mac ·
   ubuntu@10.4.0.21`, which fits the composer's shelf with room to spare. So
   the shelf was photographed ninety-odd times and never once with a label
   that did not fit, and the chip overflowing its band was invisible to the
   whole harness. This is the reported one: a name with spaces in it, a real
   account and a tailnet address. It is first in the list because the
   composer falls back to `all[0]`, so the state needs no interaction to
   reach. */
/* **The scenes where this installation rents machines.** Named rather than
   inferred, so that adding a scene does not quietly turn the verb on: the
   default everywhere is a Firetower whose machines are its operator's own. */
const RENTS = ["rents", "rents-empty", "rents-nothing", "rents-coming-up", "member", "cloud", "cloud-member"];

/**
 * **The scenes that are Firetower Cloud**, which is the whole of how this
 * mock tells the two products apart.
 *
 * `/bootstrap` answers a `billingUrl` on these and null on every other
 * scene, because that field is the one signal `Gate` mounts the onboarding
 * behind — and `deploymentMode()` is hardcoded `"self-hosted"` and must
 * never be read for this. Named as a list rather than inferred from the
 * name so that adding a scene does not quietly put the tower in front of
 * somebody.
 *
 * `cloud` is a fresh signup: no organisation, nothing paid for, nothing set
 * up, so `Gate` draws the flow at `task`. `cloud-member` is the same
 * deployment with the purchase already made and onboarding finished, which
 * is the control — the same build must reach the product.
 */
const CLOUD = ["cloud", "cloud-member"];

/**
 * **The scenes where this person is an ordinary member rather than an
 * administrator.**
 *
 * `member` is the self-hosted one that drives the ⌘8 trap. `cloud-member`
 * is a colleague in a cloud organisation somebody else bought — the state
 * every invited person is in, and the one `/setup` answers
 * `completed: false` for whenever the owner never pressed **Open
 * Firetower**. It was reading `scene === "member"`, so the scene named for
 * it answered `admin` and the state could not be produced at all.
 */
const MEMBER_SCENES = ["member", "cloud-member"];

/* The ladder, as the catalogue answers it. Memory leads, the top shape stops
   sharing silicon — 8 cores where the column trained you to read 16 — and it
   is sold by the month, which is what makes it unresizable and what puts a
   date on its Destroy dialog. */
/* What the golden snapshot really has on it — and about to gain Go, Node,
   npm, pnpm and the GitHub CLI. Published by the catalogue rather than
   written as a sentence in the client, which is how the old line came to
   claim things that were not there. */
const IMAGE = {
  name: "Ubuntu 24.04",
  includes: ["Docker", "git", "tmux", "Go", "Node.js", "npm", "pnpm", "GitHub CLI", "Claude Code", "Codex"],
};

/**
 * **Every shape quotes an hour as well as a month, and one does not.**
 *
 * This published only `pricePerMonth`, so the `/h` half of every price in
 * the product was unreachable in a browser: `where`'s head fell back to its
 * monthly line and the `pay` card's hourly column could not be drawn at
 * all. A whole column of the screen the owner drew had never been looked
 * at, which is the single-valued-fixture failure in its flattest form — the
 * one value being *absent*.
 *
 * **The rates are the month over 730**, because that is the relationship a
 * *customer* is quoted on: `money.ts` is explicit that a supplier's monthly
 * figure is a cap on what Firetower is charged and that *what a customer
 * pays has no cap, so for them the relationship is exact*. They are written
 * out rather than computed here, for the reason the client never computes
 * them either — one place does the arithmetic, and a fixture that derived
 * them would be green against a client that derived them too.
 *
 * **`standard-16x32` quotes no hour**, which is a real wire state:
 * `Shape::price_per_hour` is `Option<Rate>` because every supplier answered
 * without it before the field existed. It is the shape that proves a
 * missing rate draws the month alone rather than a half-built string — and
 * it is one of the four `offeredShapes` keeps, because a shape the chooser
 * filters out (`general`, `prorated`, in stock) is a state nothing in a
 * browser can reach.
 */
const SHAPES = [
  { code: "standard-2x4", region: "eu", kind: "general", image: IMAGE, displayName: "A repository or two", cpus: 2, memoryMb: 4096, diskGb: 40, pricePerHour: { micros: 39_726, currency: "USD" }, pricePerMonth: { cents: 2900, currency: "USD" }, term: "prorated", inStock: true },
  { code: "standard-4x8", region: "eu", kind: "general", image: IMAGE, displayName: "Node and Rust builds", cpus: 4, memoryMb: 8192, diskGb: 80, pricePerHour: { micros: 53_425, currency: "USD" }, pricePerMonth: { cents: 3900, currency: "USD" }, term: "prorated", inStock: true },
  { code: "standard-8x16", region: "eu", kind: "general", image: IMAGE, displayName: "Two or three builds at once", cpus: 8, memoryMb: 16384, diskGb: 160, pricePerHour: { micros: 94_521, currency: "USD" }, pricePerMonth: { cents: 6900, currency: "USD" }, term: "prorated", inStock: true },
  { code: "standard-16x32", region: "eu", kind: "general", image: IMAGE, displayName: "Monorepos, and a dev database", cpus: 16, memoryMb: 32768, diskGb: 320, pricePerMonth: { cents: 9900, currency: "USD" }, term: "prorated", inStock: true },
  { code: "dedicated-8x64", region: "eu", kind: "general", image: IMAGE, displayName: "Heavy builds", cpus: 8, memoryMb: 65536, diskGb: 2000, pricePerHour: { micros: 245_205, currency: "USD" }, pricePerMonth: { cents: 17900, currency: "USD" }, term: "monthly", inStock: true },
  { code: "mac-m4-16", region: "par", kind: "apple", image: { name: "macOS 15", includes: ["Xcode", "git", "tmux", "Homebrew", "Claude Code", "Codex"] }, displayName: "M4 · Xcode and one simulator", cpus: 10, memoryMb: 16384, diskGb: 256, pricePerHour: { micros: 341_096, currency: "EUR" }, pricePerMonth: { cents: 24900, currency: "EUR" }, term: "monthly", inStock: true },
  { code: "mac-m4-32", region: "par", kind: "apple", image: { name: "macOS 15", includes: ["Xcode", "git", "tmux", "Homebrew", "Claude Code", "Codex"] }, displayName: "M4 · Simulators, more than one app", cpus: 12, memoryMb: 32768, diskGb: 1000, pricePerHour: { micros: 478_082, currency: "EUR" }, pricePerMonth: { cents: 34900, currency: "EUR" }, term: "monthly", inStock: false },
  { code: "mac-m4pro-64", region: "par", kind: "apple", image: { name: "macOS 15", includes: ["Xcode", "git", "tmux", "Homebrew", "Claude Code", "Codex"] }, displayName: "M4 Pro · Device builds and archives", cpus: 14, memoryMb: 65536, diskGb: 2000, pricePerHour: { micros: 752_055, currency: "EUR" }, pricePerMonth: { cents: 54900, currency: "EUR" }, term: "monthly", inStock: true },
];

/* A fleet with two of ours in it. **One list, no grouping** — the price is
   the only difference between a machine we made and one somebody attached,
   and it is a fact rather than a label. */
const RENTED_HOSTS = [
  ...HOSTS.filter((h) => h.id !== "localhost"),
  {
    id: "h_rented",
    name: "standard-4x8",
    state: "Online",
    compute: { type: "Server", host: "203.0.113.14", user: "firetower", port: 22 },
    cpus: 4,
    memoryMb: 8192,
    docker: { status: "Running", detail: "28.1.1" },
    drained: false,
    reconnecting: false,
    workerVersion: "0.34.1",
    lease: { reference: "l_1", shape: "standard-4x8", region: "eu", state: "ready" },
  },
  {
    id: "h_coming",
    name: "mac-m4-32",
    state: "Unreachable",
    compute: { type: "Server", host: "203.0.113.0", user: null, port: null },
    drained: false,
    reconnecting: false,
    lease: { reference: "l_2", shape: "mac-m4-32", region: "par", state: "awaiting_stock" },
  },
  /* **The fifty-five seconds.** A real create is `provisioning` with the
     placeholder address for the first forty, then `installing` with a real
     one until the worker says hello. Both are drawn here because this is
     the window the whole feature is experienced through and it was blank. */
  {
    id: "h_making",
    name: "standard-8x16",
    state: "Unreachable",
    compute: { type: "Server", host: "203.0.113.0", user: null, port: null },
    drained: false,
    reconnecting: false,
    lease: { reference: "l_3", shape: "standard-8x16", region: "eu", state: "provisioning" },
  },
  {
    id: "h_installing",
    name: "standard-16x32",
    state: "Unreachable",
    compute: { type: "Server", host: "203.0.113.17", user: "firetower", port: 22 },
    drained: false,
    reconnecting: false,
    lease: { reference: "l_4", shape: "standard-16x32", region: "eu", state: "installing" },
  },
];

const LONG_HOSTS = [
  {
    id: "h_long",
    name: "Mac mini office",
    state: "Online",
    compute: { type: "Server", host: "100.113.135.95", user: "kevinpiacentini", port: 22 },
    cpus: 10,
    memoryMb: 32768,
    docker: { status: "Running", detail: "28.1.1" },
    drained: false,
    reconnecting: false,
    workerVersion: "0.34.1",
  },
  ...HOSTS,
];

/* `latestVersion` and `behind` are the published-against-installed pair the
   control plane now works out for itself — see `updates::agents`. The numbers
   here are the ones a real check produced: Claude Code 2.1.273 installed
   against 2.1.285 published, which is a host that has quietly been behind
   since the day it was added. Codex is left current, so both states can be
   looked at on one screen. */
const AGENTS = [
  {
    kind: "ClaudeCode",
    label: "Claude Code",
    enabled: true,
    supported: true,
    needsCredential: true,
    credentialSet: true,
    /* **The two fields the onboarding's agent step switches on**, and they
       were both absent here. `ft-core`'s `token_setup` and
       `signs_in_with_a_code` are the truth: Claude Code prints a token from
       a command you run yourself, Codex signs a machine in with a code. The
       step reads `signsInWithACode` to decide which half of itself to draw,
       so with neither field present it drew neither half — a picker and
       nothing under it, however hard anybody drove it. */
    signsInWithACode: false,
    tokenCommand: "claude setup-token",
    latestVersion: "2.1.285",
    hosts: [{ hostId: "h_1", hostName: "this Mac", installed: true, coveredByToken: true, loggedIn: true, account: "kevin@acme.com", version: "2.1.273 (Claude Code)", behind: true, mayUpdate: true }],
  },
  {
    kind: "Codex",
    label: "Codex",
    enabled: true,
    supported: true,
    needsCredential: true,
    credentialSet: true,
    signsInWithACode: true,
    tokenCommand: null,
    latestVersion: "0.159.2",
    hosts: [{ hostId: "h_1", hostName: "this Mac", installed: true, coveredByToken: true, loggedIn: true, account: "kevin@acme.com", version: "0.159.2", behind: false, mayUpdate: true }],
  },
  /* The other two Firetower drives. Here because a profile can pin any of
     them, and because the Skills section's note about the machine's own
     `~/.claude/skills` is agent-dependent: Claude Code reads it as well,
     these three read only what Firetower writes. Without them the states
     where that note becomes a reassurance cannot be driven at all. */
  {
    kind: "KimiCode",
    label: "Kimi Code",
    enabled: true,
    supported: true,
    needsCredential: true,
    credentialSet: true,
    latestVersion: "1.4.0",
    hosts: [{ hostId: "h_1", hostName: "this Mac", installed: true, coveredByToken: true, loggedIn: true, account: "kevin@acme.com", version: "1.4.0", behind: false, mayUpdate: true }],
  },
  {
    kind: "CursorAgent",
    label: "Cursor Agent",
    enabled: true,
    supported: true,
    needsCredential: true,
    credentialSet: true,
    latestVersion: "0.8.1",
    hosts: [{ hostId: "h_1", hostName: "this Mac", installed: true, coveredByToken: true, loggedIn: true, account: "kevin@acme.com", version: "0.8.1", behind: false, mayUpdate: true }],
  },
];

/* What a Claude Code session's pickers hold. The agent lists none of this —
   it is told rather than asked — so the choices are Firetower's own and the
   current value is the model it reported, mapped back onto the choice it
   answers to by `controls::claude_choice_for`. Before that mapping the picker
   matched nothing and drew the word "Model" over a running session. */
const CLAUDE_CONTROLS = [
  {
    kind: "model",
    fallback: "Model",
    current: "opus[1m]",
    choices: [
      { label: "Opus", value: "opus[1m]", note: "The flagship, long context" },
      { label: "Fable", value: "fable[1m]", note: "More capable, more expensive" },
      { label: "Sonnet", value: "sonnet[1m]", note: "Quicker, cheaper" },
      { label: "Haiku", value: "haiku", note: "Fastest, for small things" },
      { label: "Opus plan", value: "opusplan", note: "Plans with Opus, works with Sonnet" },
    ],
  },
  {
    kind: "mode",
    fallback: "Permissions",
    current: "auto",
    choices: [
      { label: "Auto", value: "auto", note: "Approves the ordinary, asks about the rest" },
      { label: "Ask everything", value: "default", note: "Nothing runs unasked" },
      { label: "Plan", value: "plan", note: "Explores and proposes, changes nothing" },
      { label: "Accept edits", value: "acceptEdits", note: "Writes files without asking. Commands still ask", caution: "grants" },
      { label: "Never ask", value: "dontAsk", note: "Refuses anything not already allowed, rather than asking", caution: "neverAsks" },
    ],
  },
  {
    kind: "effort",
    fallback: "Effort",
    choices: [
      { label: "Low", value: "low", note: "Quick, for small things" },
      { label: "Medium", value: "medium" },
      { label: "High", value: "high" },
      { label: "Extra high", value: "xhigh", note: "The usual, for work like this" },
      { label: "Max", value: "max", note: "Slow, and as good as it gets" },
    ],
  },
];

/**
 * What the library answers, for the `@` list in the composer.
 *
 * One was made by this very session, so "this workspace" and the path that
 * copies nothing are both on screen; one is a page with assets beside it, so
 * the zip answer is too; two are shared through a directory; one has no
 * poster yet. The posters are drawings served below — the shape of a page,
 * not a page.
 */
/** What `poster` draws for each, and how many files it is; off the wire. */
const LOOKS = {};
const FILES_IN = {};
const ARTIFACTS = [
  art("a_checkout", "checkout-flow", "Checkout flow", 1, { fromSessionId: "s_1", fromWorkspaceName: "auth refactor", minutes: 12, look: "checkout" }),
  art("a_pricing", "pricing", "Pricing, three tiers", 3, { fromWorkspaceName: "pricing rework", minutes: 120, look: "pricing" }),
  art("a_funnel", "q3-funnel", "Q3 funnel", 2, { mine: false, path: "d/growth/q3-funnel", minutes: 60 * 24, look: "funnel", files: 3 }),
  art("a_onboarding", "onboarding", "Onboarding, five screens", 4, { fromWorkspaceName: "auth cleanup", minutes: 60 * 72, look: "onboarding" }),
  art("a_arch", "firetower-architecture", "Firetower architecture", 5, { fromWorkspaceName: "docs pass", minutes: 60 * 24 * 7, look: "architecture", hasPoster: false }),
  art("a_ledger", "ledger-import", "Ledger import report", 1, { fromWorkspaceName: "ledger import", minutes: 60 * 24 * 14, look: "ledger" }),
  art("a_dashboard", "dashboard", "Dashboard, inbox first", 2, { mine: false, path: "d/design/dashboard", minutes: 60 * 24 * 21, look: "dashboard" }),
];
function art(id, slug, title, version, { minutes = 0, look = "pricing", files = 1, ...over }) {
  LOOKS[id] = look;
  FILES_IN[id] = files;
  return {
    id,
    slug,
    title,
    version,
    versionId: `v_${id}_${version}`,
    bytes: 42_000,
    hasPoster: true,
    mayShare: true,
    mine: true,
    path: `u/kevin/${slug}`,
    fromSessionId: null,
    fromWorkspaceName: null,
    firstSeenLine: null,
    updatedAt: new Date(Date.now() - minutes * 60_000).toISOString(),
    url: `http://localhost:${PORT}/__artifact/${id}`,
    posterUrl: `/api/v1/artifacts/${id}/poster?v=${version}`,
    ...over,
  };
}

/**
 * A poster: the shape of a page in a white 640×400, enough to tell one
 * artifact from the next in a 36px thumbnail — which is all a list asks of
 * it. SVG so there is no image library and no binary in the tree.
 */
function poster(look) {
  const r = (x, y, w, h, fill = "#edeef1", extra = "") => `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="6" fill="${fill}" ${extra}/>`;
  const body = {
    pricing: r(48, 40, 300, 36, "#1c1c1f") + r(48, 96, 440, 18) + [0, 1, 2].map((i) => r(48 + i * 190, 150, 164, 210, i === 1 ? "#fafafb" : "#fff", `stroke="${i === 1 ? "#1c1c1f" : "#e3e3e8"}" stroke-width="3"`)).join(""),
    checkout: r(48, 40, 240, 36, "#1c1c1f") + [0, 1, 2, 3].map((i) => r(48, 100 + i * 52, i % 2 ? 540 : 360, 28)).join("") + r(48, 320, 220, 44, "#1c1c1f"),
    funnel: r(48, 40, 180, 36, "#1c1c1f") + [0.92, 0.7, 0.46, 0.24].map((k, i) => r(48, 110 + i * 64, 544 * k, 40, "#7d95b0")).join(""),
    onboarding: [0, 1, 2, 3, 4].map((i) => r(44 + i * 114, 60, 96, 280, "#fff", 'stroke="#d9d9de" stroke-width="3"')).join(""),
    architecture: r(48, 40, 300, 36, "#1c1c1f") + [0, 1, 2].map((i) => r(60 + i * 200, 170, 150, 80, "#fff", 'stroke="#1c1c1f" stroke-width="3"')).join("") + '<path d="M210 210h50M410 210h50" stroke="#1c1c1f" stroke-width="3"/>',
    ledger: r(48, 40, 260, 36, "#1c1c1f") + [0, 1, 2, 3, 4, 5].map((i) => r(48, 100 + i * 44, i % 2 ? 544 : 460, 24)).join(""),
    dashboard: [0, 1, 2, 3].map((i) => r(48 + (i % 2) * 280, 40 + Math.floor(i / 2) * 170, 264, 150, "#fff", 'stroke="#e3e3e8" stroke-width="3"')).join(""),
  }[look];
  return `<svg xmlns="http://www.w3.org/2000/svg" width="640" height="400" viewBox="0 0 640 400"><rect width="640" height="400" fill="#fff"/>${body}</svg>`;
}

/**
 * The connected subscriptions.
 *
 * **They carry a `path` and real `limits` now**, which they did not: the
 * account sheet never read either, and Usage's Limits section reads both —
 * so with `limits: []` on every account the whole section was correctly
 * drawn as nothing and could not be looked at. The three windows below are
 * the three shapes the section has to handle: a percentage with a reset, a
 * percentage over ninety, and an agent that reports no percentage at all.
 */
/* **`state: "connected"`, and it was `"ready"`.** The control plane only ever
   writes `connected` — `accounts.rs` asserts it in four places — and both
   clients' `usable()` is `enabled && state === "connected" && credentialSet`.
   So every account here was unusable by the rule the real ones pass, and the
   composer's account picker could not offer one of them. `switchable` and
   `canReportLimits` are required on `Account` and were simply missing, which
   drew every plan as one the switcher may not use. */
const ACCOUNTS = [
  { id: "a_1", kind: "ClaudeCode", name: "Acme · Max", mode: "subscription", isDefault: true, enabled: true, state: "connected", revision: 1, credentialSet: true, switchable: true, canReportLimits: true, identity: "kevin@acme.com", path: "u/kevin/perso_01m4anp7",
    limits: [
      { observedAt: new Date(Date.now() - 22 * 60_000).toISOString(), scope: "five_hour", status: "allowed", usedPercent: 68, resetsAt: Math.floor(Date.now() / 1000) + 4320 },
      { observedAt: new Date(Date.now() - 22 * 60_000).toISOString(), scope: "seven_day", status: "allowed", usedPercent: 41, resetsAt: Math.floor(Date.now() / 1000) + 273_600 },
    ] },
  { id: "a_2", kind: "Codex", name: "Acme · Plus", mode: "subscription", isDefault: true, enabled: true, state: "connected", revision: 1, credentialSet: true, switchable: true, canReportLimits: true, identity: "kevin@acme.com", path: "d/platform/acct_01m4anp8",
    limits: [{ observedAt: new Date(Date.now() - 40 * 60_000).toISOString(), scope: "month", status: "allowed", usedPercent: 91, resetsAt: Math.floor(Date.now() / 1000) + 367_200 }] },
  /* Claude Code reports no percentage on this one. The empty space where a
     meter would be is the finding, not a gap to fill. */
  { id: "a_3", kind: "ClaudeCode", name: "Acme · Ops", mode: "subscription", isDefault: false, enabled: true, state: "connected", revision: 1, credentialSet: true, switchable: true, canReportLimits: true, identity: "ops@acme.com", path: "d/ops/acct_01m4anp9",
    limits: [{ observedAt: new Date(Date.now() - 9 * 3_600_000).toISOString(), scope: "account", status: "allowed" }] },
  /* **A selection of more than two, which is the ordinary case and the one
     that fills a sheet.** With one plan to fall back on, the phone's plan
     sheet fits whatever height it is given and a scroller that cannot scroll
     looks exactly like one that can. Four plans is what a person with a
     client's subscription and their own has, and it is the shape that found
     the overflow. */
  { id: "a_4", kind: "ClaudeCode", name: "Northwind · Max", mode: "subscription", isDefault: false, enabled: true, state: "connected", revision: 1, credentialSet: true, switchable: true, canReportLimits: true, identity: "kevin@northwind.com", path: "d/northwind/acct_01m4anpa",
    limits: [{ observedAt: new Date(Date.now() - 6 * 60_000).toISOString(), scope: "five_hour", status: "allowed", usedPercent: 12, resetsAt: Math.floor(Date.now() / 1000) + 9_000 }] },
  /* Refusing right now, so it is below the rule rather than in the order. */
  { id: "a_5", kind: "ClaudeCode", name: "Acme · Research", mode: "subscription", isDefault: false, enabled: true, state: "connected", revision: 1, credentialSet: true, switchable: false, canReportLimits: true, identity: "research@acme.com", path: "d/research/acct_01m4anpb",
    limits: [{ observedAt: new Date(Date.now() - 3 * 60_000).toISOString(), scope: "five_hour", status: "blocked", usedPercent: 100, resetsAt: Math.floor(Date.now() / 1000) + 2_400 }] },
];

/**
 * Which plans a workspace may spend, and what happens when they run out.
 *
 * Nothing answered `/api/v1/workspaces/:id/limit-policy` or
 * `/limit-policy/new-workspace`, so the plan control drew nothing at all —
 * which is indistinguishable from a control that throws. Held in a variable
 * because the sheet writes the mode back and the chip has to show the answer.
 *
 * `a_2` is deliberately **outside** the selection: it is the case the mobile
 * composer used to offer and the server used to refuse.
 */
let POLICY = {
  mode: "smart",
  selection: ["a_1", "a_3", "a_4", "a_5"],
  order: [],
  selections: [{ name: "Acme", accountIds: ["a_1", "a_3", "a_4", "a_5"] }],
  switchingEnabled: true,
  stopped: null,
  hidden: 0,
  revision: 3,
};

/* ── What the fleet spent ─────────────────────────────────────────────
   `/api/v1/consumption` answers the Organisation → Usage pane, and nothing
   in this file answered it before — so the screen could only ever be driven
   into its empty state. Invented, deterministic, and cut the way the real
   handler cuts it: the search narrows the groups and leaves the totals and
   the series alone, which is what makes "nothing matches" keep its chart. */

const USAGE_MODELS = ["claude-sonnet-4-5", "gpt-5.1-codex", "claude-opus-4-1", "kimi-k2-0905", "glm-4.6"];
const USAGE_WEIGHTS = [0.44, 0.24, 0.18, 0.11, 0.03];
const byModel = (tokens) =>
  USAGE_MODELS.map((model, i) => ({ model, tokens: Math.round(tokens * USAGE_WEIGHTS[i]) }));

/** A deterministic wobble, so a reload draws the same chart. */
const wobble = (n) => 0.78 + ((Math.sin(n * 12.9898) * 43758.5453) % 1 + 1) % 1 * 0.5;

const USAGE_TASKS = [
  ["FIRE-412", "Bring the administration screens into the renderer", 9, 31],
  ["FIRE-418", "Serve the renderer from the control plane’s root", 6, 22],
  ["FIRE-407", "Password policy is enforced at the next sign-in", 4, 14],
  ["FIRE-431", "Delete the desktop release pipeline", 5, 17],
  ["FIRE-388", "A workspace names itself from its first turn", 3, 11],
  ["FIRE-396", "A skill bundle can be read a file at a time", 4, 12],
  ["FIRE-414", "Work out what somebody is the last administrator of", 3, 9],
  ["FIRE-409", "Trusted proxy configuration, and the header it trusts", 2, 8],
  /* Work filed against no task at all, and a task whose title did not come
     back — the two unnamed rows the pane has different words for. */
  [null, null, 7, 19],
  ["FIRE-377", null, 2, 6],
  ["FIRE-402", "Offboarding moves a person’s filing before it removes them", 3, 10],
  ["FIRE-425", "Asset caching is re-derived from the embed’s own manifest", 2, 7],
];

const USAGE_PEOPLE = ["kevin", "dana", "priya", "tomas", "marie", "jun", "aleks"];

function usageRows(dimension) {
  if (dimension === "model")
    return USAGE_MODELS.map((m, i) => ({ key: m, name: m, tokens: Math.round(620_000 * USAGE_WEIGHTS[i]) }));
  if (dimension === "person")
    return USAGE_PEOPLE.map((p, i) => ({ key: p, name: p, tokens: Math.round(380_000 * 0.78 ** i) }));
  if (dimension === "subscription")
    return ACCOUNTS.map((a, i) => ({ key: a.id, name: a.name, tokens: Math.round(540_000 * 0.6 ** i) }));
  return USAGE_TASKS.map(([key, name], i) => ({ key, name, tokens: Math.round(214_000 * 0.855 ** i) }));
}

function consumption(params) {
  const dimension = params.get("group") ?? "task";
  const bucket = params.get("bucket") ?? "day";
  const then = params.get("then");
  const find = (params.get("find") ?? "").trim().toLowerCase();
  const limit = Number(params.get("limit") ?? 25);
  const columns = bucket === "day" ? 14 : bucket === "week" ? 13 : 12;

  /* **UTC midnights, because that is what `date_trunc` hands back.** These
     were local midnights, so on any machine west of UTC the mock emitted
     `…T08:00:00Z` and the chart's labels came out right by accident — while a
     real deployment, whose buckets start at `…T00:00:00Z`, labelled every
     column with the day before. A fixture that is kinder than the server is a
     fixture that hides the bug it was built to show. */
  const end = new Date();
  const series = [];
  for (let i = columns - 1; i >= 0; i--) {
    const at = new Date(end);
    if (bucket === "day") at.setUTCDate(at.getUTCDate() - i);
    else if (bucket === "week") at.setUTCDate(at.getUTCDate() - i * 7);
    else at.setUTCMonth(at.getUTCMonth() - i);
    at.setUTCHours(0, 0, 0, 0);
    const weekend = bucket === "day" && (at.getDay() === 0 || at.getDay() === 6);
    const trend = 0.55 + 0.75 * ((columns - i) / columns);
    series.push({ start: at.toISOString(), models: byModel(Math.round((weekend ? 0.26 : 1) * trend * wobble(i) * 290_000)) });
  }

  const tokens = series.reduce((a, c) => a + c.models.reduce((x, m) => x + m.tokens, 0), 0);
  const totals = {
    inputTokens: Math.round(tokens * 0.14), outputTokens: Math.round(tokens * 0.03),
    cacheReadTokens: Math.round(tokens * 0.77), cacheWriteTokens: Math.round(tokens * 0.06),
    cacheWrite1hTokens: Math.round(tokens * 0.04), cacheWrite5mTokens: Math.round(tokens * 0.02),
    tokens, costUsd: null, pricedRows: 300, rows: 1420, unreportedTurns: 38,
    turns: 1284, conversations: 173, workspaces: 96, people: 9, tasks: 41,
  };

  /* The search narrows the groups and nothing else, exactly as the handler
     does — `consumption_where()` carries the period and the scope and the
     find clause is added by the groups query alone. */
  let rows = usageRows(dimension);
  if (find) rows = rows.filter((r) => `${r.name ?? ""} ${r.key ?? ""}`.toLowerCase().includes(find));

  const groups = rows.slice(0, limit).map((r, i) => {
    const [, , workspaces = 2, conversations = 6] = USAGE_TASKS[i] ?? [];
    const group = {
      key: r.key, name: r.name, tokens: r.tokens, models: byModel(r.tokens),
      costUsd: null, pricedRows: 0, rows: 20, turns: conversations * 7, conversations,
      workspaces, people: 1 + (i % 5), tasks: workspaces,
      firstAt: series[0].start, lastAt: series[series.length - 1].start,
    };
    if (then && then !== dimension) {
      /* `FIRE-377` has nothing under it, so the "nothing to break this down
         by" line is reachable rather than theoretical. */
      const kids = r.key === "FIRE-377" ? [] : then === "model"
        ? USAGE_MODELS.map((m, n) => ({ key: m, name: m, tokens: Math.round(r.tokens * USAGE_WEIGHTS[n]) }))
        : USAGE_PEOPLE.slice(0, workspaces >= 5 ? 7 : 4).map((p, n) => ({ key: p, name: p, tokens: Math.round(r.tokens * 0.42 / (n + 1)) }));
      group.children = kids.map((k) => ({
        ...k, models: byModel(k.tokens), costUsd: null, pricedRows: 0, rows: 4,
        turns: 0, conversations: 0, workspaces: 0, people: 0, tasks: 0,
      }));
    }
    return group;
  });

  const over = rows.length - groups.length;
  return {
    totals, series, groups, groupCount: rows.length,
    rest: over > 0 ? { key: null, name: null, tokens: Math.round(tokens * 0.31), models: [], costUsd: null, pricedRows: 0, rows: 0, turns: 0, conversations: 0, workspaces: 0, people: 0, tasks: 0 } : null,
  };
}

const say = (item, text) => [
  { lineNo: 0, type: "ItemStarted", item, kind: "AssistantMessage", title: null, task: null },
  { lineNo: 0, type: "ContentDelta", item, stream: "Content", delta: text },
  { lineNo: 0, type: "ItemCompleted", item, status: "Completed" },
];
const asked = (item, text) => [
  { lineNo: 0, type: "ItemStarted", item, kind: "UserMessage", title: null, task: null },
  { lineNo: 0, type: "ContentDelta", item, stream: "Content", delta: text },
  { lineNo: 0, type: "ItemCompleted", item, status: "Completed" },
];

/**
 * Which scene the mock is playing, set by `/__scene`.
 *
 * `subagent` is the state a backgrounded subagent leaves behind: the turn has
 * ended, and the thing it handed work to has not reported. The session is
 * still working, and the transcript has to say so — see `Delegated`.
 */
let scene = "default";

/**
 * **How far the cloud purchase has got**, which is the only state in this
 * mock that a scene does not set outright.
 *
 * `null` is a fresh signup in no organisation. `"unpaid"` is after step 1 —
 * the organisation and the membership exist and nothing has been paid for,
 * which is `mustSubscribe`. `"paid"` is after the subscription is recorded.
 * It is here rather than in the scene because it is a sequence somebody
 * walks, not a state to be dropped into, and the whole point of driving the
 * flow is that each step moves the one behind it.
 */
let bought = null;
/**
 * Where the app is served, so the checkout hand-off can point back at its
 * own return address and the Stripe round trip stays inside this machine.
 */
const APP_ORIGIN = process.env.APP_ORIGIN ?? "http://localhost:5273";
/** This mock's own address, which stands in for the payment provider's. */
const SELF_ORIGIN = process.env.SELF_ORIGIN ?? `http://localhost:${PORT}`;
/** Whether `complete_setup` has run, which is what `ready` does last. */
let finished = false;

/** A tool call a subagent made, which belongs on its rail and not the main one. */
const delegated = (item, kind, title, task) => [
  { lineNo: 0, type: "ItemStarted", item, kind, title, task },
  { lineNo: 0, type: "ItemCompleted", item, status: "Completed" },
];

/**
 * A turn that handed work to a subagent and ended before it came back.
 *
 * Three delegated commands on purpose: enough to fold into a "ran 3 commands"
 * group, which is exactly how the leak used to show up on the main rail.
 */
const subagent = (reported) => [
  { lineNo: 0, type: "SessionConfigured", model: "claude-opus-5", mode: "acceptEdits", tools: [], commands: [] },
  { lineNo: 1, type: "TurnStarted", turn: "t_1" },
  ...asked("i_1", "Audit every UI surface that shows session status, across desktop and mobile."),
  ...say("i_2", "That is a wide sweep across two clients, so I'll hand it to a subagent and carry on here."),
  {
    lineNo: 10,
    type: "ItemStarted",
    item: "call_1",
    kind: "SubagentCall",
    title: "sent",
    task: null,
  },
  { lineNo: 11, type: "ItemUpdated", item: "call_1", data: { description: "Audit subagent UI surfaces" } },
  {
    lineNo: 12,
    type: "TaskStarted",
    task: "task_1",
    item: "call_1",
    description: "Audit subagent UI surfaces",
    agent: "Explore",
  },
  ...delegated("d_1", "CommandExecution", "ran ls desktop/src/ui mobile/src/ui", "task_1"),
  ...delegated("d_2", "CommandExecution", "ran grep -rn SessionStatus desktop/src", "task_1"),
  ...delegated("d_3", "CommandExecution", "ran grep -rn BEAT_TONE mobile/src", "task_1"),
  ...delegated("d_4", "FileRead", "read desktop/src/api/view.ts", "task_1"),
  { lineNo: 20, type: "TaskProgress", task: "task_1", detail: "Reading desktop/src/api/view.ts" },
  // The turn ends here. The subagent does not.
  { lineNo: 40, type: "TurnCompleted", turn: "t_1", status: "Completed", usage: null },
  ...(reported
    ? [
        {
          lineNo: 41,
          type: "TaskCompleted",
          task: "task_1",
          status: "Completed",
          summary:
            "Seven surfaces read `SessionStatus`. Two of them — `Signal` and `Blocks` — draw the resting tick, and neither consults in-flight tasks.",
        },
        { lineNo: 42, type: "ItemCompleted", item: "call_1", status: "Completed" },
      ]
    : []),
];

/**
 * A transcript several screens tall, in the three states its scroller behaves
 * differently in.
 *
 * `pinned.mjs` measures what happens to `scrollTop` when somebody scrolls up,
 * and the measurement needs three things no other scene here has: a body far
 * taller than the viewport, a turn that is still open, and a question nobody
 * has answered. `how` picks which:
 *
 *   `scroll-idle`     the turn finished — nothing in `Chat.tsx` is watching
 *   `scroll-working`  the turn is open, so the per-frame pin is running
 *   `scroll-asking`   the turn is open *and* a question is on screen, which is
 *                     the state the report is about: `UserInputRequested`
 *                     never clears `working`, so the pin runs for as long as
 *                     the question goes unanswered rather than for the
 *                     seconds of a stream
 *
 * Twenty exchanges of real-length prose, because what is being measured is a
 * scroll offset and a transcript that fits on one screen has none.
 */
const TALK = [
  ["The signing key rotated. Move session tokens onto the new one, in the web app and the API both.",
   "I've read `web/src/auth/session.ts` and `api/src/tokens.rs`. They share the key id but not the code that reads it, so this is two changes that have to land together.\n\nStarting with the API, since the web app follows whatever it accepts."],
  ["Does the old key have to keep working?",
   "For as long as the longest-lived token signed with it, yes. The refresh window is fourteen days, so the verifier has to accept both key ids until the last of those expires and only the signer moves immediately.\n\nThat is the whole shape of the change: one signer, two verifiers."],
  ["Fine. Do that.",
   "Done in `api/src/tokens.rs`. `verify` now walks a list of keys oldest-last and returns which one matched, so a token signed with the retired key is still good and the metric can say how many of those are left.\n\nThe signer takes the first entry and nothing else."],
  ["What does the web app have to do?",
   "Less than I expected. It never reads the key — it reads the key *id* out of the token header to decide which cached public key to check against, and that lookup is already a map.\n\nSo the only change there is the fetch that fills the map: it asked for one key and now asks for the set."],
  ["Is the key set cached anywhere that will go stale?",
   "Two places. The service worker holds a copy for offline verification and the edge config holds another for the redirect check. The service worker's expires in an hour, which is fine. The edge config does not expire at all, which is not.\n\nI'll make the edge read go through the same fetch rather than hold its own copy."],
  ["Go on.",
   "That removed the second copy entirely. `edge/verify.ts` now imports the same `keys()` the app uses and the config entry is gone, so there is one fetch, one cache and one expiry rather than three of each.\n\nThe redirect check got about forty lines shorter as a result."],
  ["Any tests covering the two-verifier case?",
   "None, which is why I wrote four. A token signed with the retired key verifies; one signed with a key that was never in the set does not; the signer never picks a retired key however the list is ordered; and the fourteen-day boundary is checked from both sides.\n\nThe fourth is the one that would have caught the bug this change is for."],
  ["What was the bug?",
   "The original rotation dropped the old key the moment the new one landed, so every session older than that deploy was signed with a key nothing would accept any more. Everybody was signed out at once and the only way back in was a fresh login.\n\nThat is what the fourteen-day overlap is for."],
  ["Does anything else read tokens?",
   "The worker transport does, and it was the one I nearly missed: it verifies the token it was handed before it opens a shell, and it had its own copy of the verify code rather than calling into the crate.\n\nTwo copies of a verifier is how a rotation half-lands."],
  ["Fix that too.",
   "`crates/ft-worker/src/auth.rs` now calls `ft_core::tokens::verify` and its local copy is gone. The signatures differed slightly — the worker's returned a bool and the crate's returns which key matched — so three call sites moved with it."],
  ["Is there anything that signs tokens outside the API?",
   "The install script does, for the first-run bootstrap token, and it shells out to `openssl` rather than using the crate at all. It will keep working because it reads the key file the signer reads, but it hardcodes the key id.\n\nI have left it alone and written the line down; changing the installer in the same change as the verifier is how both get reverted together."],
  ["Agreed, leave it. What is left?",
   "The metric and the runbook. `tokens_verified_total` wants a `key_id` label so somebody can actually watch the old key drain, and the rotation runbook still says *replace the key* where it now has to say *prepend the key*.\n\nBoth are small and neither is code anybody calls."],
  ["Do the metric, skip the runbook — I'll write that.",
   "The label is in. It is the key id and not the key, and it is the *matched* id rather than the requested one, so the graph answers how many sessions are still on the retired key rather than how many asked about it."],
  ["Show me what the graph would say today.",
   "Against the fixture set, 0.4% of verifies match the retired key and all of them are refresh calls rather than API calls — which is what you would expect four days in, because an active session re-signs on every refresh and only an idle one still carries the old signature.\n\nIt should reach zero on day fourteen rather than tapering."],
  ["Why not tapering?",
   "Because nothing re-signs an idle session. It sits on the old key until somebody opens the tab, at which point it either refreshes or it has expired. So the curve is flat and then it falls off the end.\n\nIf it tapers at all, something is re-signing without a request, and that would be worth knowing."],
  ["Right. Is the deploy order sensitive?",
   "Verifier first, signer second, and there is a window between them where it does not matter — a verifier that accepts both keys is safe against a signer that only uses the old one. The other order is not: a signer on the new key against a verifier that has never heard of it signs tokens nothing accepts.\n\nSo: API verify, then edge, then signer."],
  ["Is that written down anywhere a deploy would read?",
   "Only in the commit message, which is the wrong place. I have put it at the top of the runbook section you said you would write, as three lines and nothing else, so that it is in the file even if the prose around it changes."],
  ["Good. Run the suite.",
   "`just test` is green — 1,284 tests, 41 seconds. The four new ones are in `api/src/tokens.rs` and the three that moved with the worker's verifier pass unchanged.\n\n`just gen-check` is clean too; nothing in this change touched a handler signature."],
  ["Anything you are unsure about?",
   "One thing. The service worker's hour-long cache means a client can hold a key set that predates a rotation for up to an hour, and during that hour a token signed with the newest key will fail *offline* verification and fall back to the network.\n\nThat is the correct behaviour and it is also invisible, so if somebody reports a slow first load after a rotation, that is what it is."],
  ["Note it and we're done.",
   "Noted in `web/src/auth/session.ts` next to the cache, where somebody debugging that will be reading.\n\nThat is the change: one signer, a verifier that accepts the set, one cache instead of three, and a label that says when the old key is finally unused."],
];

const QUESTIONS = [
  {
    header: "Retire the key",
    question: "When should the retired key stop being accepted?",
    multiSelect: false,
    options: [
      { label: "Day fourteen, on a timer", description: "The refresh window closes and the key goes, whether or not anything is still using it." },
      { label: "When the metric reads zero", description: "Watch `tokens_verified_total{key_id}` and remove it by hand once nothing matches." },
      { label: "Leave it in", description: "Keep accepting it indefinitely. Costs one extra verify on a miss and nothing else." },
    ],
  },
];

const scrolling = (how) => [
  { lineNo: 0, type: "SessionConfigured", model: "claude-opus-5", mode: "acceptEdits", tools: [], commands: [] },
  { lineNo: 1, type: "TurnStarted", turn: "t_1" },
  ...TALK.flatMap(([mine, theirs], i) => [...asked(`u_${i}`, mine), ...say(`a_${i}`, theirs)]),
  /* The turn only ends in the idle state. Left open, `working` stays true —
     which is the whole point of the other two. */
  ...(how === "idle" ? [{ lineNo: 900, type: "TurnCompleted", turn: "t_1", status: "Completed", usage: null }] : []),
  /* Requested and never resolved: the card stays on screen. */
  ...(how === "asking" ? [{ lineNo: 901, type: "UserInputRequested", req: "req_1", questions: QUESTIONS }] : []),
];

/**
 * The Codex scenes, normalised by the real thing.
 *
 * Not written by hand: `crates/ft-core/tests/streams/codex_subagent.ndjson` is
 * app-server output checked against the installed binary's own schema, and
 * these are what `CodexNormaliser` makes of it. So this photographs the actual
 * Codex path rather than a drawing of it.
 */
const CODEX = JSON.parse(readFileSync(new URL("./codex-events.json", import.meta.url), "utf8"));
const CODEX_DONE = JSON.parse(
  readFileSync(new URL("./codex-events-done.json", import.meta.url), "utf8"),
);

const conversation = () => ({
  lastLine: 42,
  events:
    /* `scroll-idle`, `scroll-working`, `scroll-asking` — see `scrolling`. */
    scene.startsWith("scroll-")
      ? scrolling(scene.slice("scroll-".length))
    : scene === "subagent"
      ? subagent(false)
      : scene === "subagent-done"
        ? subagent(true)
        : scene === "codex"
          ? CODEX
          : scene === "codex-done"
            ? CODEX_DONE
            : [
    { lineNo: 0, type: "SessionConfigured", model: "claude-opus-5", mode: "acceptEdits", tools: [], commands: [] },
    { lineNo: 1, type: "TurnStarted", turn: "t_1" },
    ...asked("i_1", "The signing key rotated. Move session tokens onto the new one, in the web app and the API both."),
    ...say(
      "i_2",
      "I've read `web/src/auth/session.ts` and `api/src/tokens.rs`. They share the key id but not the code that reads it, so this is two changes that have to land together.\n\nStarting with the API, since the web app follows whatever it accepts.",
    ),
    /* **What the turn cost, and how full the window got.** `usage: null` on
       every turn here meant the composer's context strip had nothing to draw
       and drew nothing, which is the same picture as a strip that throws.
       `contextUsed` is input plus both kinds of cache plus what it wrote,
       which is the number somebody deciding whether a session has room is
       actually looking at. */
    {
      lineNo: 40,
      type: "TurnCompleted",
      turn: "t_1",
      status: "Completed",
      usage: {
        inputTokens: 18_204,
        outputTokens: 2_911,
        cacheReadTokens: 96_400,
        cacheWriteTokens: 8_830,
        contextUsed: 126_345,
        contextWindow: 200_000,
        costUsd: 0.42,
        durationMs: 41_200,
      },
    },
              ],
});

/**
 * A diff the size of a real day's work, for looking at what the inspector
 * costs to draw.
 *
 * `FT_MOCK_DIFF=<files>x<lines>` — so `FT_MOCK_DIFF=12x900` is twelve files of
 * nine hundred changed lines each. Off unless asked for, because every other
 * scene here wants the empty sheet.
 */
const BIG = (() => {
  const asked = process.env.FT_MOCK_DIFF;
  if (!asked) return null;
  const [files, lines] = asked.split("x").map(Number);
  return { files: files || 12, lines: lines || 900 };
})();

/* An agent that is still working changes the diff under the poll, which is the
   state the app was reported slow in. `FT_MOCK_DIFF_CHURN=1` moves one line
   every answer, so no two responses are equal. */
let churn = 0;

/** What `ft_core::MOST_OF_A_PATCH` cuts a single file's patch to. */
const MOST_OF_A_PATCH = 256 * 1024;

const bigDiff = (namesOnly = false) => {
  if (!BIG) return [];
  if (process.env.FT_MOCK_DIFF_CHURN) churn++;
  const out = [];
  for (let f = 0; f < BIG.files; f++) {
    const path = `web/src/auth/module-${String(f).padStart(2, "0")}.ts`;
    const body = [`diff --git a/${path} b/${path}`, `index 1111111..2222222 100644`, `--- a/${path}`, `+++ b/${path}`];
    let added = 0;
    let removed = 0;
    // Hunks of forty, the way a rewrite of a file actually prints.
    for (let h = 0; h * 40 < BIG.lines; h++) {
      const at = h * 44 + 1;
      body.push(`@@ -${at},42 +${at},42 @@ export function signingKey(id: string) {`);
      for (let i = 0; i < 40 && h * 40 + i < BIG.lines; i++) {
        const n = h * 40 + i;
        if (n % 5 === 0) {
          body.push(`-  const legacy = keyring.lookup(id, { generation: ${n} });`);
          removed++;
        }
        body.push(`+  const key = await keyring.current(id, { generation: ${n + churn}, rotateAfter: 30 });`);
        added++;
        body.push(`   return sign(payload, key, { alg: "EdDSA", kid: id, line: ${n} });`);
      }
    }
    // `namesOnly` is what the file tree asks for: the counts and whether the
    // file is new, and not one byte of hunk. Everything else is cut the way
    // the control plane cuts it, on a line boundary, so the client's own
    // "there is more of this" state is reachable here.
    const whole = `${body.join("\n")}\n`;
    const cut = whole.length > MOST_OF_A_PATCH;
    const patch = cut ? whole.slice(0, whole.lastIndexOf("\n", MOST_OF_A_PATCH) + 1) : whole;
    out.push({
      path,
      patch: namesOnly ? "" : patch,
      added,
      removed,
      fresh: f % 2 === 1,
      truncated: namesOnly ? false : cut,
    });
  }
  return out;
};

/**
 * The JSON a write arrived with.
 *
 * Eight call sites in here inline this same promise; this is the one the
 * environment routes use rather than a ninth copy.
 */
const read = (req) =>
  new Promise((done) => {
    let raw = "";
    req.on("data", (c) => (raw += c));
    req.on("end", () => done(raw ? JSON.parse(raw) : {}));
  });

const json = (res, body, status = 200) => {
  res.writeHead(status, {
    "content-type": "application/json",
    "access-control-allow-origin": "*",
    "access-control-allow-headers": "*",
    "access-control-allow-methods": "*",
  });
  res.end(JSON.stringify(body));
};

const server = createServer(async (req, res) => {
  const url = new URL(req.url, `http://localhost:${PORT}`);
  const path = url.pathname;
  if (req.method === "OPTIONS") return json(res, {});

  // Back to a workspace that has just come up, so a second scene can be
  // photographed without restarting the process.
  /* **The payment page, as one button on another origin.** What a real
     provider adds between the two is a card form; what matters to the flow
     is that leaving and coming back is a document load, and that the return
     address is the one the client asked for. */
  if (path === "/__checkout") {
    res.writeHead(200, { "content-type": "text/html" });
    return res.end(
      `<!doctype html><meta charset="utf-8"><title>Payment</title>` +
        `<body style="font:16px system-ui;padding:3rem">` +
        `<h1>Stand-in payment page</h1><p>Another origin, as the provider is.</p>` +
        `<a id="pay" href="${APP_ORIGIN}/#/organisation/paid">Pay</a>` +
        `<script>setTimeout(()=>{location.href=document.getElementById("pay").href},150)</script>`,
    );
  }

  /* **A euro catalogue, for driving the currency seam.** Not a scene: the
     product has one currency per deployment and a scene offering two would
     be a state it does not have. This flips the general shapes only, so the
     seat price (Stripe's, a client constant) and the machine price (the
     supplier's) can be seen disagreeing on one screen — which is the only
     arrangement in which either can be seen following the other. */
  if (path === "/__eur") {
    for (const sh of SHAPES) if (sh.kind === "general") sh.pricePerMonth.currency = "EUR";
    return json(res, { detail: "the catalogue prices in euros" });
  }

  if (path === "/__reset") {
    scene = url.searchParams.get("scene") ?? "default";
    /* The purchase walks forward, so a scene change rewinds it. */
    bought = null;
    finished = false;
    checkouts = START();
    PEOPLE = PEOPLE_START();
    COLLEAGUES = COLLEAGUES_START();
    ORG.name = "Acme";
    telemetry = true;
    TEAMS = TEAMS_START();
    TEAM_MEMBERS = TEAM_MEMBERS_START();
    GRANTS = GRANTS_START();
    DIRECTORIES = DIRECTORIES_START();
    FILED = FILED_START();
    EXCEPTIONS = EXCEPTIONS_START();
    SECRETS.held = SECRETS_HELD_START();
    pinned = null;
    repoDefaults = {};
    /* Null rather than rebuilt here, so both are read against the scene the
       line above has just set. */
    connectedProviders = null;
    importedRepos = null;
    return json(res, { detail: `back to three, playing ${scene}` });
  }

  /**
   * The five states every list has, driven on the repositories list.
   *
   * Criterion 49 asks for empty, loading, error, refused and server-dark on
   * every pane, and until now the mock could produce exactly one of them.
   * Empty is a scene on the route itself; dark is simply an address nothing
   * answers on; these are the other three.
   */
  if (path === "/api/v1/environments" && scene === "environments-error") {
    return json(res, { code: "ActionFailed", message: "the control plane refused: upstream timed out" }, 500);
  }

  /* **Starting the first session**, which is the last thing the onboarding
     does and the only place `answers.accountId` is spent. It fell through
     to `path in routes` as well, so a write came back as the dashboard's
     *list* and `finish` could not tell a started session from a refused
     one. It answers with the row it made, as the server does. */
  if (req.method === "POST" && path === "/api/v1/sessions") {
    const body = await read(req);
    return json(res, {
      id: `w_new`,
      workspaceId: "wm_new",
      number: 999,
      name: body.name,
      title: body.name,
      status: "Working",
      agent: body.agent,
      accountId: body.accountId ?? null,
      repos: body.repos ?? [],
      createdAt: new Date().toISOString(),
    });
  }

  /* ── Connecting an agent account, which the route table was answering ──
     `POST /agent-accounts` and `PUT /agent-accounts/{id}` both fell through
     to `path in routes`, and that lookup has no method in it — so creating
     an account came back as **the GET fixture**, an array. `row.id` was
     therefore `undefined`, and the device-code request that follows it went
     out with `accountId: undefined`. A write that answers with somebody
     else's list is worse than a 404: the client carries on.

     This is the hazard the comment above the limit-policy routes names, and
     it is why these sit above the table rather than in it. */
  if (req.method === "POST" && path === "/api/v1/agent-accounts") {
    const body = await read(req);
    return json(res, {
      id: `acct_${Date.now()}`,
      kind: body.kind,
      name: body.name,
      mode: body.mode ?? "subscription",
      isDefault: false,
      enabled: true,
      state: body.secret ? "connected" : "needsSignIn",
      revision: 1,
      credentialSet: !!body.secret,
      switchable: true,
      canReportLimits: true,
      identity: body.secret ? "kevin@acme.com" : null,
      limits: [],
    });
  }
  if (req.method === "PUT" && /^\/api\/v1\/agent-accounts\/[^/]+$/.test(path)) {
    const body = await read(req);
    return json(res, { id: path.split("/")[4], ...body, revision: 2 });
  }
  /* The agent's own device code. `ft-server`'s `/agents/{kind}/login`, which
     answers as soon as there is a code to show. */
  if (req.method === "POST" && /^\/api\/v1\/agents\/[^/]+\/login$/.test(path)) {
    return json(res, { userCode: "WDJB-MJHT", verificationUri: "https://auth.openai.com/device" });
  }

  /* **A host that will not answer about its repositories**, which is a
     different screen from one with none and was not reachable from here.
     Both of those drew the same empty box in the onboarding's `code` step
     until somebody connected GitHub on production and reported it. */
  if (/^\/api\/v1\/providers\/[^/]+\/repos$/.test(path) && scene === "remote-repos-error") {
    return json(res, { code: "ActionFailed", message: "GitHub refused: the token has expired" }, 500);
  }

  /* **Importing one**, which is what the onboarding's *Use this one* does
     and what `Repos.tsx`'s Import button does. The mock 404'd it, so the
     one write that turns a row on GitHub into something a session can be
     started against had never been made here. */
  if (req.method === "POST" && path === "/api/v1/repos") {
    const body = await read(req);
    if (scene === "import-refused") {
      return json(res, { code: "ActionFailed", message: "that repository could not be reached" }, 500);
    }
    /* **The first lands and the rest refuse**, which is the state the
       `code` step gained when it started importing a selection rather than
       one row. *All of them failed* and *some of them failed* are different
       screens and different next presses: what landed stays imported, and
       pressing the button again must reuse those rows rather than ask for
       them twice. A scene that refuses everything cannot show either. */
    if (scene === "import-refused-after-one" && nowImported().length > IMPORTED_START().length) {
      return json(res, { code: "ActionFailed", message: "github.com refused: repository not found" }, 500);
    }
    const row = {
      id: `r_${(body.slug ?? "new").replace(/[^a-z0-9]+/gi, "_")}`,
      slug: body.slug,
      remote: body.remote,
      defaultBranch: body.defaultBranch ?? "main",
      connectionId: body.provider ?? null,
      env: [],
    };
    nowImported().push(row);
    return json(res, row);
  }

  if (path === "/api/v1/repos") {
    if (scene === "slow-repos") await new Promise((r) => setTimeout(r, 30_000));
    if (scene === "repos-error") {
      return json(res, { code: "ActionFailed", message: "the control plane refused: upstream timed out" }, 500);
    }
    if (scene === "repos-denied") {
      return json(res, { code: "Forbidden", message: "you may not read this organisation's repositories" }, 403);
    }
  }

  /* The library failing, which is a different sentence from the library being
     empty — "we could not ask" against "there are none". A picker that says
     the second when the first is true is the empty state that costs the most
     trust, so both have to be reachable from here. `throws` is the other half:
     the right path answering with the wrong shape. */
  if (path === "/api/v1/skills" && scene === "skills-error") {
    return json(res, { code: "ActionFailed", message: "the control plane refused: upstream timed out" }, 500);
  }

  /**
   * The environment writes, held in memory so a screen driven here changes.
   *
   * Everything the editor does, because a Save that answers 404 draws a
   * refusal over a screen somebody is trying to photograph. The paste takes
   * `dotenv` as text and reads the names out of it the way the server does —
   * **names only**, which is the whole of what a read gives back.
   */
  const env_one = /^\/api\/v1\/environments\/([^/]+)$/.exec(path);
  if (env_one) {
    const it = ENVIRONMENTS.find((e) => e.id === env_one[1]);
    if (!it) return json(res, { code: "NotFound", message: "no such environment" }, 404);
    if (req.method === "PATCH") {
      const body = await read(req);
      Object.assign(it, {
        name: body.name ?? it.name,
        setup: body.setup ?? null,
        envFile: body.envFile ?? null,
      });
      return json(res, it);
    }
    if (req.method === "DELETE") {
      ENVIRONMENTS.splice(ENVIRONMENTS.indexOf(it), 1);
      res.writeHead(204, { "access-control-allow-origin": "*" });
      return res.end();
    }
  }

  const env_repos = /^\/api\/v1\/environments\/([^/]+)\/repos$/.exec(path);
  if (env_repos && req.method === "PUT") {
    const it = ENVIRONMENTS.find((e) => e.id === env_repos[1]);
    if (!it) return json(res, { code: "NotFound", message: "no such environment" }, 404);
    it.repos = (await read(req)).repos ?? [];
    return json(res, it);
  }

  /**
   * `PUT .../variables` — the set, typed or pasted, in one write.
   *
   * **All-or-nothing**, so a refusal stores nothing: the refusals are
   * collected, joined, and returned, and only a clean set is kept. The names
   * are read the way `ft_core::dotenv::parse` reads them — this is the mock's
   * approximation of it, enough to drive the screen, and the names are all the
   * screen ever sees. It answers the updated environment.
   */
  const env_vars = /^\/api\/v1\/environments\/([^/]+)\/variables$/.exec(path);
  if (env_vars && req.method === "PUT") {
    const it = ENVIRONMENTS.find((e) => e.id === env_vars[1]);
    if (!it) return json(res, { code: "NotFound", message: "no such environment" }, 404);
    const body = await read(req);
    const keeping = [];
    const refused = [];
    for (const v of body.variables ?? []) {
      if (/^[A-Za-z_][A-Za-z0-9_]*$/.test(v.name)) keeping.push(v.name);
      else refused.push(`\`${v.name}\` can't contain that — names are letters, digits and \`_\``);
    }
    String(body.dotenv ?? "")
      .split(/\r?\n/)
      .forEach((raw, at) => {
        const line = raw.trim();
        if (!line || line.startsWith("#")) return;
        const bare = line.startsWith("export ") ? line.slice(7).trimStart() : line;
        const eq = bare.indexOf("=");
        if (eq < 0) return refused.push(`line ${at + 1}: no \`=\` in \`${bare}\``);
        const name = bare.slice(0, eq).trim();
        if (/^[A-Za-z_][A-Za-z0-9_]*$/.test(name)) keeping.push(name);
        else refused.push(`line ${at + 1}: \`${name}\` is not a name a shell would take`);
      });
    if (refused.length) {
      return json(res, { code: "InvalidRequest", message: refused.join("; ") }, 400);
    }
    if (!keeping.length) return json(res, { code: "InvalidRequest", message: "nothing to store" }, 400);
    for (const name of keeping) if (!it.variables.includes(name)) it.variables.push(name);
    return json(res, it);
  }

  /* `PUT .../variables/{name}` with `{ value }` — one at a time, and the one
     that refuses an empty value. */
  const env_var = /^\/api\/v1\/environments\/([^/]+)\/variables\/([^/]+)$/.exec(path);
  if (env_var) {
    const it = ENVIRONMENTS.find((e) => e.id === env_var[1]);
    if (!it) return json(res, { code: "NotFound", message: "no such environment" }, 404);
    const name = decodeURIComponent(env_var[2]);
    if (req.method === "PUT") {
      await read(req);
      if (!it.variables.includes(name)) it.variables.push(name);
      res.writeHead(204, { "access-control-allow-origin": "*" });
      return res.end();
    }
    if (req.method === "DELETE") {
      it.variables = it.variables.filter((n) => n !== name);
      res.writeHead(204, { "access-control-allow-origin": "*" });
      return res.end();
    }
  }

  const project_env = /^\/api\/v1\/projects\/([^/]+)\/environment$/.exec(path);
  if (project_env && (req.method === "PUT" || req.method === "DELETE")) {
    /* No projects fixture here yet, so this answers the shape rather than
       holding one: a `Project` back from the select, nothing from the
       deselect. Enough for the screen that reads it; the project page itself
       cannot be driven against this mock at all. */
    if (req.method === "DELETE") {
      res.writeHead(204, { "access-control-allow-origin": "*" });
      return res.end();
    }
    const body = await read(req);
    return json(res, {
      id: project_env[1],
      name: "Ledger rounding",
      path: "d/backend/ledger_rounding",
      workspaces: 4,
      mayWrite: true,
      environmentId: body.environmentId,
      createdAt: "2026-12-01T09:00:00Z",
      updatedAt: new Date().toISOString(),
    });
  }

  if (req.method === "POST" && path === "/api/v1/environments") {
    const body = await read(req);
    const made = {
      id: `env_${ENVIRONMENTS.length + 1}`,
      path: `${body.directoryId ? "d/backend" : "u/kevin"}/${String(body.name).toLowerCase().replace(/[^a-z0-9]+/g, "_")}`,
      name: body.name,
      setup: null,
      envFile: null,
      repos: [],
      variables: [],
      projects: 0,
      mayAdminister: true,
      createdAt: new Date().toISOString(),
      updatedAt: new Date().toISOString(),
    };
    ENVIRONMENTS.push(made);
    return json(res, made);
  }

  if (req.method === "POST" && path === "/api/v1/updates/plan") return json(res, PLAN);

  /* Signing in, so the first-run flow can be walked end to end rather than
     stopping at the password field. `locked` hands back the temporary
     password case, which is the one `Gate` and `ReplacePassword` exist for. */
  if (req.method === "POST" && path === "/api/v1/auth/login") {
    return json(res, { token: "tok", user: { ...USER, mustChangePassword: scene === "locked" } });
  }
  if (req.method === "POST" && (path === "/api/v1/setup/organization" || path === "/api/v1/setup/complete")) {
    if (path.endsWith("organization")) scene = "setup-done";
    /* **What `ready` does last, and what makes the self-hoster's finishing
       screen unreachable on cloud.** Once this has run, `/setup` answers
       `completed: true`, `useGate().setup` is false, and the flow is behind
       them. It is the same call `Setup.tsx` makes; nothing about that
       changed. */
    if (path.endsWith("complete")) finished = true;
    return json(res, { detail: "done" });
  }

  /* ── The cloud purchase, in `purchase.ts`'s order ──────────────────────
     Four calls, and the hand-off in the middle is the only part of the flow
     that leaves this origin. The checkout URL points back at the app's own
     return address, so the round trip is local and can be driven: what a
     real provider adds is a card form between the two, and `Held` is what
     carries the answers across either way. */
  if (req.method === "POST" && path === "/api/v1/organizations/for-me") {
    /* **`api::selling::register_my_organisation`'s three cases, in its
       order**, because this one decides whether a screen is a dead end and
       a mock that guesses at it answers the wrong question.
       `[] => None` creates; an administrator of exactly one organisation
       that is not the installation's is *healed* rather than refused, which
       is what a retry after an interrupted registration does; everything
       else — a member, or more than one membership — is
       `ALREADY_IN_AN_ORGANISATION`. */
    if (MEMBER_SCENES.includes(scene)) {
      return json(
        res,
        { code: "InvalidRequest", message: "You are already in an organisation." },
        400,
      );
    }
    /* The heal: the organisation already written by an interrupted
       purchase, handed back rather than duplicated. */
    /* **What they called it is what it is called from here on**, which the
       fixture used to drop: it answered `ORG.name` whatever was sent, so
       `/auth/me` kept saying *Acme* about an organisation somebody had just
       named in a form. Nothing noticed, because nothing read the name back
       off the server — and a resumed flow does, since the held blob that
       used to carry it is spent by then. `__reset` puts it back. */
    const named = await read(req);
    if (typeof named?.name === "string" && named.name.trim()) ORG.name = named.name.trim();
    bought = bought ?? "unpaid";
    return json(res, { orgId: ORG.id, name: ORG.name });
  }
  const checkout = /^\/api\/v1\/organizations\/([^/]+)\/checkout-session$/.exec(path);
  if (req.method === "POST" && checkout) {
    /* **An organisation that is already paid for cannot be sent to pay
       again**, which is Firetower Cloud's refusal and not this mock's
       invention: `409 already_subscribed` upstream, which
       `api::selling::translate` passes through as a 400 carrying the
       sentence. Pinned byte for byte in
       `crates/ft-server/src/api/selling/tests.rs`.

       **It is here because its absence hid a dead end.** Reloading the
       return address after a successful purchase put somebody back on step
       1 of the onboarding; walking forward from there reaches this call,
       and a mock that answered with a checkout URL let the harness sail
       past the screen a customer is stuck on. */
    if (bought === "paid") {
      return json(
        res,
        {
          code: "InvalidRequest",
          message: "This organisation already has a subscription. Nothing was charged.",
        },
        400,
      );
    }
    /* **The provider's page, and it is this mock's own address rather than
       the app's.** The hand-off has to be a real document load or it is not
       the thing being tested: `window.location.assign` to the same origin
       with a different hash changes the hash and nothing else, so `Flow`
       would never re-mount and the held return would never be read. Stripe
       is another origin, and coming back from it is a fresh document. This
       is the smallest thing that is honest about that. */
    return json(res, { url: `${SELF_ORIGIN}/__checkout` });
  }
  const subscribe = /^\/api\/v1\/organizations\/([^/]+)\/subscription$/.exec(path);
  if (req.method === "POST" && subscribe) {
    bought = "paid";
    return json(res, { detail: "recorded" });
  }
  if (req.method === "POST" && path === "/api/v1/machines") {
    /* Rented after the subscription is recorded, and a failure here does not
       fail the purchase — `recordAndRent` says why. */
    return json(res, { reference: "m_1", state: "Starting" });
  }

  /* ── Teams, written to ────────────────────────────────────────────────
     Enough of `api/access.rs` to drive the demo without a Postgres, **with
     its refusals**, because they are most of what the pane is for: the team
     that is everybody cannot be renamed, removed or added to, and two teams
     cannot share a name. A mock that says yes to all four would photograph a
     screen nobody can check. Every one of the five is `org_admin` there, so
     a member is refused before the route is reached. */
  const team_write = /^\/api\/v1\/teams\/([^/]+)(\/members\/([^/]+))?$/.exec(path);
  if (team_write && req.method !== "GET") {
    if (scene === "member") {
      return json(res, { code: "Forbidden", message: "only an administrator can do that" }, 403);
    }
    const team = TEAMS.find((t) => t.id === team_write[1]);
    if (!team) return json(res, { code: "NotFound", message: "no team here" }, 404);
    const person = team_write[3];

    if (req.method === "PATCH") {
      const body = await new Promise((done) => {
        let raw = "";
        req.on("data", (c) => (raw += c));
        req.on("end", () => done(raw ? JSON.parse(raw) : {}));
      });
      const wanted = (body.name ?? "").trim();
      if (team.everyone) {
        return json(res, { code: "InvalidRequest", message: "no team here to rename — the team that is everybody cannot be renamed" }, 400);
      }
      if (TEAMS.some((t) => t.id !== team.id && t.name === wanted)) {
        return json(res, { code: "InvalidRequest", message: `there is already a team called ${wanted}` }, 400);
      }
      team.name = wanted;
      res.writeHead(204, { "access-control-allow-origin": "*" });
      return res.end();
    }

    if (req.method === "DELETE" && !person) {
      if (team.everyone) {
        return json(res, { code: "InvalidRequest", message: "no team here to remove — the team that is everybody cannot be removed" }, 400);
      }
      TEAMS.splice(TEAMS.indexOf(team), 1);
      delete TEAM_MEMBERS[team.id];
      /* The grants go by cascade, which is the whole reason a team is worth
         having — and the whole reason the confirmation says so first. */
      for (const id of Object.keys(GRANTS)) {
        GRANTS[id] = GRANTS[id].filter((g) => !(g.subjectKind === "team" && g.subjectId === team.id));
      }
      res.writeHead(204, { "access-control-allow-origin": "*" });
      return res.end();
    }

    if (person && (req.method === "PUT" || req.method === "DELETE")) {
      if (team.everyone && req.method === "PUT") {
        return json(res, { code: "InvalidRequest", message: "everybody is already in that team" }, 400);
      }
      const held = (TEAM_MEMBERS[team.id] ??= []);
      if (req.method === "PUT") {
        if (!held.some((m) => m.id === person)) {
          const who = COLLEAGUES.find((c) => c.id === person);
          if (who) held.push(who);
        }
      } else {
        TEAM_MEMBERS[team.id] = held.filter((m) => m.id !== person);
      }
      team.members = TEAM_MEMBERS[team.id].length;
      res.writeHead(204, { "access-control-allow-origin": "*" });
      return res.end();
    }
  }

  /* ── The deployment, written to ───────────────────────────────────────
     The organisation's name and telemetry, which are the two of F3's four
     named capabilities that exist — the password minimum is a compile-time
     constant and the sign-in configuration is environment variables read at
     boot, so there is nothing here to stand in for them. Both are `admin` on
     the server. */
  if (req.method === "PATCH" && path === "/api/v1/organization") {
    if (scene === "member") {
      return json(res, { code: "Forbidden", message: "only an administrator can do that" }, 403);
    }
    const body = await new Promise((done) => {
      let raw = "";
      req.on("data", (c) => (raw += c));
      req.on("end", () => done(raw ? JSON.parse(raw) : {}));
    });
    const wanted = (body.name ?? "").trim();
    if (!wanted) return json(res, { code: "InvalidRequest", message: "a name is needed" }, 400);
    ORG.name = wanted;
    return json(res, ORG);
  }

  if (path === "/api/v1/telemetry/settings" && req.method === "PUT") {
    if (scene === "member") {
      return json(res, { code: "Forbidden", message: "only an administrator can do that" }, 403);
    }
    const body = await new Promise((done) => {
      let raw = "";
      req.on("data", (c) => (raw += c));
      req.on("end", () => done(raw ? JSON.parse(raw) : {}));
    });
    telemetry = !!body.enabled;
    return json(res, { enabled: telemetry });
  }

  if (req.method === "POST" && path === "/api/v1/teams") {
    if (scene === "member") {
      return json(res, { code: "Forbidden", message: "only an administrator can do that" }, 403);
    }
    const body = await new Promise((done) => {
      let raw = "";
      req.on("data", (c) => (raw += c));
      req.on("end", () => done(raw ? JSON.parse(raw) : {}));
    });
    const wanted = (body.name ?? "").trim();
    if (TEAMS.some((t) => t.name === wanted)) {
      return json(res, { code: "InvalidRequest", message: `there is already a team called ${wanted}` }, 400);
    }
    const made = { id: `t_${Date.now() % 100000}`, name: wanted, everyone: false, members: 0 };
    TEAMS.push(made);
    TEAM_MEMBERS[made.id] = [];
    return json(res, made);
  }

  const members_of = /^\/api\/v1\/teams\/([^/]+)\/members$/.exec(path);
  if (members_of) return json(res, TEAM_MEMBERS[members_of[1]] ?? []);

  const grants_of = /^\/api\/v1\/directories\/([^/]+)\/grants$/.exec(path);
  if (grants_of) return json(res, GRANTS[grants_of[1]] ?? []);

  const items_of = /^\/api\/v1\/directories\/([^/]+)\/items$/.exec(path);
  if (items_of && req.method === "GET") {
    return json(res, [
      { kind: "skill", id: "sk_6", name: "skill-creator" },
      { kind: "secret", id: "se_3", name: "STAGING_DEPLOY_TOKEN" },
      { kind: "host", id: "h_1", name: "this Mac" },
    ]);
  }

  /* ── Filing, and the exceptions beside it ─────────────────────────────
     The write half of the sharing sheet. `PUT` files the things named in the
     body here; `DELETE` sends them home, which is what "move it back into
     your own space" is — nothing is removed. Both answer 204, as
     `api/access.rs` does. */
  if (items_of && (req.method === "PUT" || req.method === "DELETE")) {
    const to = DIRECTORIES.find((d) => d.id === items_of[1]);
    if (!to) return json(res, { code: "NotFound", message: "no directory here" }, 404);
    const body = await read(req);
    for (const it of body.items ?? []) {
      fileAt(it.kind, it.id, req.method === "PUT" ? `d/${to.slug}` : `u/${USER.slug}`);
    }
    res.writeHead(204, { "access-control-allow-origin": "*" });
    return res.end();
  }

  if (path === "/api/v1/access" && req.method === "GET") {
    const kind = url.searchParams.get("kind");
    const id = url.searchParams.get("id");
    if (!kind || !id) return json(res, { code: "InvalidRequest", message: "kind and id, both" }, 400);
    return json(res, accessOf(kind, id));
  }

  if (path === "/api/v1/access/exception" && (req.method === "PUT" || req.method === "DELETE")) {
    const body = await read(req);
    const key = `${body.item?.kind}:${body.item?.id}`;
    const held = (EXCEPTIONS[key] ??= []).filter((e) => e.subjectId !== body.subjectId);
    if (req.method === "PUT") {
      const who = [...COLLEAGUES, ...TEAMS].find((c) => c.id === body.subjectId);
      held.push({
        subjectKind: TEAMS.some((t) => t.id === body.subjectId) ? "team" : "person",
        subjectId: body.subjectId,
        name: who?.name ?? body.subjectId,
        level: body.level,
      });
    }
    EXCEPTIONS[key] = held;
    res.writeHead(204, { "access-control-allow-origin": "*" });
    return res.end();
  }

  if (path === "/api/v1/directories" && req.method === "POST") {
    const body = await read(req);
    const name = (body.name ?? "").trim();
    if (DIRECTORIES.some((d) => d.name === name)) {
      return json(res, { code: "InvalidRequest", message: `there is already a directory called ${name}` }, 400);
    }
    const made = {
      id: `d_${Date.now() % 100000}`, name, slug: name.toLowerCase().replace(/[^a-z0-9]+/g, "-"),
      level: "admin", workspaces: 0, skills: 0, secrets: 0, hosts: 0, agentAccounts: 0, environments: 0, projects: 0,
    };
    DIRECTORIES.push(made);
    GRANTS[made.id] = [
      { subjectKind: "person", subjectId: USER.id, subjectName: USER.username, level: "admin" },
      ...(body.grants ?? []).map((g) => ({
        subjectKind: g.subjectKind,
        subjectId: g.subjectId,
        subjectName: [...COLLEAGUES, ...TEAMS].find((c) => c.id === g.subjectId)?.name ?? g.subjectId,
        level: g.level,
      })),
    ];
    /* `move` is the sheet asking for both in one go: make it, and put this in it. */
    if (body.move) fileAt(body.move.kind, body.move.id, `d/${made.slug}`);
    return json(res, made);
  }

  /* A mention, answered the way the control plane answers it: the page lands
     beside the attachments under the slug and the version, a page with assets
     lands as a zip, and what this very session made is named where it is. As
     slow as a real attach, so the chip's waiting state is on screen. */
  if (req.method === "POST" && /^\/api\/v1\/sessions\/[^/]+\/mention$/.test(path)) {
    const body = await new Promise((done) => {
      let raw = "";
      req.on("data", (c) => (raw += c));
      req.on("end", () => done(raw ? JSON.parse(raw) : {}));
    });
    const found = ARTIFACTS.find((a) => a.id === body.artifactId);
    await new Promise((r) => setTimeout(r, 600));
    if (!found || scene === "no-artifacts") return json(res, { code: "NotFound", message: "no such artifact" }, 404);
    const at =
      found.fromSessionId === "s_1"
        ? `.firetower/artifacts/${found.slug}/index.html`
        : `.firetower/attachments/${found.slug}-v${found.version}.${FILES_IN[found.id] > 1 ? "zip" : "html"}`;
    return json(res, { path: at, slug: found.slug, title: found.title, version: found.version });
  }

  const poster_of = /^\/api\/v1\/artifacts\/([^/]+)\/poster$/.exec(path);
  if (poster_of) {
    const look = LOOKS[poster_of[1]];
    if (!look) return json(res, { code: "NotFound", message: "no such picture" }, 404);
    res.writeHead(200, { "content-type": "image/svg+xml", "access-control-allow-origin": "*", "cache-control": "no-store" });
    return res.end(poster(look));
  }

  if (req.method === "POST" && /^\/api\/v1\/sessions\/[^/]+\/repos$/.test(path)) {
    const body = await new Promise((done) => {
      let raw = "";
      req.on("data", (c) => (raw += c));
      req.on("end", () => done(raw ? JSON.parse(raw) : {}));
    });
    /* The imported list and not the constant, so a repository connected
       during this run — the onboarding's *Use this one* does exactly that
       — can then be checked in to a workspace. */
    const repo = nowImported().find((r) => r.id === body.repoId);
    // As long as a clone, so the panel's own waiting state is visible.
    await new Promise((r) => setTimeout(r, 1800));
    if (!repo) return json(res, { code: "RepoNotConnected", message: "that repository isn't connected" }, 404);
    if (repo.slug === "acme/docs") {
      return json(res, { code: "ActionFailed", message: "github.com refused the fetch: repository not found" }, 409);
    }
    const base = (body.base ?? "").trim() || repo.defaultBranch || "main";
    checkouts.push({
      slug: repo.slug,
      repoId: repo.id,
      base,
      branch: BRANCH,
      path: repo.slug.split("/").pop(),
      trouble: null,
      pullRequest: null,
      pullState: null,
    });
    return json(res, { detail: `./${repo.slug.split("/").pop()} · cut from ${base}` });
  }

  /**
   * What the Dashboard is drawn from, per scene.
   *
   * Three states and nothing in between, because those are the three the
   * design draws and the three worth photographing: agents asking you
   * something, agents working and nothing asking, and a Firetower with
   * nothing in it at all. `note` is the agent's own question — the Dashboard
   * reads it straight off the row rather than opening a conversation to find
   * it, which is the whole reason that field exists.
   */
  /* **Whose it is.** Every session carried the same path, so `isPersonal`
     answered false for all of them and the panel filed a whole fleet under
     "Shared with you" — with "Nothing running yet." printed above it. Most
     of them are this person's; two are not, which is what the drawing has. */
  const other = (over) => ({ ...session(), path: "u/kevin", ...over, checkouts: [], steps: undefined });
  const dashboard = () => {
    if (scene === "empty" || scene === "bare") return [];
    const working = [
      other({ id: "s_2", workspaceId: "w_2", number: 4, name: "Poke at the deploy script", status: "Working", repo: null, branch: null, createdAt: minutesAgo(8) }),
      other({ id: "s_3", workspaceId: "w_3", number: 5, name: "Reconcile the webhook retries", status: "Working", agent: "Cursor", repo: "acme/api", branch: "fix/webhook-retry", createdAt: minutesAgo(120), path: "u/ana" }),
      other({ id: "s_4", workspaceId: "w_4", number: 6, name: "Backfill the invoice index", status: "Working", agent: "Codex", repo: "acme/jobs", branch: "chore/invoice-index", createdAt: minutesAgo(180) }),
      other({ id: "s_5", workspaceId: "w_5", number: 7, name: "Composer context meter", status: "Ready", repo: "acme/web", branch: "feat/context-meter", createdAt: minutesAgo(1440), path: "u/ana" }),
    ];
    /* A workspace with a team under it, which the Overview's team rail is
       the whole reason to open. Every other scene leaves `s_1` solo, so the
       panel it draws could not be looked at at all. */
    if (scene === "team") {
      return [
        session(),
        other({ id: "s_k1", workspaceId: "w_1", parentId: "s_1", number: 2, name: "Quota band thresholds", title: "Quota band thresholds", status: "NeedsYou", createdAt: minutesAgo(4), spawnReason: "decide whether a plan with no soft limit shows the band", note: "Should a plan with no soft limit show the band at all?" }),
        other({ id: "s_k2", workspaceId: "w_1", parentId: "s_1", number: 3, name: "Backfill the invoice index", title: "Backfill the invoice index", status: "Working", agent: "Codex", createdAt: minutesAgo(9), spawnReason: "writing the migration" }),
        other({ id: "s_k3", workspaceId: "w_1", parentId: "s_1", number: 4, name: "Token audit", title: "Token audit", status: "HandedBack", agent: "Cursor", createdAt: minutesAgo(62), spawnReason: "audit the token store" }),
      ];
    }
    /* **A child that failed**, which the drawing added with `S.teamfail`
       because the artifact could not draw the state at all. `OverviewTab`
       has always returned `failed` and drawn it; nothing could reach it
       here, so the mark that was a round pip two rows under a round ember
       dot had never been photographed. */
    if (scene === "team-failed") {
      return [
        session(),
        other({ id: "s_k1", workspaceId: "w_1", parentId: "s_1", number: 2, name: "Quota band thresholds", title: "Quota band thresholds", status: "NeedsYou", createdAt: minutesAgo(4), spawnReason: "decide whether a plan with no soft limit shows the band", note: "Should a plan with no soft limit show the band at all?" }),
        other({ id: "s_k2", workspaceId: "w_1", parentId: "s_1", number: 3, name: "Backfill the invoice index", title: "Backfill the invoice index", status: "Failed", agent: "Codex", createdAt: minutesAgo(9), spawnReason: "the migration would not apply — the index already exists", note: "the migration would not apply" }),
        other({ id: "s_k3", workspaceId: "w_1", parentId: "s_1", number: 4, name: "Token audit", title: "Token audit", status: "Ended", agent: "Cursor", createdAt: minutesAgo(62), spawnReason: "audit the token store" }),
      ];
    }
    /* **The four states proposition C was chosen against.** Seven, forty
       with thirty in one repository, everything finished, and none. The
       panel's whole argument is what it does at forty rows, and nothing
       here could produce forty. */
    if (scene === "ws-many") {
      const verb = ["Backfill", "Reconcile", "Rewrite", "Audit", "Trim", "Split", "Port", "Cache", "Retry", "Measure"];
      const noun = ["the invoice index", "the webhook retries", "the quota band", "the token store", "the migration",
        "the session log", "the poster queue", "the vault read", "the host probe", "the diff view"];
      const status = (i) => (i < 3 ? "NeedsYou" : i < 9 ? "Working" : i === 29 ? "Failed" : "HandedBack");
      const out = [];
      for (let i = 0; i < 30; i++) {
        out.push(other({
          id: `m_${i}`, workspaceId: `wm_${i}`, number: 100 + i,
          name: `${verb[i % 10]} ${noun[(i * 3) % 10]}`, title: `${verb[i % 10]} ${noun[(i * 3) % 10]}`,
          status: status(i), repo: "acme/api", createdAt: minutesAgo(i < 9 ? i + 4 : (i - 6) * 60),
        }));
      }
      ["acme/web", "acme/infra", "acme/ledger-sync", "acme/docs", "acme/pricing", "acme/billing-worker"]
        .forEach((repo, i) => out.push(other({
          id: `o_${i}`, workspaceId: `wo_${i}`, number: 200 + i,
          name: `Work on ${repo.split("/")[1]}`, title: `Work on ${repo.split("/")[1]}`,
          status: i === 0 ? "NeedsYou" : i < 3 ? "Working" : "HandedBack",
          repo, createdAt: minutesAgo((i + 1) * 60 * 24),
        })));
      return out;
    }
    /* Everything finished: the same set, all handed back. The question C
       answers here is what a panel with no *Working* band looks like. */
    if (scene === "ws-done") {
      return [session(), ...working].map((x) => ({ ...x, status: "HandedBack" }));
    }
    if (scene === "ws-none") return [];
    if (scene === "calm") return [session(), ...working];
    /* **Two or three workspaces, which is the row that does not spill.**
       *View all* is drawn off a measurement, so the state where it is *not*
       drawn has to be reachable or the measurement is only ever checked one
       way round. */
    if (scene === "ws-few") {
      return [session(), other({ id: "s_6", workspaceId: "w_6", number: 8, name: "Quota meter rounding", status: "NeedsYou", repo: "acme/web", createdAt: minutesAgo(12), note: "Should a plan with no soft limit show the band at all?" })];
    }
    const asking = [
      other({
        id: "s_6", workspaceId: "w_6", number: 8, name: "Quota meter rounding", status: "NeedsYou",
        repo: "acme/web", branch: "feat/quota-band", createdAt: minutesAgo(12),
        note: "The amber band starts at 80% of the soft limit. Should a plan with no soft limit show the band at all, or stay neutral until it hits the hard one?",
      }),
      other({
        id: "s_7", workspaceId: "w_7", number: 9, name: "Light mode for the whole app", status: "NeedsYou",
        repo: "acme/design-system", branch: "feat/light", createdAt: minutesAgo(41),
        note: "Three of the seven file colours are too pale to read on a white page. Darken all seven, or give light mode its own set?",
      }),
      /* A third, past the ember budget: it has to appear in the list below
         with weight rather than a third dot. */
      other({
        id: "s_8", workspaceId: "w_8", number: 10, name: "Tracker webhook signature", status: "HandedBack",
        repo: "acme/api", branch: "fix/webhook-sig", createdAt: minutesAgo(95),
        note: "Gitea signs with SHA-256 and GitHub with SHA-1. Verify both, or refuse the older one?",
      }),
    ];
    /* **One long name**, which is the state that breaks a row of chips —
       and a real workspace name gets this long. The drawing renames its
       first workspace for exactly this; so does this. */
    if (scene === "longname") {
      return [
        { ...session(), name: "Reconcile the webhook retries against the ledger-sync mirror" },
        ...asking,
        ...working,
      ];
    }
    return [session(), ...asking, ...working];
  };

  /* **Before the route table, which answers every method.** Its lookup is
     `path in routes`, with no method in it — so a PUT to a path the table
     also serves would come back as the GET fixture and the write would
     silently do nothing. That is what these two are above it for. */
  /* The limit policy, both ways. The sheet writes the on-limit mode back on
     the spot and no Save step — so a mock that answered the GET and dropped
     the PUT would show the mode springing back under somebody's thumb, which
     is the one thing the write exists to avoid. The server merges an absent
     field from what is stored; so does this. */
  if (/^\/api\/v1\/workspaces\/[^/]+\/limit-policy$/.test(path) || path === "/api/v1/limit-policy/new-workspace" || path === "/api/v1/limit-policy/default") {
    if (req.method === "PUT" || req.method === "POST") {
      const body = await new Promise((done) => {
        let raw = "";
        req.on("data", (c) => (raw += c));
        req.on("end", () => done(raw ? JSON.parse(raw) : {}));
      });
      POLICY = { ...POLICY, ...body, revision: POLICY.revision + 1 };
      return json(res, POLICY);
    }
    return json(res, POLICY);
  }

  /* Confirming a selection. The whole set, never a delta — and it answers
     with the session's skills as they now are, which is what the real handler
     returns and what lets a client settle without a second request. */
  if (req.method === "PUT" && /^\/api\/v1\/sessions\/[^/]+\/skills$/.test(path)) {
    const body = await new Promise((done) => {
      let raw = "";
      req.on("data", (c) => (raw += c));
      req.on("end", () => done(raw ? JSON.parse(raw) : {}));
    });
    if (scene === "skills-refused") {
      return json(res, { code: "ActionFailed", message: "the worker did not answer — nothing was changed" }, 500);
    }
    /* Only what can actually be delivered, as `set_for_session` does: a skill
       whose current version is held is one the worker would never be given. */
    const deliverable = new Set(SKILLS.filter((k) => !k.held).map((k) => k.id));
    pinned = (body.selected ?? []).filter((id) => deliverable.has(id));
    return json(res, sessionSkills());
  }

  /* Making a selection the default in one repository. The whole set again, so
     unticking carries over — which is the reason the picker sends all of it. */
  const defaults_of = /^\/api\/v1\/repos\/([^/]+)\/skill-defaults$/.exec(path);
  if (req.method === "PUT" && defaults_of) {
    const body = await new Promise((done) => {
      let raw = "";
      req.on("data", (c) => (raw += c));
      req.on("end", () => done(raw ? JSON.parse(raw) : {}));
    });
    repoDefaults[defaults_of[1]] = body.skills ?? [];
    return json(res, { detail: "set" });
  }

  const routes = {
    /* **`authModes` is scene-varied, because its loud state was otherwise
       unphotographable.** `open` means anything that can reach the port is in,
       and the deployment pane says so in brick — a fixture that only ever
       answers `password` makes the one state worth warning about invisible to
       every check at once, which is the same gap the people fixture had.
         `proxied`   a proxy in front, and passwords still accepted;
         `wide-open` nothing asked of anybody, which start-up allows on a
                     loopback bind only. */
    "/api/v1/bootstrap": {
      version: "0.34.1",
      eventsPath: "/api/v1/events",
      authModes:
        scene === "wide-open"
          ? ["open"]
          : scene === "proxied"
            ? ["password", "proxy"]
            /* **A self-hosted installation that signs people in with emailed
               codes**, which is passwordless and sells nothing — the pair
               that put the cloud's door on a self-hoster's screen. There was
               no scene for it, which is why nothing caught it. */
            : scene === "self-hosted-code"
              ? ["code"]
              : CLOUD.includes(scene)
                ? ["code", "google"]
                : ["password"],
      organization: ORG.name,
      serverId: "o_1",
      /* **The one field that tells a cloud control plane from a self-hosted
         installation**, and the only thing the onboarding is mounted behind.
         Null everywhere else, which is every other scene here — a mock that
         answered a URL by default would make the tower the default screen
         and the self-hosted path the one nobody could reach. */
      billingUrl: CLOUD.includes(scene) ? "https://usefiretower.com/" : null,
    },
    /* `locked` and `needs-setup` are what `Gate.tsx` stands between a
       connected server and the app for, and neither could be reached. */
    /* **`member` is the scene that drives the ⌘8 trap.** People reads a
       different endpoint depending on this role — the colleague list for a
       member, the administrators-only user list for an administrator — so
       without a way to be a member here, the only surface in the app that can
       be *forbidden* is the one surface nothing in the harness could reach. */
    "/api/v1/auth/me": {
      /* **`cloud-member` is a member**, which it was not. The role read
         `scene === "member"`, and `member` is a self-hosted scene — so the
         one scene named for a cloud member answered `admin` and a cloud
         member did not exist anywhere in this harness. That is why nothing
         caught a plain member being routed into the onboarding and asked to
         buy an organisation they are already in. A fixture that cannot
         express a state is not a fixture for it. */
      user: { ...USER, mustChangePassword: scene === "locked", role: MEMBER_SCENES.includes(scene) ? "member" : "admin" },
      /* **Where this session is, which `organization` below does not answer.**
         Three fields here name an organisation and they answer three
         questions: `current` is the one being looked at, `organizations` is
         every one this person belongs to, and `organization` is the
         installation's own. `Me` makes `organizations` required and this
         fixture sent neither of the first two, so a client that reads them
         saw somebody signed in and a member of nothing — which is a real
         state now that signing up exists, and the phone draws the
         no-organisation door over the tabs for it. One membership, because
         one organisation is every installation today, and the role tracks
         `user.role` above so the `member` scene stays one person throughout. */
      /* **A cloud signup is in no organisation until the purchase writes
         one**, which is the state `Gate` mounts the onboarding for and the
         state `bought` below moves them out of. Every other scene is an
         installation whose first administrator already has one. */
      current: scene === "cloud" && !bought ? null : ORG,
      organizations:
        scene === "cloud" && !bought
          ? []
          : [{ ...ORG, role: MEMBER_SCENES.includes(scene) ? "member" : "admin" }],
      organization: ORG,
      /* The paywall's own field: an organisation that exists and has never
         been paid for. True only between step 1 of the purchase and the
         subscription being recorded. */
      mustSubscribe: scene === "cloud" && bought === "unpaid",
      /* **The capability gate, and the default is off.** Every scene that
         does not say otherwise is a self-hosted Firetower with no machine
         supplier — which is the ordinary product and the state the
         no-regression gate is about. `rents` and its variants are the only
         ones where a second verb exists at all. */
      canRentMachines: RENTS.includes(scene) && scene !== "member",
    },
    /* The catalogue. Two currencies on purpose: the provider prices this
       account in USD and every figure in the scoping documents was written
       with a euro sign, so a fixture in one currency would let a hard-coded
       symbol through the whole harness.

       **It does not reach the onboarding, and that is worth knowing before
       trusting it.** Every euro row here is `kind: "apple"` and
       `term: "monthly"`, and `offeredShapes` keeps only general prorated
       rows — so the flow's `where` and `pay` steps see a single-currency
       catalogue and a hard-coded symbol goes straight through. It did:
       `pay` chose `"USD"` for every figure on the card. What catches that
       is `onboarding/pay.test.tsx`, which drives the card in euros
       directly. Adding a euro row to the general set is not the fix — a
       catalogue of mixed currencies is not a state the product has, and
       `where` would draw two symbols in one list. */
    /* **Absent, not empty, when there is no supplier.** `api::router_for`
       does not mount this route at all without one, so the honest fixture is
       a path that is not there — which is also the assertion that the app
       never asks: `useCanRent` only enables the query once `/auth/me` has
       said yes, so a scene without renting must never reach this and a 404
       here would be a real bug surfacing. */
    ...(RENTS.includes(scene)
      ? { "/api/v1/machines/shapes": scene === "rents-nothing" ? [] : SHAPES }
      : {}),
    /* `publicUrl` was missing from all three, and it is required on
       `SetupState` — so the one screen that reads it, the password handed over
       once, drew *Sign in at* with nothing after it. The address is the
       server's own answer rather than whatever host served the page, because
       the interface and the control plane can be two names behind a proxy. */
    "/api/v1/setup":
      /* **What a fresh cloud organisation answers**, which is the trace in
         §6 of the specification: the installation is named, so
         `needsOrganization` is false; nothing has written `setup.completed`
         for the new organisation, so `completed` is false; and
         `principal.org` resolves, so `organization` is answered. That is
         exactly the shape that drew the self-hoster's finishing screen over
         a cloud purchase, and it is the one T10 has to route past. */
      /* **A colleague in somebody else's cloud organisation**, which is
         where `completed: false` is the ordinary answer rather than a
         half-finished signup: §6 established that the flag is only ever
         written by somebody pressing **Open Firetower**, so every
         organisation whose owner closed that tab answers this to every
         member of it, for ever. */
      scene === "cloud-member"
        ? { needsPassword: false, needsOrganization: false, needsGithub: false, completed: false, organization: ORG, publicUrl: PUBLIC_URL }
      : scene === "cloud"
        ? { needsPassword: false, needsOrganization: false, needsGithub: false, completed: finished, organization: bought ? ORG : null, publicUrl: PUBLIC_URL }
      /* **`organization` is answered, and it has to be.** It was null, and
         that stopped meaning *a fresh install* when `useGate` moved the
         question to the server: `setup` is now false for any request acting
         in no organisation, so this scene fell straight through to the
         product and the first screen of the wizard could not be reached at
         all. `create_first_admin` writes the organisation and the
         membership together, so a first administrator **is** acting in one
         — `needsOrganization` is true because `installation.named_at` is
         still empty, which is a different question. This is the state
         `onboarding/self-hosted-gate.test.tsx` calls `needsNaming`, and
         without it the self-hosted no-regression row of the QA plan cannot
         be driven. */
      : scene === "needs-setup"
        ? { needsPassword: false, needsOrganization: true, needsGithub: false, completed: false, organization: ORG, publicUrl: PUBLIC_URL }
        /* `completed` follows the button rather than being frozen false, so
           the wizard's second screen can actually be finished: pressing
           **Open Firetower** calls `complete_setup`, and a mock that kept
           answering *not finished* drew the same screen again for ever. */
        : scene === "setup-done"
          ? { needsPassword: false, needsOrganization: false, needsGithub: false, completed: finished, organization: ORG, publicUrl: PUBLIC_URL }
          : { needsPassword: false, needsOrganization: false, needsGithub: false, completed: true, organization: ORG, publicUrl: PUBLIC_URL },
    "/api/v1/sessions": dashboard(),
    "/api/v1/sessions/s_1": session(),
    "/api/v1/sessions/w_1": session(),
    "/api/v1/sessions/s_1/work": work(),
    "/api/v1/sessions/s_1/diff": BIG ? bigDiff(url.searchParams.get("namesOnly") === "true") : QUOTA_DIFF,
    "/api/v1/sessions/s_1/files": listing(url.searchParams.get("path") ?? ""),
    "/api/v1/sessions/s_1/turn": { sent: true },
    "/api/v1/artifacts": scene === "no-artifacts" || scene === "bare" ? [] : ARTIFACTS,
    "/api/v1/sessions/s_1/conversation": conversation(),
    "/api/v1/sessions/s_1/controls": scene.startsWith("codex") ? [] : CLAUDE_CONTROLS,
    "/api/v1/sessions/s_1/account":
      scene === "limit-hit"
        ? {
            account: { ...ACCOUNTS[0], limits: [{ scope: "weekly", status: "exhausted", usedPercent: 100, resetsAt: Math.floor(Date.now() / 1000) + 3 * 3600 }] },
            limits: [{ scope: "weekly", status: "exhausted", usedPercent: 100, resetsAt: Math.floor(Date.now() / 1000) + 3 * 3600, window: "this week" }],
            switches: [ACCOUNTS[1] ?? ACCOUNTS[0]],
          }
        : {
            account: ACCOUNTS[0],
            limits: [],
            switches: [],
            /* The order the sweep would take, server-computed. The plan sheet
               reads this and never sorts it — a client that worked the order
               out for itself is the defect the field exists to end. */
            chain: [
              { accountId: "a_4", next: true, position: 0 },
              { accountId: "a_3", next: false, position: 1 },
              { accountId: "a_5", next: false, excluded: "blocked" },
            ],
          },
    "/api/v1/sessions/s_1/annotations": [],
    /* `throws` answers the right path with the wrong shape, which is what a
       real client meets when a server drifts — and is the one way to get
       `Boundary`'s own screen on camera without planting a bug in the app. */
    "/api/v1/skills": scene === "throws" ? { nope: true } : library(),
    /* ── The seven the 404 found ──────────────────────────────────────
       Every one of these answered `[]` through the fall-through, so the
       screens that read them drew their empty state and nobody could tell
       that from the real thing. They are served explicitly now — some with
       content, some genuinely empty, and the difference is the point. */
    /* Which skills this session reads. The composer's chip counts them, and
       the picker's switch and meter read the other two fields. See
       `sessionSkills` for what was wrong with this before. */
    "/api/v1/sessions/s_1/skills": sessionSkills(),
    /* The run controls, per agent rather than per session. */
    "/api/v1/agents/ClaudeCode/controls": CLAUDE_CONTROLS,
    "/api/v1/agents/Codex/controls": [],
    /* What this session made. The Overview's "Artifacts & links" reads it. */
    "/api/v1/sessions/s_1/artifacts": ARTIFACTS.slice(0, 1),
    /* No fallback configured, said explicitly. */
    "/api/v1/sessions/s_1/fallback": { enabled: false, order: [] },
    /* What a tracker is scoped to. */
    "/api/v1/trackers/gh_1/scopes": [
      { id: "acme/web", label: "acme/web" },
      { id: "acme/api", label: "acme/api" },
    ],
    /* **Main's endpoint**, added with the machine retirement — the line
       under Compute saying what was removed and where its sessions went.
       It has never been drawn here, because this answered `[]`. */
    "/api/v1/hosts/retired": scene === "no-retired" ? [] : [{ id: "h_gone", name: "build-02" }],
    /* The repositories each connected host offers. One route per host,
       because the `code` step and `Repos.tsx` both ask every connected one
       and interleave the answers — a single github route made the second
       host untestable. `no-remote-repos` is a host that answers with an
       empty list, which is a different screen from one that refuses. */
    ...Object.fromEntries(
      Object.entries(REMOTE_REPOS).map(([id, rows]) => [
        `/api/v1/providers/${id}/repos`,
        scene === "no-remote-repos" ? [] : rows,
      ]),
    ),
    "/api/v1/repos": nowImported(),
    /* The environments list, and each one by id. `no-environments` is the
       empty state — `Blank` in row shape — and `environments-error` is the
       refusal, which is a different sentence from the absence. */
    "/api/v1/environments": scene === "no-environments" ? [] : ENVIRONMENTS,
    ...Object.fromEntries(ENVIRONMENTS.map((e) => [`/api/v1/environments/${e.id}`, e])),
    /* A repository's own variables, by name. What the strike reads from. */
    ...Object.fromEntries(REPOS.map((r) => [`/api/v1/repos/${r.id}/env`, REPO_ENV[r.id] ?? []])),
    "/api/v1/hosts":
      scene === "no-machines" || scene === "rents-empty" || scene === "rents-nothing"
        ? []
        : scene === "long-machine"
          ? LONG_HOSTS
          : scene === "rents" || scene === "rents-coming-up"
            ? RENTED_HOSTS
            : HOSTS,
    "/api/v1/agents": AGENTS,
    "/api/v1/agent-accounts": ACCOUNTS,
    /* What `GitHosts` actually reads. The stub here was four fields, so the
       screen drew one row with no state, no address and no "Add a host" —
       `maySetApplication` is what that button is gated on.

       **And it was not scene-varied at all**, so a fresh install — the
       built-in `github.com` registered and nobody signed into it — could not
       be driven or photographed by anything in the harness. That is the same
       gap that let the composer's chip overflow ship: every fixture was
       already in the happy state, so the state that was broken was invisible
       to every check at once. Three scenes, which are the three rungs the
       Repositories blank's one action climbs:

         `fresh-install`  the built-in GitHub, registered, nobody signed in;
         `host-needs-app` a colleague's host with no application of its own;
         `no-hosts`       nothing registered, which is the only state where
                          the next step is genuinely *adding* one. */
    "/api/v1/providers": scene === "no-hosts"
      ? []
      : scene === "fresh-install"
        ? [{ id: "github", kind: "github", label: "GitHub", gitHost: "github.com", connected: nowConnected().has("github"), configured: true, identity: nowConnected().has("github") ? "kevin" : null, builtin: true, maySetApplication: true, sharedApplication: false, auth: "deviceCode", authModes: ["deviceCode", "token"], kinds: ["issue", "pullRequest"], changeNoun: "pull request" }]
        : scene === "host-needs-app"
          ? [{ id: "gitlab_01j", kind: "gitlab", label: "GitLab (internal)", gitHost: "git.acme.internal", connected: false, configured: false, identity: null, builtin: false, maySetApplication: true, sharedApplication: false, auth: "token", authModes: ["token"], kinds: ["issue", "pullRequest"], changeNoun: "merge request" }]
          : [
      /* **`connected` and `identity` are read, not written.** They were
         literals, so no scene here could produce a host nobody had signed
         in to yet — which is every cloud account on its first visit — and
         *connecting* one could not be driven at all.

         **`auth` was missing outright**, and `useConnect` switches on it:
         absent, every host took the device-code route, so GitLab and Gitea
         — which only accept a pasted token — could never reach the field
         they need. It is the first of `authModes`, which is what the server
         means by it. */
      { id: "github", kind: "github", label: "GitHub", gitHost: "github.com", connected: nowConnected().has("github"), configured: true, identity: nowConnected().has("github") ? "kevin" : null, builtin: true, maySetApplication: true, sharedApplication: false, auth: "deviceCode", authModes: ["deviceCode", "token"], kinds: ["issue", "pullRequest"], changeNoun: "pull request" },
      { id: "gitlab_01j", kind: "gitlab", label: "GitLab (internal)", gitHost: "git.acme.internal", connected: nowConnected().has("gitlab_01j"), configured: true, identity: nowConnected().has("gitlab_01j") ? "kevin" : null, builtin: false, maySetApplication: true, sharedApplication: true, auth: "token", authModes: ["token"], kinds: ["issue", "pullRequest"], changeNoun: "merge request" },
      { id: "gitea_01k", kind: "gitea", label: "Gitea", gitHost: "code.acme.dev", connected: nowConnected().has("gitea_01k"), configured: false, identity: nowConnected().has("gitea_01k") ? "kevin" : null, builtin: false, maySetApplication: true, sharedApplication: false, auth: "token", authModes: ["token"], kinds: ["issue", "pullRequest"], changeNoun: "pull request" },
    ],
    "/api/v1/trackers": scene === "no-trackers" ? [] : TRACKERS,
    "/api/v1/tasks": scene === "no-tasks" ? { more: false, next: null, tasks: [] } : TASKS,
    "/api/v1/colleagues": scene === "no-people" ? [] : COLLEAGUES,
    "/api/v1/telemetry/settings": { enabled: telemetry },
    /* **What the client is owed to post**, which `telemetry.ts` polls on a
       timer whatever screen is open — so without it every run of the harness
       logged a 404 that had nothing to do with what it was driving, and a real
       failure would have been one more line in the noise. Empty: the courier
       has nothing to carry, which is the quiet case and the right default. */
    "/api/v1/telemetry/pending": [],
    /* Exactly what would leave this install, which is the whole point of the
       panel: the example is what *Show exactly what is sent* opens, and it has
       to be readable as "no prompts, no names, nothing sensitive" rather than
       taken on trust. */
    "/api/v1/telemetry/preview": {
      enabled: telemetry,
      endpoint: "https://telemetry.firetower.cloud/v1/daily",
      waiting: telemetry ? 3 : 0,
      example: {
        day: "2026-11-25",
        version: "0.34.1",
        installation: "a7c3…e11f",
        workspaces: 14,
        sessions: 62,
        machines: 2,
        agents: { "claude-code": 41, codex: 21 },
      },
    },
    /* Everybody, as an administrator is told it. **A member asking is refused
       below, before this table is reached** — see the guard above — so a
       People pane built on this list rather than on the colleague list fails
       here the way it fails in production, rather than quietly working against
       a mock that answers everybody. */
    "/api/v1/users": scene === "one-person" ? [PEOPLE[0]] : PEOPLE,
    "/api/v1/teams": scene === "no-people" ? [] : TEAMS,
    "/api/v1/directories": scene === "no-dirs" ? [] : DIRECTORIES,
    "/api/v1/secrets": scene === "no-secrets" ? { ...SECRETS, held: [], access: [] } : SECRETS,
    "/api/v1/roles": scene === "no-roles" ? [] : ROLES,
    "/api/v1/agent-teams": scene === "no-roles" || scene === "no-teams" ? [] : AGENT_TEAMS,
    "/api/v1/provider-kinds": PROVIDER_KINDS,
    /* **The catalogue, for `assert-connected.mjs`.** Not an API route — a
       harness one, under a name no client asks for. The connectedness check
       has to know what each control *names* before it can say whether
       pressing it landed on that thing, and the alternative was tagging
       every row in the app with a `data-opens` attribute it does not
       otherwise need. */
    "/__entities": [
      ...REPOS.map((r) => ({ kind: "repository", id: r.id, name: r.slug })),
      ...HOSTS.map((h) => ({ kind: "machine", id: h.id, name: h.name })),
      ...ARTIFACTS.map((a) => ({ kind: "artifact", id: a.id, name: a.title })),
      ...SKILLS.map((k) => ({ kind: "skill", id: k.id, name: k.name })),
      ...AGENT_TEAMS.map((t) => ({ kind: "agentTeam", id: t.id, name: t.name })),
      /* A session and the workspace it lives in are one thing to a row that
         names it: the rail lists workspaces by their session's title and
         navigates to the *workspace*. Both ids are a correct landing. */
      ...dashboard().map((x) => ({ kind: "session", id: x.id, also: x.workspaceId ?? null, name: x.name ?? x.title })),
    ],
    "/api/v1/updates/runs": scene === "upgrading" ? [RUNNING, DONE_RUN] : [DONE_RUN],
    /* One run, by id. The list was served and the detail was not, so the
       screen that draws the steps had nothing to draw them from and the
       upgrading state could never be photographed. */
    "/api/v1/updates/runs/ur_2": RUNNING,
    "/api/v1/updates/runs/ur_1": DONE_RUN,
    /* `UpdateStatus`, as the screen and the rail actually read it. The old
       three-field object here predated both and was the wrong shape, so the
       Updates screen could not be opened against the mock at all. With
       something out, so the rail's slate row and the upgrade buttons are
       reachable without waiting for a release. */
    "/api/v1/updates": {
      current: "0.34.1",
      latest: { version: "0.35.0", publishedAt: "2026-10-02T09:00:00Z", notesUrl: null, notes: null, cliMinimum: null },
      checkedAt: "2026-10-02T09:12:00Z",
      checkError: null,
      updateAvailable: true,
      activeRun: scene === "upgrading" ? "ur_2" : null,
      controlPlane: {
        version: "0.34.1",
        upgradable: true,
        mayUpgrade: true,
        reason: null,
        sessions: ["Ledger exports"],
        updater: { configured: true, reachable: true, version: "0.34.1", apiVersion: 1, problem: null },
      },
      hosts: HOSTS.map((h) => ({
        hostId: h.id,
        name: h.name,
        version: h.workerVersion,
        online: h.state === "Online",
        drained: h.drained,
        upgradable: true,
        mayUpgrade: true,
        reason: null,
        sessions: [],
      })),
    },
    "/api/v1/events": [],
  };

  /* **Administrators only, as the server has it.** `list_users` is the one
     read in this table with a role on it, and the whole of the People pane's
     design turns on it refusing: a pane built on this list instead of on the
     colleague list has to break here, under `?scene=member`, rather than work
     against a mock that answers everybody and break in front of a customer. */
  if (path.startsWith("/api/v1/users") && scene === "member") {
    return json(res, { code: "Forbidden", message: "only an administrator can do that" }, 403);
  }

  /* ── The organisation, written to ──────────────────────────────────────
     Enough of `api/users.rs` to drive the demo without a Postgres: the
     refusals included, because they are most of what the screen is for. The
     last-administrator rule and the three self-refusals are the ones the pane
     has to show as sentences, and a mock that said yes to everything would
     photograph a screen nobody can check. */
  if (req.method === "POST" && path === "/api/v1/users") {
    const body = await new Promise((done) => {
      let raw = "";
      req.on("data", (c) => (raw += c));
      req.on("end", () => done(raw ? JSON.parse(raw) : {}));
    });
    const name = (body.username ?? "").trim();
    const mail = (body.email ?? "").trim();
    if (PEOPLE.some((u) => u.username === name)) {
      return json(res, { code: "InvalidRequest", message: `there is already a user called ${name}` }, 400);
    }
    if (PEOPLE.some((u) => u.email === mail)) {
      return json(res, { code: "InvalidRequest", message: `${mail} is already somebody's here` }, 400);
    }
    const made = {
      // Not `PEOPLE.length + 1`: offboarding splices the array, so the next
      // add reuses an id that TEAM_MEMBERS and GRANTS still point at. Same
      // shape the team ids already use.
      id: `u_${Date.now() % 100000}`, orgId: "o_1", username: name, slug: name,
      email: mail, role: body.role ?? "member", mustChangePassword: true, disabled: false,
    };
    PEOPLE.push(made);
    COLLEAGUES.push({ id: made.id, username: made.username });
    return json(res, { user: made, password: "wiry-garnet-04" });
  }

  const one_of_ours = /^\/api\/v1\/users\/([^/]+)(\/password|\/reach|\/offboard)?$/.exec(path);
  if (one_of_ours) {
    const them = PEOPLE.find((u) => u.id === one_of_ours[1]);
    if (!them) return json(res, { code: "NotFound", message: "no such user" }, 404);
    /* An administrator who can still sign in. A switched-off one cannot add
       anybody, so it does not count — which is `active_admins`' arithmetic. */
    const admins = PEOPLE.filter((u) => u.role === "admin" && !u.disabled);
    const alone = admins.length <= 1 && admins.some((u) => u.id === them.id);

    if (req.method === "PATCH" && !one_of_ours[2]) {
      const body = await new Promise((done) => {
        let raw = "";
        req.on("data", (c) => (raw += c));
        req.on("end", () => done(raw ? JSON.parse(raw) : {}));
      });
      if (body.disabled === true && them.id === USER.id) {
        return json(res, { code: "InvalidRequest", message: "you cannot switch yourself off" }, 400);
      }
      if ((body.role === "member" || body.disabled === true) && alone) {
        return json(res, { code: "InvalidRequest", message: `${them.username} is the only administrator` }, 400);
      }
      if (body.role !== undefined && body.role !== null) them.role = body.role;
      if (body.email !== undefined && body.email !== null) them.email = body.email;
      if (body.disabled !== undefined && body.disabled !== null) them.disabled = body.disabled;
      return json(res, them);
    }
    if (req.method === "POST" && one_of_ours[2] === "/password") {
      them.mustChangePassword = true;
      return json(res, { password: "plain-cobalt-71" });
    }
    /* What is theirs, which is what the offboarding sheet is a list of. Two
       things and one directory nobody else administers, so the one decision
       the sheet asks for is on screen rather than only in the code. */
    if (one_of_ours[2] === "/reach") {
      return json(res, {
        owns: [
          { kind: "workspace", id: "w_ledger", name: "Ledger exports", path: `u/${them.slug}/ledger_exports`, detail: "acme/api", ownerName: them.username },
          { kind: "secret", id: `personal/OPENAI_KEY/${them.id}`, name: "OPENAI_KEY", path: `u/${them.slug}/openai_key`, detail: "personal", ownerName: them.username },
        ],
        administers: [{ directoryId: "d_1", name: "Platform", slug: "platform", alone: true }],
        created: [{ kind: "skill", id: "sk_1", name: "Incident timeline", path: "d/platform/incident_timeline", detail: null, ownerName: them.username }],
        directories: [{ directoryId: "d_1", name: "Platform", slug: "platform", level: "admin", through: [{ how: "direct" }] }],
        teams: [{ id: "t_1", name: "Platform", everyone: false, members: 4 }],
        exceptions: [],
      });
    }
    if (req.method === "POST" && one_of_ours[2] === "/offboard") {
      if (them.id === USER.id) {
        return json(res, { code: "InvalidRequest", message: "you cannot offboard yourself" }, 400);
      }
      const at = PEOPLE.findIndex((u) => u.id === them.id);
      PEOPLE.splice(at, 1);
      const also = COLLEAGUES.findIndex((u) => u.id === them.id);
      if (also >= 0) COLLEAGUES.splice(also, 1);
      res.writeHead(204, { "access-control-allow-origin": "*" });
      return res.end();
    }
  }
  /* Before the static table, because this one reads its query. A period with
     nothing in it is a scene rather than a special case. */
  if (path === "/api/v1/consumption") {
    if (scene === "no-usage")
      return json(res, {
        totals: { inputTokens: 0, outputTokens: 0, cacheReadTokens: 0, cacheWriteTokens: 0, cacheWrite1hTokens: 0, cacheWrite5mTokens: 0, tokens: 0, costUsd: null, pricedRows: 0, rows: 0, unreportedTurns: 0, turns: 0, conversations: 0, workspaces: 0, people: 0, tasks: 0 },
        series: [], groups: [], groupCount: 0, rest: null,
      });
    return json(res, consumption(url.searchParams));
  }
  if (path in routes) return json(res, routes[path]);
  /* The file itself. `useFileText` reads the body as bytes and decides for
     itself whether it is text, a picture or too big — so this answers with
     the text and nothing around it. */
  if (/^\/api\/v1\/sessions\/[^/]+\/file$/.test(path)) {
    const wanted = url.searchParams.get("path") ?? "";
    /* A real picture, because `useFileText` reads the bytes and decides for
       itself what it is holding — a text stand-in renders as a code pane. */
    if (wanted.endsWith(".png")) {
      res.writeHead(200, { "content-type": "image/png", "access-control-allow-origin": "*" });
      return res.end(
        Buffer.from(
          "iVBORw0KGgoAAAANSUhEUgAAAGQAAABGCAYAAAAZpBqjAAAAXklEQVR4nO3QMQEAAAjAoNm/9Eq4AZIjcKtzdGBqAzsBOwE7ATsBOwE7ATsBOwE7ATsBOwE7ATsBOwE7ATsBOwE7ATsBOwE7ATsBOwE7ATsBOwE7ATsBOwE7AbsPUZEAgXCYVwkAAAAASUVORK5CYII=",
          "base64",
        ),
      );
    }
    const body = FILES[wanted];
    if (body === undefined) return json(res, { message: `No such file: ${wanted}` }, 404);
    res.writeHead(200, { "content-type": "text/plain; charset=utf-8", "access-control-allow-origin": "*" });
    return res.end(body);
  }

  /* The rows the drawing draws under an expanded machine. An empty list was
     "ready: true, checks: []", which no screen can say anything useful about
     — and which the composer's machine picker drew as a red band. */
  /* What an agent wrote and is waiting on. Without this the held skill — the
     first row of the gallery — opened onto a screen that threw. */
  const detail_of = /^\/api\/v1\/skills\/([^/]+)\/detail$/.exec(path);
  if (detail_of) {
    const k = SKILLS.find((x) => x.id === detail_of[1]);
    if (!k) return json(res, { code: "NotFound", message: "no such skill" }, 404);
    return json(res, {
      ...k,
      body: `## When to use this\n\nReach for it when a change is visual and a reviewer cannot tell from the diff whether it is right — a new screen, a layout that moves, anything where "it looks correct" is the acceptance test.\n\n## What it does\n\n- Finds how this project starts its app, and starts it.\n- Drives the routes the change touches and photographs each one, light and dark.\n- Attaches the set to the pull request with a one-line caption each.\n\n## Frontmatter\n\n\`\`\`\nname: ${k.name}\ndescription: ${k.description}\nallowed-tools: Bash, Read, Write\n\`\`\`\n\nFiretower stores the folder verbatim and interprets six fields.\n`,
      files: [
        { path: "SKILL.md", size: 1840, shared: false },
        { path: "scripts/shoot.ts", size: 7420, shared: false },
        { path: "references/playwright.md", size: 52010, shared: true },
      ],
    });
  }

  /* **Every session, not just `s_1`.** The child agents in the team rail are
     real sessions and the workspace opens them; only the manager's account
     was served, so every child fell through to the catch-all `[]` — which is
     truthy, so `data?.limits` passed the guard and `.find` threw. Opening a
     child from the team rail took the screen down to the error boundary.
     Found by `assert-connected.mjs` on its first run with the fifth
     outcome. */
  /* **⌘P had nothing to find.** The sheet opens, you type, and the worker's
     `find_files` fell through to the handler's `[]` — so the state the
     drawing draws, five of a hundred and forty-eight files with their
     directories beside them, could not be photographed. A checkout's worth
     of paths, filtered the way the worker filters them. */
  const search_in = /^\/api\/v1\/sessions\/([^/]+)\/files\/search$/.exec(path);
  if (search_in) {
    const q = (url.searchParams.get("q") ?? "").toLowerCase();
    const every = [
      "crates/ft-server/src/quota.rs",
      "crates/ft-server/tests/quota_band.rs",
      "web/app/components/QuotaMeter.tsx",
      "web/app/globals.css",
      "Cargo.toml",
      "crates/ft-server/src/main.rs",
      "crates/ft-worker/src/lib.rs",
      "desktop/src/ui/Home.tsx",
      "docs/STYLE.md",
      "package.json",
    ];
    return json(res, q ? every.filter((f) => f.toLowerCase().includes(q)) : every);
  }

  /* **Any session, by id.** Only `s_1` was served, so every child in the
     team rail fell through to the catch-all `[]` — and opening one took the
     Overview down, because `[]` has no `name`. That is the third crash from
     this one fixture gap, after the skill review and the account sheet. */
  const session_of = /^\/api\/v1\/sessions\/([^/]+)$/.exec(path);
  if (session_of && session_of[1] !== "s_1") {
    const found = dashboard().find((x) => x.id === session_of[1]);
    if (found) return json(res, found);
  }

  const account_of = /^\/api\/v1\/sessions\/([^/]+)\/account$/.exec(path);
  if (account_of && account_of[1] !== "s_1") {
    return json(res, { account: ACCOUNTS[0], limits: [], switches: [], chain: [] });
  }

  const review_of = /^\/api\/v1\/skills\/([^/]+)\/review$/.exec(path);
  if (review_of) {
    const held = SKILLS.find((k) => k.id === review_of[1]);
    if (!held) return json(res, { code: "NotFound", message: "no such skill" }, 404);
    return json(res, {
      name: held.name,
      description: held.description,
      body: "# Deploy runbook\n\nUse when somebody asks to ship, cut a release or roll back.\n\n## Steps\n\n1. Run `scripts/preflight.sh` and stop at the first failure.\n2. Promote staging to production.\n3. Watch the smoke suite for ten minutes.\n",
      files: [
        { path: "SKILL.md", size: 1840, executable: false, text: "# Deploy runbook\n\nUse when somebody asks to ship." },
        { path: "scripts/preflight.sh", size: 612, executable: true, text: "#!/usr/bin/env bash\nset -euo pipefail\ncargo test --workspace\n" },
        { path: "scripts/promote.sh", size: 934, executable: true, text: "#!/usr/bin/env bash\nset -euo pipefail\nfiretower deploy --promote staging\n" },
      ],
    });
  }

  /* ── The scenes the reconciliation could not reach ────────────────
     Every one of these fell through to the handler's `[]`, so the state the
     prototype draws for it could not be photographed at all. */

  /* A forwarded port, so the Preview tab has something to be. */
  if (/^\/api\/v1\/sessions\/[^/]+\/forwards$/.test(path)) {
    return json(res, {
      alreadyReachable: false,
      availableHere: true,
      forwards: [{ port: 3000, local: 53000, url: "http://localhost:53000" }],
    });
  }

  /* An ssh probe, with its three answers. */
  if (req.method === "POST" && path === "/api/v1/hosts/probe") {
    if (scene === "probe-fails") {
      return json(res, {
        reached: false,
        diagnosis: {
          at: new Date().toISOString(),
          cause: "AuthRefused",
          summary: "build-02 refused the key",
          detail: "Permission denied (publickey). The key is in the agent but the machine has not been told about it.",
          remedy: "Add Firetower's public key to ~/.ssh/authorized_keys on build-02.",
        },
      });
    }
    await new Promise((r) => setTimeout(r, scene === "probe-slow" ? 30_000 : 400));
    return json(res, { reached: true, diagnosis: null });
  }

  /* Dictation. Five states, and the client could reach none of them. */
  if (path === "/api/v1/voice") {
    return json(res, {
      configured: scene !== "voice-unset",
      mayConfigure: true,
    });
  }
  if (req.method === "POST" && path === "/api/v1/voice/ticket") {
    if (scene === "voice-rejected") {
      return json(res, { code: "Forbidden", message: "OpenAI refused the key: incorrect API key provided" }, 403);
    }
    return json(res, { url: "wss://example.invalid/realtime", token: "tok" });
  }
  if (req.method === "POST" && path === "/api/v1/voice/key") return json(res, { detail: "stored" });

  /* Connecting a git host: the device code, the token, and what came back.

     **Both of these now land.** They answered and changed nothing, so
     `/providers` went on saying the host was not connected and the half of
     the `code` step behind a connection was unreachable by driving — the
     only way to see it was to start in a scene that was already there. The
     client polls `/providers` until the authorization clears, so marking it
     here is what the poll is waiting for. */
  if (req.method === "POST" && /^\/api\/v1\/providers\/[^/]+\/authorize$/.test(path)) {
    nowConnected().add(path.split("/")[4]);
    return json(res, { userCode: "FTWR-8213", verificationUri: "https://github.com/login/device" });
  }
  if (req.method === "POST" && /^\/api\/v1\/providers\/[^/]+\/token$/.test(path)) {
    nowConnected().add(path.split("/")[4]);
    return json(res, { account: "kevin" });
  }
  if (/^\/api\/v1\/providers\/[^/]+\/connection$/.test(path)) {
    return json(res, { connected: scene === "host-connected", identity: scene === "host-connected" ? "kevin" : null });
  }
  if (/^\/api\/v1\/providers\/[^/]+\/identity$/.test(path)) {
    return json(res, { identity: "kevin", scopes: ["repo", "read:org"] });
  }

  if (path.endsWith("/readiness")) {
    return json(res, {
      user: "kevin",
      checks: [
        { name: "SSH", available: true, required: true, detail: "reached in 180ms", remedy: null },
        { name: "Worker", available: true, required: true, detail: "0.34.1, answering", remedy: null },
        { name: "git", available: true, required: true, detail: "2.49.0", remedy: null },
        { name: "node", available: true, required: true, detail: "22.11.0", remedy: null },
        { name: "Claude Code", available: scene !== "needs-signin", required: false, detail: scene === "needs-signin" ? "installed, not signed in" : "2.1.273", remedy: null },
      ],
    });
  }
  /* **An unmatched route is a 404, not an empty list.**
   *
   * This answered `[]` with a 200, and `[]` is truthy — so `data?.files`,
   * `data?.limits` and `data.name` all sailed past their guards and threw
   * one level in. That is three white screens from one line: the skill
   * review, the account sheet, and opening a child from the team rail. Each
   * was found on a different day by a different check, and all three would
   * have shown up at the first render if the mock had said "I do not serve
   * this" instead of "here is nothing".
   *
   * A real server 404s a path it does not have. So does this, now, and the
   * body says which path so the gap names itself in the console. */
  return json(res, { code: "NotFound", message: `the mock does not serve ${req.method} ${path}` }, 404);
});

/**
 * The event socket, answered and then silent.
 *
 * The client holds one for the page and reconnects with backoff when it is
 * refused, so refusing it would put a reconnect loop behind every screenshot.
 * Completing the handshake and sending nothing is what "quiet" looks like.
 */
/**
 * How often the mock agent reports having edited a file, in milliseconds.
 *
 * `FT_MOCK_EDITS=3000` is an agent writing a file every three seconds. Off by
 * default: every other scene here wants the quiet socket.
 */
const EDITS = Number(process.env.FT_MOCK_EDITS ?? 0);

/**
 * What kind of item the edit is reported as.
 *
 * The refresh in `Chat.tsx` counts `FileChange` and `CommandExecution` only, and
 * `classify` in `ft-core/src/normalise.rs` answers `McpToolCall` for anything
 * whose name carries `mcp` *before* it asks whether the name is an edit — so a
 * file written through an MCP server arrives as `McpToolCall` and that refresh
 * never sees it. `FT_MOCK_EDITS_KIND=McpToolCall` is that case.
 */
const EDIT_KIND = process.env.FT_MOCK_EDITS_KIND ?? "FileChange";

server.on("upgrade", (req, socket) => {
  const key = req.headers["sec-websocket-key"];
  const accept = createHash("sha1").update(`${key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`).digest("base64");
  socket.write(
    ["HTTP/1.1 101 Switching Protocols", "Upgrade: websocket", "Connection: Upgrade", `Sec-WebSocket-Accept: ${accept}`, "", ""].join("\r\n"),
  );
  socket.on("data", () => {});
  socket.on("error", () => {});

  if (!EDITS) return;
  /* An agent editing a file, on the stream, the way a real one reports it —
     so what the diff poll is for can be compared against what the socket
     already knows. See `FT_MOCK_EDITS` above. */
  let n = 0;
  const every = setInterval(() => {
    n++;
    push(socket, {
      t: "line",
      id: "s_1",
      events: [
        { lineNo: 100 + n * 2, type: "ItemStarted", item: `edit_${n}`, kind: EDIT_KIND, title: "changed", task: null },
        { lineNo: 101 + n * 2, type: "ItemCompleted", item: `edit_${n}`, status: "Completed" },
      ],
    });
  }, EDITS);
  socket.on("close", () => clearInterval(every));
  socket.on("error", () => clearInterval(every));
});



/**
 * A library with one of each kind in it, so the gallery's four sections and
 * its risk lines can be driven and photographed. `held` is the one an agent
 * wrote that is waiting to be read.
 */
const skill = (over) => ({
  id: "sk_x", name: "a-skill", description: "", version: 1, tokens: 310, bytes: 61270, files: 3,
  alwaysOn: false, builtin: false, held: false, mayShare: true, mayWrite: true,
  author: null, risk: [], defaultIn: [], path: "u/kevin", currentVersionId: "sv_1",
  createdAt: minutesAgo(9000), updatedAt: minutesAgo(90), ...over,
});
const SKILLS = [
  skill({
    id: "sk_1", name: "deploy-runbook", version: 0, held: true,
    description: "Deploy the control plane to staging, run the smoke suite, then promote. Use when somebody asks to ship, cut a release or roll back.",
    risk: ["hooks", "scripts"],
  }),
  skill({
    id: "sk_2", name: "firetower-surfaces", version: 4,
    description: "The surfaces Firetower runs on — web, desktop, iOS and Android, and the iPhone Duo's three postures — and which features belong on each.",
    alwaysOn: true,
  }),
  skill({
    id: "sk_3", name: "claude-api", version: 2, defaultIn: ["acme/web"], tokens: 1400,
    description: "Reference for the Claude API and the Anthropic SDK: model ids, pricing, params, streaming, tool use, MCP, caching and token counting.",
  }),
  skill({
    id: "sk_4", name: "dataviz", version: 1, tokens: 480,
    description: "Read before writing any chart, graph, plot or dashboard, in any medium. A form heuristic, a colour formula with a runnable validator, and mark specs.",
    risk: ["scripts"], defaultIn: ["acme/web"],
  }),
  skill({
    id: "sk_5", name: "pr-screenshots", version: 6,
    description: "Drive the app, take the screenshots a pull request needs, and attach them. Use when a change is visible to somebody.",
    risk: ["shell", "scripts"],
  }),
  skill({
    id: "sk_6", name: "skill-creator", version: 3, builtin: true, mayShare: false, mayWrite: false,
    path: "d/firetower", alwaysOn: true,
    description: "Write a new skill, or improve an existing one, and save it to the library.",
  }),
  skill({
    id: "sk_7", name: "incident-timeline", version: 2, mayShare: false, mayWrite: false,
    path: "d/platform", risk: ["tools"], tokens: 350,
    description: "Turn an incident channel into the note that goes to the customer. Use when somebody asks for a customer-facing write-up.",
  }),
];

/**
 * What a session is reading, in the shape `SessionSkills` actually has.
 *
 * **This route used to answer a bare array of ids**, and the contract has
 * always said an object — `{ selected, repos, alwaysOn }`. Every client reads
 * `data.selected`, which on an array is `undefined`, so the composer's skills
 * chip has read **0 skills** in every mock-driven demo, screenshot and e2e run
 * since the fixture was written, on a session the fixture meant to have two.
 * The handler in `crates/ft-server/src/api/skills.rs` is correct; this was the
 * mock being wrong about the contract, which is the worse of the two because
 * nothing fails — it just quietly draws a feature as absent.
 *
 * All three fields are populated, because two of them are what the picker's
 * defaults switch and its token meter are built out of: a fixture that
 * satisfies the type and leaves `repos` and `alwaysOn` empty gives back a
 * sheet with no switch, no provenance line and nothing to compare against.
 *
 * `held` stays out of `selected` and stays *in* the library, which is the
 * distinction worth being able to see: held content is never a skill's current
 * version, so `set_for_session` will not pin it — it is a row you can look at
 * and cannot turn on.
 */

/** What `chooseSkills` last set. `null` means the fixture's own answer. */
let pinned = null;
/** What `setRepoDefaults` last set, by repository id. */
let repoDefaults = {};

const alwaysOnIds = () => SKILLS.filter((k) => k.alwaysOn).map((k) => k.id);

const defaultsFor = (repoId, slug) =>
  repoDefaults[repoId] ?? SKILLS.filter((k) => k.defaultIn.includes(slug)).map((k) => k.id);

/** The session's repositories, deduplicated by repository the way
 *  `api::skills::repo_defaults` does — a checkout with no repository behind it
 *  contributes nothing, and two checkouts of one repository are one row. */
const sessionRepos = () => {
  const out = [];
  for (const c of checkouts) {
    if (!c.repoId || out.some((r) => r.repoId === c.repoId)) continue;
    out.push({ repoId: c.repoId, slug: c.slug, defaults: defaultsFor(c.repoId, c.slug) });
  }
  return out;
};

const sessionSkills = () => ({
  selected: pinned ?? SKILLS.filter((k) => !k.held).slice(0, 2).map((k) => k.id),
  repos: sessionRepos(),
  alwaysOn: alwaysOnIds(),
});

/** The library, with whatever `setRepoDefaults` has since been told. Only the
 *  repositories that were actually written are touched, so a skill defaulted
 *  somewhere outside this session keeps saying so. */
const library = () =>
  SKILLS.map((k) => {
    let on = k.defaultIn;
    for (const c of checkouts) {
      if (!c.repoId || !(c.repoId in repoDefaults)) continue;
      on = repoDefaults[c.repoId].includes(k.id)
        ? [...new Set([...on, c.slug])]
        : on.filter((slug) => slug !== c.slug);
    }
    return { ...k, defaultIn: on };
  });

/**
 * What Settings reads, which until the reconciliation was nothing at all.
 *
 * Every one of these paths fell through to the handler's `[]`, so People,
 * Teams, Directories, Vault and Profiles each drew their empty state against
 * the mock and could not be compared with the drawing at all. An empty list
 * is a state worth photographing — it is just not the one those five screens
 * are mostly in.
 */
/**
 * Everybody, as an administrator is told it.
 *
 * The same six as `COLLEAGUES` and three facts more per row — role, address and
 * switched-off state — which is the whole difference between the two
 * endpoints. **Every state a row can wear is in here**, because a fixture where
 * everybody is in the ordinary state makes the states that are wrong invisible
 * to every check at once: `tomas` predates addresses being asked for and has
 * never signed in, and `omar` is switched off.
 *
 * **Rebuilt by `POST /__reset`**, like the checkouts, because People is now
 * written to: a run that invites somebody would otherwise leave them behind for
 * the next one, and the second run of the same state photographs a different
 * screen from the first.
 */
const PEOPLE_START = () => [
  { id: "u_1", orgId: "o_1", username: "kevin", slug: "kevin", email: "kevin@acme.co", role: "admin", mustChangePassword: false, disabled: false },
  { id: "u_2", orgId: "o_1", username: "ana", slug: "ana", email: "ana@acme.co", role: "admin", mustChangePassword: false, disabled: false },
  { id: "u_3", orgId: "o_1", username: "lisa", slug: "lisa", email: "lisa@acme.co", role: "member", mustChangePassword: false, disabled: false },
  { id: "u_4", orgId: "o_1", username: "tomas", slug: "tomas", email: null, role: "member", mustChangePassword: true, disabled: false },
  { id: "u_5", orgId: "o_1", username: "priya", slug: "priya", email: "priya@acme.co", role: "member", mustChangePassword: false, disabled: false },
  { id: "u_6", orgId: "o_1", username: "omar", slug: "omar", email: "omar@acme.co", role: "member", mustChangePassword: false, disabled: true },
];

/** The same people as a member is told it: a name and an id, and nothing else. */
const COLLEAGUES_START = () =>
  PEOPLE_START().map((u) => ({ id: u.id, username: u.username, ...(u.id === "u_1" ? { slug: u.slug } : {}) }));

let PEOPLE = PEOPLE_START();
let COLLEAGUES = COLLEAGUES_START();

/* **`t_1` holds a grant and `t_3` holds none**, which is the pair the delete
   confirmation has two different sentences for — see `GRANTS` below. A fixture
   where every team was the same shape would photograph one of the two. */
const TEAMS_START = () => [
  { id: "t_0", name: "Everyone", everyone: true, members: 6 },
  { id: "t_1", name: "Platform", everyone: false, members: 4 },
  { id: "t_2", name: "Design", everyone: false, members: 2 },
  { id: "t_3", name: "Support", everyone: false, members: 3 },
];
let TEAMS = TEAMS_START();

/** Rebuilt by `POST /__reset`, like the checkouts and the people — Teams is
 *  written to now, so a run that makes one would otherwise leave it behind. */
const TEAM_MEMBERS_START = () => ({
  t_0: [...COLLEAGUES],
  t_1: COLLEAGUES.slice(0, 4),
  t_2: COLLEAGUES.slice(2, 4),
  t_3: COLLEAGUES.slice(3),
});
let TEAM_MEMBERS = TEAM_MEMBERS_START();

/* Rebuilt by `POST /__reset`, like the teams and the grants, because the
   sharing sheet can make one — and a directory left over from the last run is
   a row nobody put there. `environments` and `projects` are in the contract's
   `Directory` and were missing here, so every count the delete refusal rests
   on read `undefined`. */
const DIRECTORIES_START = () => [
  { id: "d_1", name: "Platform", slug: "platform", level: "admin", workspaces: 12, skills: 4, secrets: 3, hosts: 1, agentAccounts: 2, environments: 2, projects: 1 },
  { id: "d_2", name: "Design", slug: "design", level: "writer", workspaces: 5, skills: 2, secrets: 1, hosts: 0, agentAccounts: 1, environments: 0, projects: 0 },
  { id: "d_3", name: "Firetower", slug: "firetower", level: "viewer", workspaces: 31, skills: 7, secrets: 6, hosts: 1, agentAccounts: 3, environments: 1, projects: 2 },
];
let DIRECTORIES = DIRECTORIES_START();

const GRANTS_START = () => ({
  d_1: [
    { subjectKind: "person", subjectId: "u_1", subjectName: "kevin", level: "admin" },
    { subjectKind: "team", subjectId: "t_1", subjectName: "Platform", level: "writer" },
    { subjectKind: "person", subjectId: "u_4", subjectName: "tomas", level: "viewer" },
  ],
  d_2: [{ subjectKind: "team", subjectId: "t_2", subjectName: "Design", level: "writer" }],
  d_3: [{ subjectKind: "team", subjectId: "t_0", subjectName: "Everyone", level: "viewer" }],
});
let GRANTS = GRANTS_START();

/* ── Where a thing is filed, and who can reach it ──────────────────────
   **Nothing here answered `/api/v1/access`**, so every screen carrying a
   *Who can access it* chip opened on "Reading…" and the move that sheet
   exists for could not be driven against this mock at all — the state was
   unreachable rather than merely unphotographed, which is the finding
   `states.mjs` says to record rather than work around.

   One map from `kind:id` to a path, because a path is the only thing filing
   changes: `api/access.rs` moves nothing, hands over no ownership, and reads
   the grants off wherever the thing now sits. Seeded from the vault, which is
   the one fixture that already said where its things live. */
const FILED_START = () => ({
  "secret:se_1": "u/kevin",
  "secret:se_2": "u/kevin",
  "secret:se_3": "d/platform",
  "secret:se_4": "d/platform",
});
let FILED = FILED_START();

/** Let into one thing rather than into the directory holding it. */
const EXCEPTIONS_START = () => ({
  "secret:se_3": [{ subjectKind: "person", subjectId: "u_3", name: "ana", level: "viewer" }],
});
let EXCEPTIONS = EXCEPTIONS_START();

/** The path a thing is at. Everything unfiled is this person's own. */
const filedAt = (kind, id) => FILED[`${kind}:${id}`] ?? "u/kevin";

/** Filing is a path change, and the vault's own list has to say the same thing. */
const fileAt = (kind, id, path) => {
  FILED[`${kind}:${id}`] = path;
  const secret = kind === "secret" && SECRETS.held.find((h) => h.id === id);
  if (secret) {
    secret.path = path;
    secret.scope = path;
    secret.mine = path.startsWith("u/");
  }
};

/** `AccessOf`: where it is, whether this person may move it, and every route in. */
const accessOf = (kind, id) => {
  const path = filedAt(kind, id);
  const directory = path.startsWith("d/")
    ? (DIRECTORIES.find((d) => `d/${d.slug}` === path) ?? null)
    : null;
  const owner = { subjectKind: "person", subjectId: USER.id, name: USER.username, level: "admin", route: "owner" };
  const through = directory
    ? (GRANTS[directory.id] ?? []).map((g) => ({
        subjectKind: g.subjectKind,
        subjectId: g.subjectId,
        name: g.subjectName,
        level: g.level,
        route: "directory",
      }))
    : [];
  const only = (EXCEPTIONS[`${kind}:${id}`] ?? []).map((e) => ({ ...e, route: "exception" }));
  return { path, mayShare: true, directory, who: [owner, ...through, ...only] };
};

/* Rebuilt by `POST /__reset`, because filing one rewrites its path in place
   and a run that moved a key would otherwise hand the next one the move. */
const SECRETS_HELD_START = () => [
  { id: "se_1", scope: "u/kevin", name: "ANTHROPIC_API_KEY", path: "u/kevin", mine: true },
  { id: "se_2", scope: "u/kevin", name: "LINEAR_API_KEY", path: "u/kevin", mine: true },
  { id: "se_3", scope: "d/platform", name: "STAGING_DEPLOY_TOKEN", path: "d/platform", mine: false },
  { id: "se_4", scope: "d/platform", name: "SENTRY_DSN", path: "d/platform", mine: false },
];

/* The vault, with one of each: a key of this person's own, one a directory
   holds for everybody, and the access log the reveal line points at. */
const SECRETS = {
  rootKey: "ft-root-2026-04",
  intact: true,
  brokenAt: null,
  held: SECRETS_HELD_START(),
  access: [
    { id: 3, name: "STAGING_DEPLOY_TOKEN", scope: "d/platform", action: "revealed", at: minutesAgo(40), reason: "read by kevin" },
    { id: 2, name: "ANTHROPIC_API_KEY", scope: "u/kevin", action: "used", at: minutesAgo(190), reason: "Quota meter rounding" },
    { id: 1, name: "SENTRY_DSN", scope: "d/platform", action: "stored", at: minutesAgo(5000), reason: "filed by ana" },
  ],
};

/* **`placement` is `here | new | lead`**, not a directory. Every role here
   carried "Yours" or "Platform" — which is `path`'s job — so no screen was
   ever shown a real placement: the list drew "lead picks where" for all
   three, and the editor's coercion fired on every open. */
const role = (over) => ({
  id: "r_x", name: "A profile", does: "", instructions: "", path: "u/kevin",
  placement: "here", agent: "ClaudeCode", account: null, machine: null,
  isDefault: false, canDelegate: false, delegateScope: [], skillScope: [],
  includeAlwaysOn: true, includeRepoDefaults: true,
  mayShare: true, mayWrite: true, settings: { model: null, effort: null, mode: null, sandbox: null },
  createdAt: minutesAgo(20000), updatedAt: minutesAgo(400), ...over,
});
const ROLES = [
  role({
    id: "r_1", name: "Reviewer", isDefault: true,
    does: "Reads a change and says what is wrong with it. Never writes.",
    instructions: "Read the diff. Report defects with a file and a line. Do not edit anything.",
    settings: { model: "claude-opus-5", effort: "high", mode: "read-only", sandbox: null },
  }),
  role({
    id: "r_2", name: "Release captain", canDelegate: true, delegateScope: ["r_1"],
    placement: "new", machine: "h_1",
    does: "Cuts a release, watches the smoke suite, and rolls back when it fails.",
    instructions: "Follow the deploy runbook. Stop at the first failing check and say so.",
    settings: { model: "claude-sonnet-5", effort: "medium", mode: null, sandbox: "workspace" },
  }),
  role({
    /* **Open on all three**, which is what a profile that commits to nothing
       looks like on the wire: `placement: "lead"`, no engine, no machine, and
       no subscription — the owner's default for whatever engine it ends up on.
       Without one of these the editor's open states could only be photographed
       on a profile that does not exist yet. */
    id: "r_4", name: "Documentation reviewer",
    placement: "lead", agent: null, machine: null, account: null, canDelegate: true,
    does: "Turns a change into words somebody outside can read, then checks the words against the diff.",
    instructions: "Read the diff, then the docs. Say which sentences are now wrong.",
  }),
  role({
    /* An open *machine* under a committed engine and placement: the state the
       Machines screen's cleanup block is about, and the row that reads
       "new workspace, any machine". */
    id: "r_5", name: "Load tester", path: "u/kevin",
    placement: "new", machine: null, agent: "Codex",
    does: "Hammers a branch until something gives, on whatever is free.",
    instructions: "Ramp until it breaks. Report the shape of the failure, not just the number.",
  }),
  role({
    /* **`lead` on a profile somebody else administers.** Readable here and not
       writable — not because the value is retired (the server takes all three
       now), but because the directory is not this person's. */
    id: "r_3", name: "Triager", path: "d/platform", placement: "lead", mayWrite: false, mayShare: false,
    does: "Reads an inbox of issues and files each one where it belongs.",
    instructions: "Label, assign and close duplicates. Ask before closing anything with a customer on it.",
    settings: { model: "claude-haiku-4-5", effort: null, mode: null, sandbox: null },
  }),
];

/* ── Agent teams ─────────────────────────────────────────────────────
   Delegation, as the thing you can see. A team is a lead and a tree of
   positions; a position references a profile and may add instructions that
   apply only there.

   **Two of them, sharing a profile**, because that is the case the whole
   model exists for and the one a single team cannot photograph: the Reviewer
   leads Release and also holds a position in Product, with different children
   in each. And **two positions of one profile under one parent** — the two
   Load testers in Product — because `extraInstructions` is the only thing
   that tells those apart, on the card and in the refusal a `spawn` gets. */
const position = (over) => ({
  id: "pos_x", parent: null, profile: "r_1", name: "A profile", does: "",
  agent: "ClaudeCode", redacted: false, extraInstructions: "", ordinal: 0, ...over,
});
const AGENT_TEAMS = [
  {
    id: "team_product", path: "u/kevin", name: "Product",
    mayWrite: true, mayShare: true, schedules: 1,
    createdAt: minutesAgo(9000), updatedAt: minutesAgo(300),
    positions: [
      position({ id: "pos_1", parent: null, profile: "r_2", name: "Release captain", does: "Cuts a release, watches the smoke suite, and rolls back when it fails.", ordinal: 0 }),
      position({ id: "pos_2", parent: "pos_1", profile: "r_1", name: "Reviewer", does: "Reads a change and says what is wrong with it. Never writes.", ordinal: 0 }),
      position({ id: "pos_3", parent: "pos_1", profile: "r_5", name: "Load tester", agent: "Codex", does: "Hammers a branch until something gives, on whatever is free.", ordinal: 1, extraInstructions: "Owns the web client." }),
      position({ id: "pos_4", parent: "pos_1", profile: "r_5", name: "Load tester", agent: "Codex", does: "Hammers a branch until something gives, on whatever is free.", ordinal: 2, extraInstructions: "Owns the API and the migrations." }),
      position({ id: "pos_5", parent: "pos_3", profile: "r_4", name: "Documentation reviewer", agent: null, does: "Turns a change into words somebody outside can read.", ordinal: 0 }),
    ],
  },
  {
    /* The same Reviewer profile, leading here with nothing under it. Adding a
       profile that leads elsewhere must bring none of that team with it. */
    id: "team_docs", path: "d/platform", name: "Docs",
    mayWrite: true, mayShare: false, schedules: 0,
    createdAt: minutesAgo(4000), updatedAt: minutesAgo(90),
    positions: [
      position({ id: "pos_6", parent: null, profile: "r_1", name: "Reviewer", does: "Reads a change and says what is wrong with it. Never writes.", ordinal: 0 }),
      position({ id: "pos_7", parent: "pos_6", profile: "r_4", name: "Documentation reviewer", agent: null, does: "Turns a change into words somebody outside can read.", ordinal: 0 }),
    ],
  },
];

/* Enough to list; the kinds page is what the git-host picker offers. */
/**
 * What this server can talk to, as `KindInfo` — the shape the client actually
 * reads.
 *
 * **It was a different shape entirely**: `kind`/`defaultHost`/`ways`/
 * `tokenUrl`, which is nothing `useListKinds`'s consumers look for. So the
 * kind picker — the one place the product ever says what it supports — drew
 * three nameless rows all reading *your own server*, and the hosted forms
 * were missing altogether. Nothing caught it because no state drove the list
 * far enough to read it.
 *
 * `selfHostedLabel` is the field that matters most here: it is what tells
 * somebody with an Enterprise install or a Forgejo that this product can talk
 * to it at all, and it is why the hosted and the self-hosted forms are
 * separate rows rather than one brand.
 */
const PROVIDER_KINDS = [
  { id: "github", label: "GitHub", selfHostedLabel: "GitHub Enterprise Server", changeNoun: "pull request", authModes: ["device", "token"], hostedBaseUrl: "https://github.com", selfHosted: false, appPage: "/settings/applications/new", appSteps: ["Tick **Enable Device Flow**", "Leave the callback URL blank"], tokenSteps: ["Make a token with **repo** and **read:org**"] },
  { id: "gitlab", label: "GitLab", selfHostedLabel: "GitLab self-managed", changeNoun: "merge request", authModes: ["device", "token"], hostedBaseUrl: "https://gitlab.com", selfHosted: false, appPage: "/-/profile/applications", appSteps: ["Untick **Confidential**", "Scopes: **api**, **read_repository**"], tokenSteps: ["Make a token with **api** and **read_repository**"] },
  { id: "gitea", label: "Gitea", selfHostedLabel: "Gitea or Forgejo", changeNoun: "pull request", authModes: ["token"], hostedBaseUrl: null, selfHosted: true, appPage: "/user/settings/applications", appSteps: [], tokenSteps: ["Make a token with the **user** scope"] },
];

const TRACKERS = [
  { id: "gh_1", kind: "github", label: "GitHub", host: "github.com", connected: true, auth: "gitProvider", kinds: ["issue", "pullRequest"], changeNoun: "pull request", scopeKind: "repos", keyUrl: null, secret: null, path: null },
  { id: "tr_linear", kind: "linear", label: "Linear", host: "linear.app", connected: false, auth: "apiKey", kinds: ["ticket"], changeNoun: "change", scopeKind: "teams", keyUrl: "https://linear.app/settings/api", secret: null, path: null },
];

/**
 * What an upgrade would write, and one half-run upgrade.
 *
 * `Updates` draws three things — what is running, what the next version would
 * write over, and a run in progress — and only the first could be reached:
 * `/api/v1/updates/plan` and `/api/v1/updates/runs` both fell through to the
 * handler's `[]`, so pressing Upgrade drew an empty sheet.
 */
const PLAN = {
  version: "0.35.0",
  updaterUpgrade: false,
  envMissing: ["FT_OBJECT_STORE_URL"],
  files: [
    { name: "docker-compose.yml", verdict: "Update", releaseChange: "ft-server pinned to 0.35.0; a new `objects` service", yourEdits: null },
    { name: ".env", verdict: "Edited", releaseChange: "two new keys", yourEdits: "you set FT_LOG=debug" },
    { name: "Caddyfile", verdict: "Unchanged", releaseChange: null, yourEdits: null },
    { name: "objects.yml", verdict: "New", releaseChange: "the object store's own compose file", yourEdits: null },
    { name: "run-local.sh", verdict: "Unshipped", releaseChange: null, yourEdits: "yours; the release does not carry it" },
  ],
};

const step = (position, title, target, state, over = {}) => ({
  position, title, target, state, log: "", detail: null,
  startedAt: state === "pending" ? null : minutesAgo(6 - position),
  finishedAt: state === "running" || state === "pending" ? null : minutesAgo(5 - position),
  ...over,
});
const RUNNING = {
  id: "ur_2",
  state: "running",
  fromVersion: "0.34.1",
  toVersion: "0.35.0",
  whenIdle: false,
  targets: { controlPlane: true, hostIds: ["h_1"] },
  startedBy: "kevin",
  createdAt: minutesAgo(6),
  startedAt: minutesAgo(6),
  finishedAt: null,
  error: null,
  steps: [
    step(0, "Back up the database", "control plane", "done", { detail: "41 MB to /var/lib/firetower/backups" }),
    step(1, "Write the compose file", "control plane", "done"),
    step(2, "Pull 0.35.0", "control plane", "running", { detail: "layer 3 of 7" }),
    step(3, "Restart the control plane", "control plane", "pending"),
    step(4, "Upgrade the worker", "this Mac", "pending"),
  ],
};
const DONE_RUN = {
  ...RUNNING,
  id: "ur_1",
  state: "succeeded",
  fromVersion: "0.33.2",
  toVersion: "0.34.1",
  createdAt: minutesAgo(21600),
  startedAt: minutesAgo(21600),
  finishedAt: minutesAgo(21580),
  steps: RUNNING.steps.map((t) => ({ ...t, state: "done", detail: null })),
};

const TASKS = {
  more: false,
  next: null,
  tasks: [
    { id: "github:acme/web#5138", key: "#5138", kind: "issue", source: "github", state: "open", title: "Quota meter rounds the wrong way at 99.5%", repo: "acme/web", url: "https://example.invalid/5138", updatedAt: minutesAgo(35), body: "The meter reads 100% before the band is reached.", labels: [{ name: "bug", colour: "d73a4a" }], assignees: [{ login: "kevin", avatar: null }] },
    { id: "github:acme/api#812", key: "#812", kind: "issue", source: "github", state: "open", title: "Webhook signatures from Gitea are refused", repo: "acme/api", url: "https://example.invalid/812", updatedAt: minutesAgo(220), body: "Gitea signs with SHA-256.", labels: [{ name: "tracker", colour: "0e8a16" }], assignees: [] },
    { id: "github:acme/web#5141", key: "#5141", kind: "pullRequest", source: "github", state: "open", title: "Light mode for the whole app", repo: "acme/web", url: "https://example.invalid/5141", updatedAt: minutesAgo(90), body: null, labels: [], assignees: [{ login: "ana", avatar: null }] },
    { id: "github:acme/jobs#77", key: "#77", kind: "issue", source: "github", state: "open", title: "Backfill the invoice index out of hours", repo: "acme/jobs", url: "https://example.invalid/77", updatedAt: minutesAgo(1500), body: null, labels: [{ name: "chore", colour: "cfd3d7" }], assignees: [] },
    /* **A task that names no repository**, which the seeded home has to say
       rather than leaving two controls looking broken. Every fixture named
       one, so the state could not be driven at all. */
    { id: "github:acme#91", key: "#91", kind: "issue", source: "github", state: "open", title: "Decide whether we keep the v1 embed", repo: null, url: "https://example.invalid/91", updatedAt: minutesAgo(600), body: null, labels: [], assignees: [] },
  ],
};

/**
 * One real file, so the viewer has something to be.
 *
 * Every path used to answer `[]` — the fall-through — which meant the code
 * pane, the gutter, the syntax layer and the note-on-a-selection could not be
 * driven or photographed at all. This is the file the design's own artifact
 * uses as its example, with a hunk attributed to this session so the gutter
 * has lines to mark.
 */
const QUOTA_RS = `// The quota band, and where it starts.
//
// A plan with no soft limit has no band at all: amber at 80% of a
// ceiling nobody was told about is a warning you cannot act on.

use std::time::Duration;

#[derive(Debug, Clone)]
pub struct Band {
    soft: Option<u64>,
    hard: u64,
}

impl Band {
    // Where amber begins, or None when it never does.
    pub fn amber_at(&self) -> Option<u64> {
        let soft = self.soft?;
        Some(soft * 80 / 100)
    }

    pub fn ratio(&self, used: u64) -> f64 {
        used as f64 / self.hard as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_soft_limit_has_no_band() {
        let b = Band { soft: None, hard: 1_000 };
        assert!(b.amber_at().is_none());
    }
}
`;

/** Text, by path. Anything else is still an empty answer. */
const FILES = {
  "src/quota.rs": QUOTA_RS,
  "package.json": '{\n  "name": "acme-web",\n  "private": true,\n  "version": "0.4.0"\n}\n',
  "README.md": "# acme/web\n\nThe customer-facing app.\n\n- `src/quota.rs` is the band\n- `app/` is the routes\n",
};

/**
 * The hunk this session wrote in `src/quota.rs`.
 *
 * Lines 14-19 — `impl Band` and `amber_at` — so the gutter marks them, the
 * header says `+6`, and the count is clamped to a file of 33 lines rather
 * than reporting more touched than there are.
 */
const QUOTA_DIFF = [
  {
    at: "src/quota.rs",
    path: "src/quota.rs",
    added: 6,
    removed: 1,
    binary: false,
    patch: [
      "diff --git a/src/quota.rs b/src/quota.rs",
      "index 1111111..2222222 100644",
      "--- a/src/quota.rs",
      "+++ b/src/quota.rs",
      "@@ -13,2 +13,7 @@ pub struct Band {",
      "-impl Band {}",
      "+impl Band {",
      "+    // Where amber begins, or None when it never does.",
      "+    pub fn amber_at(&self) -> Option<u64> {",
      "+        let soft = self.soft?;",
      "+        Some(soft * 80 / 100)",
      "+    }",
    ].join("\n"),
  },
];

/**
 * The workspace tree the generated diff implies, one directory at a time.
 *
 * `bigDiff` writes into `web/src/auth`, so this answers `web`, `web/src`,
 * `web/src/auth` and nothing else — which is all the tree asks for.
 */
function listing(path) {
  if (!BIG) {
    // A small tree, for the `@` list's second section.
    const tree = {
      "": [["app", true], ["components", true], ["docs", true], ["src", true], ["package.json", false], ["README.md", false]],
      app: [["checkout", true], ["pricing", true], ["layout.tsx", false], ["page.tsx", false]],
      "app/checkout": [["page.tsx", false], ["form.tsx", false]],
      src: [["ui", true], ["api", true], ["paths.ts", false], ["quota.rs", false]],
      "src/ui": [["Chat.tsx", false], ["Composer.tsx", false]],
      docs: [["artifacts.md", false], ["mentions.md", false], ["shot.png", false]],
    };
    return (tree[path] ?? []).map(([name, directory]) => ({ name, directory, link: false, bytes: directory ? 0 : 2048 }));
  }
  const dirs = { "": "web", web: "src", "web/src": "auth" };
  if (path in dirs) return [{ name: dirs[path], directory: true, link: false, bytes: 0 }];
  if (path !== "web/src/auth") return [];
  return bigDiff(true).map((f) => ({
    name: f.path.split("/").pop(),
    directory: false,
    link: false,
    bytes: 1024,
  }));
}

/** One text frame, server to client — unmasked, which is the server's half. */
function push(socket, frame) {
  const body = Buffer.from(JSON.stringify(frame));
  let head;
  if (body.length < 126) {
    head = Buffer.from([0x81, body.length]);
  } else if (body.length < 65536) {
    head = Buffer.alloc(4);
    head[0] = 0x81;
    head[1] = 126;
    head.writeUInt16BE(body.length, 2);
  } else {
    head = Buffer.alloc(10);
    head[0] = 0x81;
    head[1] = 127;
    head.writeBigUInt64BE(BigInt(body.length), 2);
  }
  socket.write(Buffer.concat([head, body]));
}

server.listen(PORT, () => console.log(`mock control plane on http://localhost:${PORT}`));
