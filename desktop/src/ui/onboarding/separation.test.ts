/**
 * The onboarding does not ask what kind of deployment this is, and it is
 * mounted in one place.
 *
 * ## The trap
 *
 * `ui/config/organisation.ts` exports `deploymentMode()`, and it is
 * hardcoded:
 *
 *     export function deploymentMode(): DeploymentMode {
 *       return "self-hosted";
 *     }
 *
 * So every deployment answers *self-hosted*, Firetower Cloud included, and
 * anything branching on it gets the distinction backwards. The function's
 * own comment says why it is that way — there is no representation of
 * hosted-versus-self-hosted anywhere in the product, and how a deployment
 * declares itself hosted is a product decision nobody has taken. It has bitten
 * twice in a day.
 *
 * **The onboarding does not need it.** `deploymentMode()` would answer *who
 * operates this deployment*; the only question this flow asks is *does this
 * deployment sell organisations*, and `GET /api/v1/bootstrap` has answered
 * that with `billingUrl` since the buy flow shipped. They are different
 * questions, and conflating them is how this bites a third time.
 *
 * ## Why a source read rather than a convention
 *
 * A convention is a sentence in a file somebody has to have read. This is
 * the shape
 * `api::machines::tests::no_answer_from_firetower_cloud_is_propagated_to_a_client`
 * uses on the server: it reads its own module's text and fails on the line
 * that breaks the rule. The whole defence here is *nothing new may read a
 * deployment flag*, and that is a property of the source, so the source is
 * what is checked.
 *
 * The second half — the import count — is the other half of the same rule.
 * The deployment question is answered **once**, in `Gate`, from
 * `useBootstrap()`. A flow mounted from two places is a flow with two
 * answers to that question, and the second one will be the wrong one.
 */
import { describe, expect, it } from "vitest";
import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { join, sep } from "node:path";

const HERE = fileURLToPath(new URL(".", import.meta.url));
const SRC = fileURLToPath(new URL("../../", import.meta.url));

/**
 * Every `.ts`/`.tsx` under `ui/onboarding/` that ships, read once.
 *
 * **Tests excluded, and that is not a hole.** The rule is about what the
 * product does at runtime: a test naming `deploymentMode` to assert it is
 * absent is the opposite of the defect. This file could not otherwise refer
 * to the thing it forbids. The list is asserted to contain named files
 * below, so the exclusion cannot quietly become everything.
 *
 * **It recurses, and it did not.** `readdirSync(HERE)` reads one level, so
 * every assertion below ran over the six files beside this one and over
 * none of `steps/` — the seven step components, which are the files the
 * rule exists to protect and the only ones a deployment flag would
 * plausibly be reached for. A guard that scans the wrong depth has never
 * looked at its subject. `steps/Pay.tsx` is named in the inventory below so
 * the depth cannot quietly go back.
 */
function underHere(dir: string, found: { name: string; text: string }[] = []) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) underHere(full, found);
    else if (/\.tsx?$/.test(entry.name) && !/\.test\.tsx?$/.test(entry.name)) {
      /* Named relative to this directory, so `steps/Pay.tsx` reads as
         itself in a failure rather than as `Pay.tsx` beside the surface. */
      found.push({
        name: full.slice(HERE.length).split(sep).join("/"),
        text: readFileSync(full, "utf8"),
      });
    }
  }
  return found;
}

const ours = underHere(HERE);

/** Every source file in `desktop/src`, excluding this directory. */
function everythingElse(dir: string, found: { path: string; text: string }[] = []) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) {
      if (entry.name !== "node_modules" && join(full, "/") !== HERE) everythingElse(full, found);
    } else if (/\.tsx?$/.test(entry.name)) {
      found.push({ path: full.slice(SRC.length), text: readFileSync(full, "utf8") });
    }
  }
  return found;
}

describe("the onboarding never reads a deployment flag", () => {
  it("has files to check", () => {
    /* Without this the assertions below are green over an empty list, which
       is the vacuous-guard failure this programme has shipped twice: three
       assertions that pressed a key which had just been unbound. Named
       files rather than a count, so dropping one is a failure rather than a
       smaller number. */
    const names = ours.map((f) => f.name).sort();
    expect(names).toContain("Onboarding.tsx");
    expect(names).toContain("TowerScene.tsx");
    /* **The six steps, each by name.** They live a directory down and
       were scanned by nothing: `readdirSync` reads one level. Every one is
       listed rather than counted, so a step that stops being checked is a
       failure that says which. `Task` was here and is deleted with the step
       — see `steps.ts`. */
    for (const step of ["Where", "Computer", "Pay", "Agent", "Code", "Ready"]) {
      expect(names, `steps/${step}.tsx is not being checked`).toContain(`steps/${step}.tsx`);
    }
    expect(ours.length).toBeGreaterThan(12);
  });

  it.each(["deploymentMode", "DeploymentMode", "mayOperateDeployment"])(
    "never mentions %s",
    (name) => {
      const offenders = ours
        .filter(({ text }) =>
          text
            .split("\n")
            /* The prose above and in `Gate` is allowed to name the trap —
               describing it is how it stays closed. A line that *imports* or
               *calls* it is not. */
            .some((line) => !/^\s*\*/.test(line) && line.includes(name)),
        )
        .map((f) => f.name);
      expect(offenders).toEqual([]);
    },
  );

  it("imports nothing from ui/config/organisation", () => {
    const offenders = ours
      .filter(({ text }) => /from\s+["'][^"']*config\/organisation["']/.test(text))
      .map((f) => f.name);
    expect(offenders).toEqual([]);
  });

  /**
   * And the question it *does* ask is the server's, not the client's.
   *
   * Stated as a negative so it cannot be satisfied by accident: nothing here
   * decides for itself whether this deployment sells organisations.
   */
  it("never decides for itself whether this deployment sells anything", () => {
    const offenders = ours.filter(({ text }) => /\bbillingUrl\b/.test(text)).map((f) => f.name);
    expect(offenders).toEqual([]);
  });
});

describe("the onboarding is mounted in one place", () => {
  /**
   * **Mounting the surface and reading its words are different things.**
   *
   * The rule worth enforcing is that the flow is *drawn* from one condition,
   * because that condition is the deployment question and two of them is two
   * answers. Importing a string is not drawing anything, and `CloudSignIn`
   * has to import seven of them — the door is the flow's first step and its
   * words are the flow's words.
   *
   * So the two are counted separately. The mount list is the one that keeps
   * the trap shut.
   */
  const MOUNTS = ["App.tsx", "ui/Connect.tsx"];
  const READERS = ["ui/CloudSignIn.tsx", "ui/cloud-signin.test.tsx"];
  /**
   * **The flow's one mount in the product, which is T10 and is this
   * list's whole reason for existing.**
   *
   * `Gate.tsx` imports `Flow` rather than `Onboarding`: the surface is
   * drawn by the flow, and the flow is drawn by one condition in one file.
   * It is kept apart from `MOUNTS` because the two lists answer different
   * questions — *who draws the chrome* and *who decides a customer is in
   * the onboarding at all* — and only the second one can put the tower on
   * a self-hosted box.
   *
   * **A second name here is the review**, and a much harder one than a
   * second `MOUNTS` entry: the deployment question is answered off
   * `/bootstrap` in one place, and two places is two answers that are free
   * to disagree.
   */
  const FLOW = ["ui/Gate.tsx"];

  /** Files importing anything under `ui/onboarding/`, by path. */
  const importers = everythingElse(SRC)
    .filter(({ text }) => /(?:from|import\()\s*["'][^"']*ui\/onboarding\//.test(text))
    .map((f) => f.path.split(sep).join("/"))
    .sort();

  /**
   * The surface itself, drawn from exactly two places.
   *
   * `App.tsx` is the dev-only preview — `import.meta.env.DEV`, lazy, not in
   * a production bundle. `Connect.tsx` is the door's frame: the first step
   * happens before a session exists, so it cannot be `Gate`'s. `Gate.tsx` is
   * the third and arrives with T10, behind `boot.data?.billingUrl` with
   * `boot.isPending || boot.isError` holding in front of it.
   *
   * **A new name here is the review.** Adding one is cheap; it has to come
   * with a sentence saying why a second surface may draw a flow whose whole
   * safety property is that it is drawn from one condition.
   */
  it("draws the surface only from the sites named here", () => {
    const drawn = everythingElse(SRC)
      .filter(({ text }) => /(?:from|import\()\s*["'][^"']*ui\/onboarding\/Onboarding/.test(text))
      .map((f) => f.path.split(sep).join("/"))
      .sort();
    expect(drawn).toEqual([...MOUNTS].sort());
  });

  /** And everything else that reaches into the directory is named too. */
  it("is read from the sites named here and nowhere else", () => {
    expect(importers).toEqual([...MOUNTS, ...READERS, ...FLOW].sort());
  });

  /**
   * **The flow is mounted from one file, and that file is `Gate`.**
   *
   * Asserted separately from the list above because it is the rule the
   * whole separation rests on. `OnboardingPreview` mounts `Flow` too and is
   * inside the directory, behind `import.meta.env.DEV` at its one call
   * site — so it is not in `everythingElse` and cannot widen this.
   */
  it("mounts the flow itself only from Gate", () => {
    const mounting = everythingElse(SRC)
      .filter(({ text }) => /(?:from|import\()\s*["'][^"']*ui\/onboarding\/Flow["']/.test(text))
      .map((f) => f.path.split(sep).join("/"))
      .sort();
    expect(mounting).toEqual(FLOW);
  });

  /**
   * **And the condition it is mounted behind**, read off the source,
   * because the shape of that condition is the self-hosted guarantee.
   *
   * Two halves, both required and neither sufficient. `billingUrl` is the
   * deployment's own answer about itself — never `deploymentMode()`, which
   * is hardcoded `"self-hosted"` and would get every cloud customer
   * backwards. And the hold: `boot.data` is undefined while the read is
   * pending *and* while it has failed, and a guard that asked only about
   * pending reads a failure as *this deployment sells nothing*, which is
   * `9caa6d4f` shipped a third time.
   */
  it("mounts it behind the deployment's own answer, with the hold in front", () => {
    /* **The code, not the prose**, and the prose here names every one of
       these while explaining the trap. */
    const gate = readFileSync(join(SRC, "ui/Gate.tsx"), "utf8")
      .replace(/\/\*[\s\S]*?\*\//g, "")
      .replace(/^\s*\/\/.*$/gm, "");

    /* **The mount itself, first.** Both strings below were in this file
       before T10 — the buy flow is behind `billingUrl` and the
       no-organisation door already held for a pending-or-failed read — so
       on their own they are green against a build with the whole T10
       branch deleted. Naming `<Flow` is what makes the rest of this case
       about T10 rather than about its neighbours. */
    expect(gate).toMatch(/<Flow\b/);
    expect(gate).toContain("boot.data?.billingUrl");
    expect(gate).toContain("boot.isPending || boot.isError");

    /* §5's trap: the deployment question is `/bootstrap`'s, never
       `deploymentMode()`, which is hardcoded `"self-hosted"`. */
    expect(gate).not.toContain("deploymentMode");
    expect(gate).not.toContain("config/organisation");

    /* **What this case does not prove**, said here rather than implied: a
       source read cannot tell you which screen a given server answer
       produces, only which words are in the file. That is
       `onboarding/self-hosted-gate.test.tsx` — four byte-identical goldens
       for the self-hosted states and T10's criterion for the cloud ones —
       and it is the only layer that can. This is the grep §4 asks a
       reviewer to be able to run. */
    expect(gate).not.toContain("the hardest rule in the brief");
  });

  /* The control: a filter that matched nothing would make both lists empty
     and both assertions a comparison of two empty arrays. */
  it("found the importers it is asserting about", () => {
    expect(importers.length).toBeGreaterThanOrEqual(5);
  });

  it("is not reachable from Routes.tsx", () => {
    /* The flow has no address of its own. It is drawn by `Gate` in place of
       its children, the way `Setup`, `NoOrganisation` and `BuyOrganisation`
       are, so a self-hoster cannot reach it by typing one. */
    expect(readFileSync(join(SRC, "Routes.tsx"), "utf8")).not.toContain("ui/onboarding");
  });

  it("mounts the preview behind a dev-only guard", () => {
    const app = readFileSync(join(SRC, "App.tsx"), "utf8");
    /* Not just *present somewhere in the file*: the lazy import and the
       path test both have to carry the guard, or a production build ships a
       route to a half-built flow. */
    expect(app).toMatch(/const OnboardingPreview = import\.meta\.env\.DEV \?/);
    expect(app).toMatch(/import\.meta\.env\.DEV && path\.startsWith\("\/onboarding-preview"\)/);
  });
});
