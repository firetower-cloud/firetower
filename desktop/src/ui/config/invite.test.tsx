/**
 * Inviting somebody: which door the pane draws, who is waiting, and the sheet.
 *
 * ## The two things that would ship broken
 *
 * **The gate is two questions, not one.** `can_prove_an_address` is about an
 * address that already has an account; `can_prove_an_address_with_no_password`
 * is about one that has none, because the account an invitation makes has no
 * password. A deployment can answer yes to one and no to the other, and a pane
 * that conflates them either draws an invite door that refuses half the
 * addresses typed into it or withholds one that would have worked. So the
 * control is drawn when **either** is true, and both single-way deployments
 * are asserted here rather than only the one that is easy to imagine.
 *
 * **And the questions have to be the ones they are named for.** Both were
 * written as *is this specific password-era way standing* — `password+code`
 * and `code+password` — which was the same answer until 0.92.0 wired `code`
 * and `google`. On the hosted product, which stands neither of the first
 * two, the client answered no to both and drew the self-hoster's *Add a
 * person*: a username for the inviter to choose and a password this
 * deployment never issues. `invite-door-port.test.ts` is what holds the
 * client half to `policy.rs` from here on.
 *
 * **A deployment that cannot invite must say nothing about it.** No banner,
 * no greyed control, no sentence explaining what this installation lacks. A
 * self-hoster on day one is in a *state*, not a failure, and the assertion
 * for that is negative and specific: not merely "no banner" but none of the
 * words that would make one.
 *
 * ## What is asserted, and against what
 *
 * `renderToStaticMarkup` with a seeded cache, as the rest of `ui/config` does.
 * Both administrator reads are seeded in every render — users, invitations,
 * mail — so a pane that read the wrong one for a member shows up here rather
 * than being hidden by the absence of the data. `people.test.tsx` makes the
 * same argument about the two people-lists.
 *
 * The strings are the approved prototype's and are compared whole. The
 * sentences quoted from the server have their own file next door:
 * `invite-copy-port.test.ts` holds them to the Rust.
 */
import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { readFileSync } from "node:fs";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import { getBootstrapQueryKey } from "~/api/generated/meta/meta";
import { getMailSettingsQueryKey } from "~/api/generated/mail/mail";
import {
  getListInvitationsQueryKey,
  getListUsersQueryKey,
} from "~/api/generated/organization/organization";
import { getListColleaguesQueryKey } from "~/api/generated/access/access";
import type { Bootstrap, Invitation, MailSettings, Me, User } from "~/api/generated/model";
import * as copy from "./invite-copy";

const KEVIN: User = {
  id: "u_kevin",
  username: "kevin",
  slug: "kevin",
  email: "kevin@acme.com",
  role: "admin",
  orgId: "org_1",
  mustChangePassword: false,
  disabled: false,
};
const ANA: User = { ...KEVIN, id: "u_ana", username: "ana", email: "ana@acme.com", role: "member" };

const me = (user: User): Me => ({
  user,
  organization: { id: "org_1", name: "Acme" },
  organizations: [],
});

/** `/bootstrap`, with only the field any of this reads. */
const boot = (authModes: string[]): Bootstrap =>
  ({ authModes, eventsPath: "/events", version: "0.58.0" }) as Bootstrap;

/** The ways a deployment can stand, named as the prototype names them. */
const PROVES = ["password+code"];
const FIRST_SIGNIN = ["code+password"];
const BOTH = ["password+code", "code+password"];
const PASSWORD_ONLY = ["password"];
/** What `cloud.usefiretower.com` stands today: no password door at all. */
const CLOUD = ["code", "google"];
/** The two shapes a self-hosted door actually takes. */
const SELF_HOSTED = ["password", "password+code"];
const SELF_HOSTED_DEFAULT = ["password", "code+password"];
/** Each half of it alone, because neither is the other's reason. */
const CODE_ONLY = ["code"];
const GOOGLE_ONLY = ["google"];

const mail = (of: Partial<MailSettings>): MailSettings => ({
  available: false,
  hasSecret: false,
  locked: [],
  security: "starttls",
  ...of,
});

/** Day one, self-hosted: nothing configured, and nothing wrong. */
const NO_MAIL = mail({});
/** A relay typed in from the API, and no message has ever got through it. */
const UNPROVEN = mail({ host: "smtp.acme.com", port: 587 });
/** The same relay, with a test send delivered. */
const PROVEN = mail({ host: "smtp.acme.com", port: 587, provenBy: "test", available: true });

/**
 * Midday UTC, deliberately.
 *
 * The day drawn is the reader's local one, which is right — an expiry is an
 * instant and a person reads it where they are. Noon keeps every runner from
 * UTC-12 to UTC+11 on the same date, so what these assert is the **format**:
 * *20 December* rather than *December 20*, *20/12/2026* or a year nobody
 * needed. See `onDay`, which pins `en-GB` for that reason.
 */
const ROSA: Invitation = {
  id: "i_rosa",
  email: "rosa@acme.com",
  role: "member",
  orgId: "org_1",
  invitedBy: "kevin",
  createdAt: "2026-12-06T12:00:00Z",
  expiresAt: "2026-12-20T12:00:00Z",
};
/** The inviter's account has since been removed, so there is no name to use. */
const TOMAS: Invitation = {
  ...ROSA,
  id: "i_tomas",
  email: "tomas@northwind.example",
  role: "admin",
  invitedBy: null,
  expiresAt: "2026-12-17T12:00:00Z",
};

function draw({
  signedIn = KEVIN,
  ways = BOTH,
  relay = PROVEN,
  outstanding = [ROSA, TOMAS],
}: {
  signedIn?: User;
  ways?: string[];
  relay?: MailSettings;
  outstanding?: Invitation[];
} = {}) {
  const cache = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  });
  cache.setQueryData(getMeQueryKey(), me(signedIn));
  cache.setQueryData(getBootstrapQueryKey(), boot(ways));
  cache.setQueryData(getListUsersQueryKey(), [KEVIN, ANA]);
  cache.setQueryData(
    getListColleaguesQueryKey(),
    [KEVIN, ANA].map((u) => ({ id: u.id, username: u.username })),
  );
  /* **Seeded for every render, including a member's.** A member may not read
     either of these, so a pane that drew them anyway is only visible if the
     answers are sitting in the cache waiting to be drawn. */
  cache.setQueryData(getListInvitationsQueryKey(), outstanding);
  cache.setQueryData(getMailSettingsQueryKey(), relay);
  return cache;
}

async function people(opts: Parameters<typeof draw>[0] = {}) {
  const { People } = await import("./People");
  return renderToStaticMarkup(
    <QueryClientProvider client={draw(opts)}>
      <People />
    </QueryClientProvider>,
  );
}

/* ── 1 · Which door this deployment has ──────────────────────────────── */

describe("the pane's one primary action", () => {
  /**
   * **Either question, because the pane cannot know which one applies.**
   * Which of the two the server will ask depends on whether the address has
   * an account, and the address has not been typed yet. Withholding a control
   * that works for most addresses because it fails for some is the
   * greyed-button mistake; the refusal arrives at submit instead.
   */
  it("offers inviting when a way proves an address", async () => {
    const html = await people({ ways: PROVES });
    expect(html).toContain('data-testid="people-invite"');
    expect(html).toContain("Invite somebody");
    expect(html).not.toContain('data-testid="people-add"');
    expect(html).not.toContain("Add a person");
  });

  it("offers it when a first sign-in can be walked instead", async () => {
    const html = await people({ ways: FIRST_SIGNIN });
    expect(html).toContain('data-testid="people-invite"');
    expect(html).not.toContain('data-testid="people-add"');
  });

  it("offers it once when both are standing, not twice", async () => {
    const html = await people({ ways: BOTH });
    expect(html.match(/data-testid="people-invite"/g)).toHaveLength(1);
    expect(html).not.toContain('data-testid="people-add"');
  });

  /**
   * **The passwordless door, which is what this cloud stands and what the
   * pane got wrong.** `FIRETOWER_AUTH_METHODS=code,google` has no
   * `password+code` and no `code+password` in it, and the gate read the first
   * of those tokens by name — so the one deployment with no password door at
   * all drew the door whose whole content is a password: *Add a person*, a
   * username for the inviter to choose, and *the server makes them a password
   * and shows it to you once*.
   *
   * It is asserted by the words as well as by the id, for the reason the
   * self-hoster case below is: an owner reads the sentence, not the testid,
   * and the sentence is the half that was false.
   */
  it("offers inviting on a deployment whose door is a code and Google", async () => {
    const html = await people({ ways: CLOUD });
    expect(html).toContain('data-testid="people-invite"');
    expect(html).toContain("Invite somebody");
    expect(html).not.toContain('data-testid="people-add"');
    expect(html).not.toContain("Add a person");
    /* The two things the owner was shown on a deployment that has neither. */
    expect(html).not.toContain("The server makes them a password and shows it to you once.");
    expect(html).not.toContain("What they sign in with. It cannot be changed later.");
  });

  /**
   * **Each half alone, because `||` is not a thing one fixture can check.**
   * A gate repaired to read `code` would pass the test above on a `google`
   * deployment's behalf and vice versa — the two tokens arrive together on
   * this cloud and separately on somebody else's.
   */
  it("offers it where an emailed code is the only way in", async () => {
    const html = await people({ ways: CODE_ONLY });
    expect(html).toContain('data-testid="people-invite"');
    expect(html).not.toContain('data-testid="people-add"');
  });

  it("offers it where Google is the only way in", async () => {
    const html = await people({ ways: GOOGLE_ONLY });
    expect(html).toContain('data-testid="people-invite"');
    expect(html).not.toContain('data-testid="people-add"');
  });

  /**
   * **And the fallback is not drawn as a fallback.** This is the whole of the
   * self-hoster decision: *Add a person*, and not one word about what this
   * installation cannot do. The assertion is the words rather than the
   * element, because a banner is only one of the ways a screen can apologise.
   */
  it("falls back to adding, and says nothing about what it cannot do", async () => {
    const html = await people({ ways: PASSWORD_ONLY, relay: NO_MAIL, outstanding: [] });
    expect(html).toContain('data-testid="people-add"');
    expect(html).toContain("Add a person");
    expect(html).not.toContain('data-testid="people-invite"');
    expect(html).not.toContain("Invite");
    expect(html).not.toContain("invitation");
    expect(html).not.toContain("relay");
    expect(html).not.toContain("email code");
    expect(html).not.toContain('data-testid="people-mail-unproven"');
    /* Nothing is greyed, because nothing that cannot work is drawn. */
    expect(html).not.toContain("disabled=");
  });

  /** A mail relay is not a way of signing in. The remedy for this deployment
   *  is the sign-in policy, and this pane is not where that is read. */
  it("does not offer inviting on a password-only deployment that can send mail", async () => {
    const html = await people({ ways: PASSWORD_ONLY, relay: PROVEN, outstanding: [] });
    expect(html).toContain('data-testid="people-add"');
    expect(html).not.toContain('data-testid="people-invite"');
    expect(html).not.toContain('data-testid="people-mail-unproven"');
  });

  /**
   * **The self-hosted door, which must answer exactly as it did.**
   *
   * The constraint this whole change is held to, asserted rather than
   * argued. Both shapes a self-hoster actually stands are here, and neither
   * goes through the token this release moved: `password+code` answered
   * `canProveAnAddress` before and answers it now, and `code+password`
   * answers `canSetUpAnAccount`, which is untouched.
   *
   * The password-only deployment below is the third shape and keeps its own
   * test, because what it must show is a different thing — *Add a person*,
   * and not one word about what this installation cannot do.
   */
  it("answers exactly as it did on a self-hosted door", async () => {
    for (const ways of [SELF_HOSTED, SELF_HOSTED_DEFAULT]) {
      const html = await people({ ways });
      expect(html, ways.join(",")).toContain('data-testid="people-invite"');
      expect(html, ways.join(",")).toContain("Invite somebody");
      expect(html, ways.join(",")).not.toContain('data-testid="people-add"');
      expect(html, ways.join(",")).not.toContain("Add a person");
    }
  });

  /** Neither door for somebody the server will not take an account from. */
  it("draws neither for a member", async () => {
    const html = await people({ signedIn: ANA });
    expect(html).not.toContain('data-testid="people-invite"');
    expect(html).not.toContain('data-testid="people-add"');
    expect(html).not.toContain("Invite somebody");
    expect(html).not.toContain("Add a person");
  });
});

/* ── 2 · The one line this pane says about mail ──────────────────────── */

describe("a relay that has never delivered", () => {
  /**
   * The remedy has to be in the words: there is no mail pane in this client
   * to send anybody to. So all three sentences are asserted, and the variable
   * name with them — it is the thing somebody types.
   */
  it("says what is wrong and names the remedy that works without a screen", async () => {
    const html = await people({ relay: UNPROVEN });
    expect(html).toContain('data-testid="people-mail-unproven"');
    expect(html).toContain(
      "A relay is set up here and no message has got through it, so this Firetower will not send.",
    );
    expect(html).toContain("and restart. A relay named there is used without a test.");
    expect(html).toContain("FIRETOWER_SMTP_URL");
  });

  /**
   * **Day one is a state, not a failure.** This is the assertion the whole
   * fallback decision rests on, and it is negative: a self-hoster who has
   * configured nothing must see no evidence that anything is missing.
   */
  it("says nothing at all when no relay is configured", async () => {
    const html = await people({ relay: NO_MAIL });
    expect(html).not.toContain('data-testid="people-mail-unproven"');
    expect(html).not.toContain("A relay is set up here");
    expect(html).not.toContain("FIRETOWER_SMTP_URL");
  });

  it("says nothing once a message has got through", async () => {
    expect(await people({ relay: PROVEN })).not.toContain('data-testid="people-mail-unproven"');
    /* And a relay named in the environment is trusted without a test, which
       is the other way `provenBy` can be answered. */
    const fromEnv = mail({ host: "smtp.acme.com", provenBy: "environment", available: true });
    expect(await people({ relay: fromEnv })).not.toContain('data-testid="people-mail-unproven"');
  });

  /**
   * **`MailSettings.trouble` is the server's sentence and the pane must not
   * write a second one.** The server wrote it for exactly this: the
   * environment names a relay that cannot be read.
   */
  it("gives way to the server's own sentence, and does not add to it", async () => {
    const said = "FIRETOWER_SMTP_URL is set and is not an SMTP address, so nothing is sent.";
    const html = await people({ relay: mail({ host: null, trouble: said }) });
    expect(html).toContain('data-testid="people-mail-unproven"');
    expect(html).toContain(said);
    expect(html).not.toContain("A relay is set up here");
  });

  /** A member may not read mail settings and is not shown what they say. */
  it("is not drawn for a member, whose cache has the answer anyway", async () => {
    expect(await people({ signedIn: ANA, relay: UNPROVEN })).not.toContain(
      'data-testid="people-mail-unproven"',
    );
  });
});

/* ── 3 · Who this organisation is waiting for ────────────────────────── */

describe("the invited group", () => {
  it("names the group, counts it, and names every row", async () => {
    const html = await people();
    expect(html).toContain('data-testid="invitations"');
    expect(html).toContain("Invited");
    expect(html).toContain('data-testid="invitation-row-i_rosa"');
    expect(html).toContain('data-testid="invitation-row-i_tomas"');
    expect(html).toContain("rosa@acme.com");
    expect(html).toContain("tomas@northwind.example");
  });

  /**
   * **The deadline is a date, and it is the date the invitee was given.** The
   * invitation email says *20 December 2026*; the row says the same day. A
   * countdown would say something the email does not.
   */
  it("says who invited them and when it runs out", async () => {
    const html = await people();
    expect(html).toContain("Invited by kevin. Expires 20 December.");
  });

  /** The inviter's account has gone. The clause is dropped rather than
   *  invented, and the deadline survives on its own. */
  it("drops the inviter when there is none left, and keeps the deadline", async () => {
    const html = await people();
    const row = html.slice(html.indexOf("invitation-row-i_tomas"));
    expect(row).toContain("Expires 17 December.");
    expect(row).not.toContain("Invited by");
  });

  /** The role is the one the membership will land with. */
  it("says what each of them will arrive as", async () => {
    const html = await people();
    const rosa = html.slice(html.indexOf("invitation-row-i_rosa"), html.indexOf("invitation-row-i_tomas"));
    const tomas = html.slice(html.indexOf("invitation-row-i_tomas"));
    expect(rosa).toContain("Member");
    expect(tomas).toContain("Administrator");
  });

  /**
   * **Sending it again takes the sub-line**, which is where this pane already
   * puts what a row is doing. The menu entry says what it costs rather than
   * what it calls: the server upserts on the address and sets a new
   * `expires_at`, so pressing it starts the fourteen days over.
   */
  it("says when one is being sent again", async () => {
    vi.resetModules();
    vi.doMock("~/api/generated/organization/organization", async (orig) => ({
      ...(await orig<typeof import("~/api/generated/organization/organization")>()),
      useInvite: () => ({ mutateAsync: async () => {}, isPending: true, error: null }),
    }));
    const { People } = await import("./People");
    const html = renderToStaticMarkup(
      <QueryClientProvider client={draw()}>
        <People />
      </QueryClientProvider>,
    );
    const row = html.slice(html.indexOf("invitation-row-i_rosa"), html.indexOf("invitation-row-i_tomas"));
    expect(row).toContain("Sending…");
    expect(row).not.toContain("Invited by kevin");
    vi.doUnmock("~/api/generated/organization/organization");
    vi.resetModules();
  });

  /** A static render cannot open a menu, so what is asserted is that the row
   *  has one, named for the address it is about. */
  it("gives each row a menu of its own", async () => {
    const html = await people();
    expect(html).toContain('data-testid="invitation-menu-i_rosa"');
    expect(html).toContain("What to do with rosa@acme.com");
  });

  /**
   * **An empty list is the finding, so nothing is drawn to announce it.** The
   * heading and a zero beside it would be a section about nothing.
   */
  it("is not drawn at all when nobody has been invited", async () => {
    const html = await people({ outstanding: [] });
    expect(html).not.toContain('data-testid="invitations"');
    expect(html).not.toContain("Invited");
  });

  /** The administrators-only read, under the administrators-only gate. */
  it("is not drawn for a member, whose cache has the rows anyway", async () => {
    const html = await people({ signedIn: ANA });
    expect(html).not.toContain('data-testid="invitations"');
    expect(html).not.toContain("rosa@acme.com");
  });
});

/* ── 4 · The sheet ───────────────────────────────────────────────────── */

/**
 * The sheet, with the mutation handed a state outright.
 *
 * A refusal is a value rather than a sequence of events, and there is no DOM
 * in this suite to drive one through. Mocking the generated hook is what lets
 * the three refusal placements be asserted on the markup.
 */
async function sheet(state: { error?: unknown; isPending?: boolean } = {}) {
  vi.resetModules();
  vi.doMock("~/api/generated/organization/organization", async (orig) => ({
    ...(await orig<typeof import("~/api/generated/organization/organization")>()),
    useInvite: () => ({ mutate: () => {}, isPending: !!state.isPending, error: state.error ?? null }),
  }));
  const { Invite } = await import("./Invite");
  const cache = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return renderToStaticMarkup(
    <QueryClientProvider client={cache}>
      <Invite onClose={() => {}} onInvited={() => {}} />
    </QueryClientProvider>,
  );
}

const refusal = (message: string, status = 400) => Object.assign(new Error(message), { status });

describe("the sheet, at rest", () => {
  it("carries the names the prototype declared", async () => {
    const html = await sheet();
    for (const id of ["invite-sheet", "invite-email", "invite-role", "invite-submit", "invite-cancel"]) {
      expect(html, id).toContain(`data-testid="${id}"`);
    }
  });

  it("says what it is and what writing it does", async () => {
    const html = await sheet();
    expect(html).toContain("Invite somebody");
    expect(html).toContain("They join once they confirm this address.");
    expect(html).toContain('placeholder="ana@acme.com"');
    expect(html).toContain(">Invite<");
    expect(html).toContain(">Cancel<");
  });

  /**
   * **No hint under the address.** The draft said *The address they will
   * confirm. One address, one account.* — the first sentence repeats the
   * sub-head one line above it and the second pre-empts a refusal that says
   * it better when it happens.
   */
  it("explains the address no further than the sub-head already does", async () => {
    const html = await sheet();
    expect(html).not.toContain("One address, one account");
    expect(html).not.toContain("The address they will confirm");
    /* And it promises no link, because there is no link. */
    expect(html).not.toContain("link");
  });

  /** The form's own submit with nothing in the field. The one greyed control
   *  on this sheet, and it matches `AddPerson`. */
  it("cannot be submitted with no address", async () => {
    expect(await sheet()).toMatch(/data-testid="invite-submit"[^>]*disabled/);
  });

  it("says it is working while it is", async () => {
    const html = await sheet({ isPending: true });
    expect(html).toContain("Inviting…");
    expect(html).not.toContain(">Invite<");
  });
});

/**
 * Where a refusal lands.
 *
 * Both halves are asserted on the markup rather than only on
 * `aboutTheDeployment`, because the bug this prevents is a wiring one: a
 * sheet that computes the right answer and draws both slots from it, or
 * neither.
 */
describe("the sheet, refused", () => {
  /** Inside the `<label>`, which is the address field. */
  const underTheField = (html: string) =>
    html.slice(0, html.indexOf("</label>")).includes('data-testid="invite-error"');

  it("puts a refusal about the address under the address", async () => {
    const html = await sheet({ error: refusal("That address is already in this organisation.") });
    expect(html).toContain('data-testid="invite-error"');
    expect(html).toContain("That address is already in this organisation.");
    expect(underTheField(html)).toBe(true);
  });

  it("puts a refusal about the deployment at sheet level", async () => {
    for (const said of [copy.NO_WAY_TO_PROVE_AN_ADDRESS, copy.NO_WAY_IN_FOR_A_NEW_ACCOUNT]) {
      const html = await sheet({ error: refusal(said) });
      expect(html).toContain(said);
      expect(underTheField(html), said.slice(0, 30)).toBe(false);
    }
  });

  it("puts a refusal about the asker at sheet level", async () => {
    const html = await sheet({
      error: refusal(copy.ONLY_AN_ADMINISTRATOR_MAY_INVITE, 403),
    });
    expect(html).toContain("only an administrator can invite somebody");
    expect(underTheField(html)).toBe(false);
  });

  /** One slot, never two. A refusal drawn in both places is one refusal
   *  reading as two things having gone wrong. */
  it("draws it once, wherever it goes", async () => {
    for (const e of [
      refusal("that does not look like an email address"),
      refusal(copy.NO_WAY_TO_PROVE_AN_ADDRESS),
      refusal(copy.ONLY_AN_ADMINISTRATOR_MAY_INVITE, 403),
    ]) {
      const html = await sheet({ error: e });
      expect(html.match(/data-testid="invite-error"/g)).toHaveLength(1);
    }
  });

  /** The sentence is the server's, whole. The value of a refusal is which
   *  refusal it is, so nothing is reduced to "that did not work". */
  it("says the server's sentence rather than a summary of it", async () => {
    const html = await sheet({ error: refusal(copy.NO_WAY_IN_FOR_A_NEW_ACCOUNT) });
    expect(html).not.toContain("That didn&#x27;t work.");
    expect(html).toContain("Add the account in People instead.");
  });
});

/* ── 5 · The panel that stopped opening ──────────────────────────────── */

/**
 * **The hand-over opens on a password being present, never on the outcome's
 * name.**
 *
 * `Invited.password` is always absent now, so an invitation reaches no panel
 * at all — and the field's own documentation says why this matters: *"a
 * client that switched on the outcome instead would now show an empty
 * panel"*. The rule is therefore about what these two files do **not** do,
 * and the honest way to assert that is to read them.
 *
 * It fails the moment somebody writes `made.outcome === "accountCreated"`,
 * which is exactly the change it exists to stop.
 */
describe("what an invitation never opens", () => {
  it("branches on no outcome name anywhere on this path", () => {
    for (const at of ["./Invite.tsx", "./People.tsx"]) {
      const source = readFileSync(new URL(at, import.meta.url), "utf8");
      /* The words appear in the prose that explains why they are not read,
         so what is asserted is that neither is in a comparison. */
      expect(source, at).not.toMatch(/===\s*["']accountCreated["']/);
      expect(source, at).not.toMatch(/===\s*["']waiting["']/);
      expect(source, at).not.toMatch(/===\s*["']joined["']/);
      expect(source, at).not.toMatch(/\.outcome\b/);
    }
  });

  /** And the panel is still reached from the two places that are answered a
   *  password. Dropping either would be the other half of this going wrong. */
  it("leaves the two callers that are handed one", () => {
    const source = readFileSync(new URL("./People.tsx", import.meta.url), "utf8");
    expect(source).toContain("setHanded(made)");
    expect(source).toContain("password: r.password");
  });
});
