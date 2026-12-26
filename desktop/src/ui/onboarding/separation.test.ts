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
import { join } from "node:path";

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
 */
const ours = readdirSync(HERE)
  .filter((f) => /\.tsx?$/.test(f) && !/\.test\.tsx?$/.test(f))
  .map((f) => ({ name: f, text: readFileSync(join(HERE, f), "utf8") }));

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
    expect(ours.map((f) => f.name).sort()).toContain("Onboarding.tsx");
    expect(ours.map((f) => f.name).sort()).toContain("TowerScene.tsx");
    expect(ours.length).toBeGreaterThan(4);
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
   * The expected import sites, named with their reason.
   *
   * `App.tsx` is the dev-only preview — `import.meta.env.DEV`, lazy, not in a
   * production bundle. `Gate.tsx` is the real one and arrives with T10: one
   * branch, behind `boot.data?.billingUrl`, with `boot.isPending ||
   * boot.isError` holding in front of it.
   *
   * **A new name appearing in this list is the review.** Adding one is
   * cheap; it just has to be deliberate, with a sentence saying why a second
   * surface may mount a flow whose whole safety property is that it is
   * mounted from one condition.
   */
  const EXPECTED = ["App.tsx"];

  it("is imported only from the sites named here", () => {
    const sites = everythingElse(SRC)
      /* Both spellings: a static `from "~/ui/onboarding/…"` and the lazy
         `import("~/ui/onboarding/…")` the dev preview uses. Matching only
         the first is how this check passed over the one import that
         existed. */
      .filter(({ text }) => /(?:from|import\()\s*["'][^"']*ui\/onboarding\//.test(text))
      .map((f) => f.path)
      .sort();
    expect(sites).toEqual(EXPECTED);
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
