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
import { describe, expect, it } from "vitest";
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
   * The control, and the three facts the screen owes somebody before they
   * decide: what is destroyed, what happens to the money, and what survives.
   *
   * Asserted as the strings the copy module holds rather than as prose
   * written again here, so an edit to a sentence is one edit. What is
   * asserted *about* them is that all three reach the screen — the money one
   * is the one most likely to be cut for brevity, and it is the one somebody
   * would otherwise learn about from an invoice.
   */
  it("names the organisation, what goes, the money and what survives", () => {
    const html = draw(me(), { billingUrl: "https://cloud.usefiretower.com" });
    expect(html).toContain(copy.HEADING);
    expect(html).toContain("Delete Acme");
    expect(html).toContain(copy.WHAT_GOES);
    expect(html).toContain(copy.THE_MONEY);
    expect(html).toContain(copy.ACCOUNTS_STAY);
    expect(html).toContain('data-testid="delete-organisation-start"');
  });

  /**
   * **It asks for the word**, which is the product owner's requirement and
   * the thing a render cannot show.
   *
   * At the source, comments stripped first for `deployment-telemetry`'s
   * reason: this file argues about the word at length and a check that
   * counted the explanation would be measuring the prose. What is protected
   * is that the confirmation used is the one with a field in it — swapping
   * `useConfirmByName` for `useConfirm` is behaviourally a plain yes/no
   * dialog and renders identically here.
   */
  it("arms on the typed word rather than on a plain yes", () => {
    const pane = readFileSync(new URL("./DeleteOrganisation.tsx", import.meta.url), "utf8")
      .replace(/\/\*[\s\S]*?\*\//g, "")
      .replace(/^\s*\/\/.*$/gm, "");
    expect(pane).toContain("useConfirmByName");
    expect(pane).toContain("name: copy.WORD");
    expect(copy.WORD).toBe("DELETE");
    /* The swap that would pass every render assertion above. */
    expect(pane).not.toMatch(/\buseConfirm\b(?!ByName)/);
  });
});
