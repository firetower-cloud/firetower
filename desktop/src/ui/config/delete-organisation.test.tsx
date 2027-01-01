/**
 * Who is offered the delete, and what it says before it happens.
 *
 * **The rule is tested as a rule and the pane is tested as asking it**, which
 * is `deployment-telemetry.test.tsx`'s arrangement and for the defect it
 * records: a rule nothing is asserted to consult is a rule that governs
 * nothing.
 *
 * What cannot be tested here is the typing. There is no jsdom in this suite —
 * every UI test is `renderToStaticMarkup` — so there is no way to type a word
 * into a field and watch a button come alive. The gate itself belongs to
 * `Confirm`'s `useConfirmByName` and is shared with destroying a rented
 * machine; what is this component's to get right is that it *asks for* the
 * word, and that is asserted at the source. An end-to-end check of the typing
 * is QA's.
 */
import { readFileSync } from "node:fs";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import { getBootstrapQueryKey } from "~/api/generated/meta/meta";
import { DeleteOrganisation } from "./DeleteOrganisation";
import { copy, deletableOrganisation } from "./delete-organisation";

const ACME = { id: "o_01jf8s7k3n9q2wz4y6b0t5mxdc", name: "Acme" };
const HOME = { id: "o_01jf8s7k3n9q2wz4y6b0t5mxde", name: "Firetower" };

/** An administrator of Acme, on a deployment that sells organisations. */
const entitled = {
  sellsOrganisations: true,
  current: ACME,
  installation: HOME,
  memberships: [{ id: ACME.id, role: "admin" }],
};

describe("who may delete an organisation", () => {
  it("offers it to an administrator of the organisation being looked at", () => {
    expect(deletableOrganisation(entitled)).toEqual(ACME);
  });

  /**
   * **Each condition on its own, with the entitled case above as the
   * control.** A rule that answered `null` to everything would satisfy every
   * assertion in this block without the control, which is the shape of green
   * this file exists to not produce.
   */
  it("offers it to nobody on a deployment that does not sell organisations", () => {
    expect(deletableOrganisation({ ...entitled, sellsOrganisations: false })).toBeNull();
  });

  it("offers it to a member rather than an administrator of the same organisation", () => {
    expect(
      deletableOrganisation({ ...entitled, memberships: [{ id: ACME.id, role: "member" }] }),
    ).toBeNull();
  });

  /**
   * The one that would otherwise pass. Somebody who administers *another*
   * organisation holds the word `admin` in their membership list, so a rule
   * that asked "is this person an administrator anywhere" answers yes — and
   * draws a destroy button for an organisation they are an ordinary member
   * of, or not in at all.
   */
  it("offers it to an administrator of some other organisation", () => {
    expect(
      deletableOrganisation({ ...entitled, memberships: [{ id: HOME.id, role: "admin" }] }),
    ).toBeNull();
    expect(deletableOrganisation({ ...entitled, memberships: [] })).toBeNull();
  });

  /**
   * The installation's own organisation. `installation.org_id` references
   * `organizations(id)` with `on delete cascade`, so deleting it takes the
   * `installation` row and the deployment comes back up with nothing to be.
   * The server refuses it; drawing a control that exists only to be refused
   * teaches people not to trust the controls.
   */
  it("offers it to nobody for the installation's own organisation", () => {
    expect(
      deletableOrganisation({
        ...entitled,
        current: HOME,
        memberships: [{ id: HOME.id, role: "admin" }],
      }),
    ).toBeNull();
  });

  /** A session that is looking at no organisation has nothing to delete. */
  it("offers it to nobody with no organisation open", () => {
    expect(deletableOrganisation({ ...entitled, current: null })).toBeNull();
  });
});

function draw(me: unknown, boot: unknown): string {
  const cache = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  });
  if (me) cache.setQueryData(getMeQueryKey(), me);
  if (boot) cache.setQueryData(getBootstrapQueryKey(), boot);
  return renderToStaticMarkup(
    <QueryClientProvider client={cache}>
      <DeleteOrganisation />
    </QueryClientProvider>,
  );
}

const me = (over: Record<string, unknown> = {}) => ({
  user: { id: "u_1", role: "admin" },
  current: ACME,
  organization: HOME,
  organizations: [{ id: ACME.id, name: "Acme", role: "admin" }],
  ...over,
});

describe("the delete-organisation section", () => {
  /**
   * **A self-hoster sees no control at all**, which is the hardest standing
   * rule on this seam. Not disabled and not explained: the route is not
   * mounted on that deployment, so there is no feature here to be told you do
   * not have.
   */
  it("draws nothing where the deployment does not sell organisations", () => {
    expect(draw(me(), { billingUrl: null })).toBe("");
  });

  it("draws nothing for a member", () => {
    const asMember = me({ organizations: [{ id: ACME.id, name: "Acme", role: "member" }] });
    expect(draw(asMember, { billingUrl: "https://cloud.usefiretower.com" })).toBe("");
  });

  it("draws nothing for the installation's own organisation", () => {
    const here = me({
      current: HOME,
      organizations: [{ id: HOME.id, name: "Firetower", role: "admin" }],
    });
    expect(draw(here, { billingUrl: "https://cloud.usefiretower.com" })).toBe("");
  });

  /**
   * The control, and the four facts the screen owes somebody before they
   * decide: what is destroyed, what happens to the machines, what happens to
   * the money, and what survives.
   *
   * Asserted as the strings the copy module holds rather than as prose
   * written again here, so an edit to a sentence is one edit. What is
   * asserted *about* them is that all four reach the screen.
   *
   * **The machines line is the one this change added**, and it is the one
   * most likely to be dropped as a duplicate: `WHAT_GOES` used to list
   * machines among the nine things that go, when *go* meant *no longer this
   * organisation's*. They are now destroyed at the supplier, which is a
   * different and larger fact, and it came off that list precisely so that
   * it could be said once and plainly. A build that cut it is a build where
   * somebody destroys a server expecting to delete some records.
   *
   * The money line is the other one to watch: it is the shortest and the
   * one somebody would otherwise learn about from an invoice.
   */
  it("names the organisation, what goes, the machines, the money and what survives", () => {
    const html = draw(me(), { billingUrl: "https://cloud.usefiretower.com" });
    expect(html).toContain(copy.HEADING);
    expect(html).toContain("Delete Acme");
    expect(html).toContain(copy.WHAT_GOES);
    expect(html).toContain(copy.MACHINES_GO);
    expect(html).toContain(copy.THE_MONEY);
    expect(html).toContain(copy.ACCOUNTS_STAY);
    expect(html).toContain('data-testid="delete-organisation-start"');
  });

  /**
   * **The dialog carries every consequence on its own.**
   *
   * It is opened from two screens now and one of them is the paywall, where
   * there are no notes above it — so a dialog that relied on the pane for
   * the money or the machines would be a dialog that says *everything in it
   * goes* and nothing about a card to somebody who cannot see the pane.
   *
   * Asserted as facts rather than as the sentence, so a rewording that
   * keeps all four passes and one that drops a consequence does not.
   */
  it("says what it costs in the dialog, not only in the pane", () => {
    for (const fact of ["no undo", "subscription ends now", "machines are destroyed", "refunded"]) {
      expect(copy.CONFIRM_BODY.toLowerCase(), `the dialog does not mention: ${fact}`).toContain(
        fact,
      );
    }
  });

  /**
   * **It asks for the word**, which is the product owner's requirement and
   * the thing a render cannot show.
   *
   * **At the hook, which is where the confirmation now lives.** It was
   * asserted against `DeleteOrganisation.tsx` until the paywall needed the
   * same flow; reading the pane now would assert nothing, because the pane
   * no longer opens the dialog. This moved rather than being deleted
   * because what it protects did not move: swapping `useConfirmByName` for
   * `useConfirm` is behaviourally a plain yes/no dialog and renders
   * identically here, on **both** screens at once.
   *
   * Comments stripped first for `deployment-telemetry`'s reason: that file
   * argues about the word at length and a check that counted the
   * explanation would be measuring the prose.
   */
  it("arms on the typed word rather than on a plain yes", () => {
    const hook = readFileSync(new URL("./use-delete-organisation.ts", import.meta.url), "utf8")
      .replace(/\/\*[\s\S]*?\*\//g, "")
      .replace(/^\s*\/\/.*$/gm, "");
    expect(hook).toContain("useConfirmByName");
    expect(hook).toContain("name: copy.WORD");
    expect(copy.WORD).toBe("DELETE");
    /* The swap that would pass every render assertion above. */
    expect(hook).not.toMatch(/\buseConfirm\b(?!ByName)/);
  });

  /**
   * **And neither screen opens its own.**
   *
   * The assertion that makes the one above worth having now that there are
   * two call sites. A paywall that built its own confirmation — a plain
   * `window.confirm`, or `useConfirm` without the field — would pass every
   * check in this file, because every check in this file reads the hook.
   *
   * The dialog is the only thing standing between a pointer movement and an
   * unbounded, irreversible loss, and the one place it is configured is the
   * hook.
   */
  /**
   * **A refusal reaches the person in the server's words.**
   *
   * `why` reads the `message` off the `ApiError`, and these are written for
   * somebody to read: *We could not reach Firetower Cloud to end the
   * subscription. Nothing was deleted. Try again.* names the state the
   * organisation is in, which a client-side *something went wrong* does
   * not.
   *
   * This exists because that exact fault shipped in this chain — the client
   * drew `PROVIDER_SILENT` over a real refusal and discarded the server's
   * sentence. The delete path has a refusal worth reading for the same
   * reason: the one thing somebody needs after a failed deletion is whether
   * their organisation is still there.
   *
   * At the source, because there is no DOM to fail a request in.
   */
  it("shows the server's refusal rather than a sentence of its own", () => {
    const hook = readFileSync(new URL("./use-delete-organisation.ts", import.meta.url), "utf8")
      .replace(/\/\*[\s\S]*?\*\//g, "")
      .replace(/^\s*\/\/.*$/gm, "");
    expect(hook).toContain("setSaid(why(e))");
    /* The swap that would pass everything else: a literal in place of the
       server's sentence. `setSaid(null)` is the reset and is not one. */
    expect(hook).not.toMatch(/setSaid\(\s*["'`]/);
  });

  /**
   * **The confirmation provider is above everything, including the
   * paywall** — and a build where it is not fails silently rather than
   * loudly.
   *
   * `useConfirmByName` answers `if (!ctx) return false` for a tree with no
   * `ConfirmProvider` in it. That is the right behaviour for the hook and it
   * is a trap for everything above it: with the provider out of reach the
   * dialog never opens, `go()` returns without deleting, and **nothing is
   * drawn to say so**. A screen in that state draws a working-looking
   * button that does nothing, for ever.
   *
   * Every render test in this file and in `buy-organisation.test.tsx`
   * mounts its subject **without** a provider, because there is no DOM here
   * to press a button in — so all of them pass against exactly that build.
   * That is this programme's house defect, and this assertion is the only
   * thing standing between it and the paywall: `BuyOrganisation` is drawn by
   * `Gate`, which is several layers inside `App`, and the provider is in
   * `main.tsx` above all of it.
   *
   * Asserted structurally because the alternative is a DOM this suite does
   * not have. What it protects against is the plausible edit — moving the
   * provider down beside the screens that use it, which looks like tidying
   * and silently disables the one exit an unpaid administrator has.
   */
  it("mounts the confirmation provider above the whole application", () => {
    const main = readFileSync(new URL("../../main.tsx", import.meta.url), "utf8")
      .replace(/\/\*[\s\S]*?\*\//g, "")
      .replace(/^\s*\/\/.*$/gm, "");

    const opens = main.indexOf("<ConfirmProvider>");
    const app = main.indexOf("<App />");
    const closes = main.indexOf("</ConfirmProvider>");

    expect(opens, "main.tsx does not mount ConfirmProvider").toBeGreaterThan(-1);
    expect(app, "main.tsx does not render App").toBeGreaterThan(-1);
    expect(
      opens < app && app < closes,
      "ConfirmProvider does not wrap App. Every screen below it that asks " +
        "for a confirmation gets `false` without one — so the delete button " +
        "on the paywall draws, presses, and does nothing, with no error " +
        "anywhere. `useConfirmByName` returns false rather than throwing, " +
        "which is why no test fails on its own.",
    ).toBe(true);

    /* And the fallback this is protecting against is still a silent no
       rather than a throw — if it ever becomes a throw, this assertion is
       no longer the only thing holding the relationship and can be
       reconsidered. */
    const confirm = readFileSync(new URL("../Confirm.tsx", import.meta.url), "utf8");
    expect(confirm).toContain("if (!ctx) return false;");
  });

  it("is the only place a confirmation is opened", () => {
    for (const file of ["./DeleteOrganisation.tsx", "../BuyOrganisation.tsx"]) {
      const source = readFileSync(new URL(file, import.meta.url), "utf8")
        .replace(/\/\*[\s\S]*?\*\//g, "")
        .replace(/^\s*\/\/.*$/gm, "");
      expect(source, `${file} opens a confirmation of its own`).not.toMatch(
        /\buseConfirm(ByName)?\b/,
      );
      expect(source, `${file} uses the browser's confirm`).not.toContain("window.confirm");
    }
  });
});

/* ── Where the delete leaves you ──────────────────────────────────────────

   0.82.0 shipped this control and the owner deleted his own organisation
   with it. The mutation succeeded, the cache was invalidated, and nothing
   navigated — so the window stayed on `#/configuration/server`, a pane
   belonging to an organisation that no longer existed, and `Gate` drew
   *"This Firetower is set up"* over an **Open Firetower** button that went
   nowhere.

   `deleted` is the whole of what happens after the mutation, extracted for
   `arrived`'s reason in `orgs.tsx`: there is no DOM in this suite, so the
   button cannot be pressed, and what has to be true after an
   organisation-shaped transition is asserted against a real `QueryClient`
   instead. */

/**
 * A window to navigate in. The hash is the whole address — see the router
 * shim — so `navigate("/")` is observable as a plain property write.
 */
function stubWindow(hash: string) {
  vi.stubGlobal("window", {
    localStorage: { getItem: () => null, setItem: () => {}, removeItem: () => {} },
    location: { hash, search: "", origin: "https://cloud.usefiretower.com", protocol: "https:" },
    history: { pushState: () => {}, replaceState: () => {}, back: () => {}, forward: () => {} },
    addEventListener: () => {},
    removeEventListener: () => {},
  });
}

/** The real `deleted`, imported under a stubbed window so the shim binds to it. */
async function afterDelete(hash = "#/configuration/server") {
  vi.resetModules();
  stubWindow(hash);
  const { deleted } = await import("./delete-organisation");
  return deleted;
}

describe("what happens once the organisation is gone", () => {
  beforeEach(() => vi.unstubAllGlobals());
  afterEach(() => vi.unstubAllGlobals());

  /**
   * **The acceptance criterion.** The root is where `Gate` draws
   * `NoOrganisation` — the one screen that offers this person anything —
   * and the pane they pressed the button on is about to be about nothing.
   */
  it("lands on the root rather than the pane that has just ceased to exist", async () => {
    const deleted = await afterDelete("#/configuration/server");
    const cache = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    await deleted(cache);
    expect(window.location.hash).toBe("#/");
  });

  /**
   * **And the cache goes.** Every cached answer in the window is about an
   * organisation that no longer exists, so this is the one place a blanket
   * invalidation is right.
   */
  it("re-asks everything, because everything held was about that organisation", async () => {
    const deleted = await afterDelete();
    const cache = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const all = vi.spyOn(cache, "invalidateQueries");
    await deleted(cache);
    expect(all).toHaveBeenCalled();
    /* Everything: a filter here would be a list that goes stale. */
    expect(all.mock.calls[0]?.[0]).toBeUndefined();
  });

  /**
   * **`/auth/me` settles first, and on its own.**
   *
   * `Gate` decides between the door and the wizard from two reads. `/auth/me`
   * is what makes this account memberless; `/setup` answers `completed:
   * false` to a memberless request, which is the wizard. Invalidated
   * together there is no order between them, so a `/setup` that answered
   * while this client still believed in the membership flashes the exact
   * screen this ticket is about on the way to the door.
   *
   * Asserted as a sequence rather than as two facts: what is wrong with the
   * blanket invalidation is only ever its *position*.
   */
  it("settles the membership read before re-asking anything else", async () => {
    const deleted = await afterDelete();
    const seen: string[] = [];
    const cache = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    await cache.fetchQuery({
      queryKey: getMeQueryKey(),
      queryFn: async () => {
        seen.push("/auth/me");
        return me();
      },
    });
    vi.spyOn(cache, "invalidateQueries").mockImplementation(async () => {
      seen.push("everything else");
    });
    await deleted(cache);
    expect(seen).toEqual(["/auth/me", "/auth/me", "everything else"]);
  });

  /**
   * **The hook hands the whole transition over** rather than keeping half of
   * it, and **no screen keeps any of it.**
   *
   * A caller that invalidated and navigated somewhere else, or navigated
   * and forgot to invalidate, would pass every case above — those test
   * `deleted`, and this is what makes them test the button.
   *
   * There are three screens now and the third changed the shape of this.
   * The hook calls whatever destination it was handed, and `deleted` is the
   * **default** — so the two screens that pass nothing get exactly what they
   * always got, which is what the second half below pins. The onboarding's
   * `pay` step passes one, because it is the one screen the transition
   * cannot repair: `Gate` draws the same `Flow` either side of the delete,
   * so it survives a `navigate` and an invalidation still holding the step
   * and the `orgId` of an organisation that has gone.
   *
   * What must not happen is a screen doing the transition **itself**. That
   * is the 0.82.0 dead end's shape: two copies of what has to happen after a
   * delete, one of which forgets the half that matters. Handing a
   * destination in is not a copy of it.
   *
   * At the source, comments stripped, for the reason the typed-word case
   * above gives.
   */
  it("is what the hook does on a success, and all of it", () => {
    const strip = (file: string) =>
      readFileSync(new URL(file, import.meta.url), "utf8")
        .replace(/\/\*[\s\S]*?\*\//g, "")
        .replace(/^\s*\/\/.*$/gm, "");

    const hook = strip("./use-delete-organisation.ts");
    /* Whatever it was handed, on a success and nowhere else. */
    expect(hook).toContain("await after(cache)");
    /* And `deleted` where it was handed nothing, so a caller that passes no
       destination is a caller nothing changed for. */
    expect(hook).toMatch(/after:\s*\(cache: QueryClient\) => Promise<void> \| void = deleted/);
    /* The two halves it must not do inline, neither of which may be left
       behind doing half the job. */
    expect(hook).not.toContain("invalidateQueries");
    expect(hook).not.toContain("navigate(");

    /* And no screen may do the transition itself. `deleted` is imported by
       the hook and by nothing that draws. */
    for (const file of [
      "./DeleteOrganisation.tsx",
      "../BuyOrganisation.tsx",
      "../onboarding/Flow.tsx",
    ]) {
      const source = strip(file);
      expect(source, `${file} runs the post-delete transition itself`).not.toContain(
        "deleted(cache)",
      );
    }
    /* The two that predate the destination take none, so they are on
       `deleted` by the default above rather than by having asked. */
    expect(strip("./DeleteOrganisation.tsx")).toContain("useDeleteOrganisation(deletable)");
    for (const file of ["./DeleteOrganisation.tsx", "../BuyOrganisation.tsx"]) {
      expect(strip(file), `${file} invalidates the cache itself`).not.toContain(
        "invalidateQueries",
      );
    }
  });
});
