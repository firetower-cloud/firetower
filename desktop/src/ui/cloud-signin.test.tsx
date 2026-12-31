/**
 * The one page, asserted on what the screen draws.
 *
 * `sign-in-code.test.tsx`'s arrangement and its reasoning, which is worth
 * repeating because it is what makes these cases worth anything: **every
 * case drives the real sequencer against a scripted control plane, takes
 * the `Door` it returns, and mounts the real card at it.** Nothing here
 * writes a door by hand — a door the test invented would let a sequencer
 * that answers the wrong state stay green — and every case names the other
 * thing the card could plausibly have drawn and requires it to be absent.
 *
 * ## What this is guarding, specifically
 *
 * Three failures, and all three have shipped in this repository before:
 *
 * 1. **A password form on a Firetower that holds no passwords.** The owner's
 *    `password+code` release did exactly this in the other direction — a way
 *    the server insisted on and no client could walk — and locked him out of
 *    his own Firetower.
 * 2. **A page that drifts from the approved design.** Every string here is
 *    compared against the constant the prototype settled, so a reword is a
 *    red suite rather than a thing somebody notices in review.
 * 3. **A self-hoster who sees any of it.** The last `describe` is the whole
 *    of that, and it is the hardest standing constraint on this work.
 */
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { Who, onTheTower } from "./Connect";
import { askForACode, anotherCode, answerACode, landedFromGoogle, startGoogle, type Door, type SentDoor } from "~/signin";
import {
  ANOTHER_CODE,
  ANOTHER_CODE_SENT,
  BY_CONTINUING,
  CODE_SENT,
  CONTINUE_WITH_GOOGLE,
  EMAIL_PLACEHOLDER,
  GOOGLE_DID_NOT_SIGN_YOU_IN,
  GOOGLE_DOMAIN_NOT_ACCEPTED,
  GOOGLE_SIGNIN_OVER,
  NOT_THE_CODE,
  NO_CODE_SIGNIN_HERE,
  SIGN_IN,
  USE_A_DIFFERENT_ADDRESS,
  weSentACodeTo,
} from "./signin-copy";
/* **The seven the onboarding took.** They are the flow's first step now, so
   they live in its copy module; the originals stay in `signin-copy.ts`
   because `FirstSignIn.tsx`, `SignInCode.tsx` and the phone still draw them.
   `CloudSignIn.tsx`'s import has the full argument. */
import {
  ENTER_THE_CODE,
  EMAIL_ME_A_CODE,
  OR,
  PRIVACY_POLICY,
  SIGN_HEADING,
  SIGN_SUB,
  TERMS,
} from "~/ui/onboarding/onboarding-copy";
import { CHECK_YOUR_EMAIL, RUN_ANY_CODING_AGENT, SIGN_IN_TO_FIRETOWER } from "~/ui/signin-copy";
import type { Bootstrap } from "~/probe";

const URL_ = "https://cloud.usefiretower.test";
const ANA = "ana@acme.test";

/** What `/bootstrap` answers on the deployments that matter here. */
const CLOUD: Bootstrap = {
  version: "0.91.1",
  eventsPath: "/events",
  organization: "Firetower",
  authModes: ["code", "google"],
  billingUrl: "https://cloud.usefiretower.test/buy",
};
const CODE_ONLY: Bootstrap = { ...CLOUD, authModes: ["code"] };
const SELF_HOSTED: Bootstrap = {
  version: "0.91.1",
  eventsPath: "/events",
  organization: "West Labs",
  authModes: ["password", "code+password"],
};
/**
 * **A self-hosted installation that signs people in with emailed codes.**
 *
 * The deployment this file did not have, and the one that broke. Every
 * self-hosted fixture here answered `password` or `code+password`, so
 * `atTheDoor` was false for all of them and standing in for *is this the
 * cloud* looked sound. An installation can be configured for `code` alone;
 * then it is passwordless **and** sells nothing, and the two questions come
 * apart.
 */
const SELF_HOSTED_CODE: Bootstrap = { ...SELF_HOSTED, authModes: ["code"] };

/* ── The control plane, scripted ──────────────────────────────────────── */

type Answer = { status: number; body: unknown };
let script: Answer[] = [];
let asked: { path: string; body: Record<string, unknown> }[] = [];

/** The bodies the real server sends, so the sequencer reads real shapes. */
const onItsWay: Answer = { status: 200, body: { expiresInSeconds: 600 } };
const signedIn: Answer = {
  status: 200,
  body: { token: "tok_live", user: { username: "ana", mustChangePassword: false } },
};
const refused = (status: number, message: string): Answer => ({
  status,
  body: { code: status === 400 ? "InvalidRequest" : "Unauthorized", message },
});

beforeEach(() => {
  script = [];
  asked = [];
  vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
    const next = script.shift();
    if (!next) throw new Error(`nothing scripted for ${url}`);
    asked.push({
      path: String(url).replace(URL_, ""),
      body: JSON.parse(String(init?.body ?? "{}")),
    });
    return { ok: next.status < 400, status: next.status, json: async () => next.body } as Response;
  });
});

const readable = (html: string) =>
  html.replace(/&#x27;/g, "'").replace(/&quot;/g, '"').replace(/&amp;/g, "&");

/** The card at a door the sequencer produced, on a given deployment. */
const draw = (door: Door, boot: Bootstrap = CLOUD) =>
  readable(
    renderToStaticMarkup(
      <Who url={URL_} boot={boot} from={door} onIn={() => {}} onLocked={() => {}} />,
    ),
  );

/**
 * The card **with no door handed to it**, which is the only way to ask
 * where it opens.
 *
 * Every other case here pins the door, because what they are about is what
 * gets drawn at a state the sequencer produced. That makes all of them
 * blind to the one decision the card makes for itself — *which state to
 * start in* — and a mutation run proved it: replacing the initial state
 * with `AT_THE_DOOR` unconditionally left this file entirely green.
 */
const opensAt = (boot: Bootstrap) =>
  readable(
    renderToStaticMarkup(<Who url={URL_} boot={boot} onIn={() => {}} onLocked={() => {}} />),
  );

/** The thing this page exists not to be. */
const PASSWORD_FIELD = 'type="password"';
const USERNAME_FIELD = 'placeholder="Username"';

/* ── The address, which is where a cloud door opens ───────────────────── */

describe("the page somebody with no account arrives at", () => {
  it("is the prototype's page, and not a password form", () => {
    const html = draw({ at: "door" });

    expect(html).toContain(SIGN_HEADING);
    expect(html).toContain(SIGN_SUB);
    expect(html).toContain(EMAIL_PLACEHOLDER);
    expect(html).toContain(EMAIL_ME_A_CODE);
    expect(html).toContain(CONTINUE_WITH_GOOGLE);
    expect(html).toContain(OR);

    // **The other thing it could plausibly have drawn.** A cloud Firetower
    // issues no passwords, so a username and a password field here are two
    // controls nobody can complete.
    expect(html).not.toContain(PASSWORD_FIELD);
    expect(html).not.toContain(USERNAME_FIELD);
    expect(html).not.toContain("Who are you here?");
    expect(html).not.toContain("Forgotten it?");
    // And the page the owner asked to be rid of does not appear beside it.
    expect(html).not.toContain("First time here?");
    expect(html).not.toContain("Set up your account");
  });

  it("says what continuing agrees to, on the screen where continuing happens", () => {
    const first = draw({ at: "door" });
    expect(first).toContain(BY_CONTINUING);
    expect(first).toContain(TERMS);
    expect(first).toContain(PRIVACY_POLICY);

    // **Not on the second screen**, where the decision has already been
    // made. The notice is under the two controls it is about.
    const second = draw({ at: "sent", email: ANA, expiresInSeconds: 600 });
    expect(second).not.toContain(BY_CONTINUING);
  });

  /* The divider is between two things, so a deployment with one way in
     draws no rule over nothing. */
  /**
   * **The rule, asserted as the element and not as the word.**
   *
   * The word has been *OR*, then the prototype's lower-case *or*, and is
   * *OR* again now the owner has asked for the ordinary divider. Neither
   * case is safe to assert on its own: lower case is a substring of *your*,
   * *for* and *coding*, all three of which are on this screen, so
   * `not.toContain("or")` was false on every page ever drawn here. The
   * divider is the one element with that class, so that is what is checked
   * — and it is built from the constant, so the case is held by
   * `signin-copy-port.test.ts` where both modules can be seen at once.
   */
  const divider = `<div class="or">${OR}</div>`;

  it("draws the divider only where there are two ways in", () => {
    expect(draw({ at: "door" }, CLOUD)).toContain(divider);
    const one = draw({ at: "door" }, CODE_ONLY);
    expect(one).toContain(EMAIL_PLACEHOLDER);
    expect(one).not.toContain(CONTINUE_WITH_GOOGLE);
    expect(one).not.toContain(divider);
  });
});

/* ── The code, which is the only other screen there is ────────────────── */

describe("the code", () => {
  /** Ask for one, through the real sequencer. */
  const sendTo = async (email: string, answer: Answer = onItsWay) => {
    script = [answer];
    return askForACode(URL_, email);
  };

  it("moves to the code form and says where it went", async () => {
    const door = await sendTo(ANA);

    expect(asked).toEqual([{ path: "/api/v1/auth/code", body: { email: ANA } }]);
    expect(door).toEqual({ at: "sent", email: ANA, expiresInSeconds: 600 });

    const html = draw(door);
    expect(html).toContain(ENTER_THE_CODE);
    expect(html).toContain(weSentACodeTo(ANA, 10));
    /* **The prototype's three controls, in its order.** The middle one
       says *Send another code* and not *Send a code*: the first screen's
       button asks for the first one, this one asks again, and they are two
       different sentences in the approved design. */
    expect(html).toContain(SIGN_IN);
    expect(html).toContain(ANOTHER_CODE);
    expect(html).toContain(USE_A_DIFFERENT_ADDRESS);
    expect(html.indexOf(ANOTHER_CODE)).toBeLessThan(html.indexOf(USE_A_DIFFERENT_ADDRESS));
    // Eight boxes, which is the field `SignInCode` draws for both ways.
    expect([...html.matchAll(/data-at="\d"/g)]).toHaveLength(8);
    // And not the address screen it came from.
    expect(html).not.toContain(EMAIL_PLACEHOLDER);
    expect(html).not.toContain(CONTINUE_WITH_GOOGLE);
  });

  /**
   * **The claim this endpoint exists to be able to make.**
   *
   * An address with an account, an address with none, and an address whose
   * account is switched off are one answer — so the screen after them is
   * one screen. A client that branched here would rebuild the oracle the
   * server took apart.
   */
  it("draws the same screen whatever the server found", async () => {
    const known = draw(await sendTo(ANA));
    const unknown = draw(await sendTo("nobody@acme.test"));
    expect(known.replace(ANA, "X")).toBe(unknown.replace("nobody@acme.test", "X"));
  });

  it("signs in on a correct code", async () => {
    const door = (await sendTo(ANA)) as SentDoor;
    script = [signedIn];
    const next = await answerACode(URL_, door, "1234 5678");

    expect(asked[1]).toEqual({
      path: "/api/v1/auth/code/answer",
      // Whitespace in a pasted code is the server's to strip, and the
      // client sends what was typed with its edges trimmed.
      body: { email: ANA, code: "1234 5678" },
    });
    expect(next).toEqual({
      at: "in",
      token: "tok_live",
      user: "ana",
      mustChangePassword: false,
    });
  });

  /**
   * **A wrong code keeps the form**, which is the opposite of what
   * `password+code` does and is the server's decision rather than this
   * client's: one sentence covers six states, so there is nothing to say
   * about whether the attempt is over, and the control that fixes it is on
   * this screen.
   */
  it("keeps the form on a wrong code, with the remedy under it", async () => {
    const door = (await sendTo(ANA)) as SentDoor;
    script = [refused(401, NOT_THE_CODE)];
    const next = await answerACode(URL_, door, "00000000");

    expect(next.at).toBe("sent");
    const html = draw(next);
    expect(html).toContain(NOT_THE_CODE);
    expect(html).toContain(ENTER_THE_CODE);
    // **The thing it must not have done**: dropped back to the address,
    // which would throw away a code that is still live.
    expect(html).not.toContain(EMAIL_PLACEHOLDER);

    // There is no tries-left counter, because the server will not say.
    expect(html).not.toContain("tries left");
    expect(html).not.toContain("1 try left");
  });

  it("says a new one went, and keeps the form when the server would not send", async () => {
    const door = (await sendTo(ANA)) as SentDoor;

    script = [onItsWay];
    const again = await anotherCode(URL_, door);
    expect(again.at).toBe("sent");
    /* **The sentence is the door's and the label is the card's.** The
       second control says *Code sent* only while the card is holding that
       it has just been pressed, which is `Who`'s own state and not
       reachable by mounting at a door — so what is asserted here is the
       thing the sequencer decides, and `the card's handlers` at the bottom
       of `sign-in-code.test.tsx` is what holds the wiring. */
    expect(draw(again)).toContain(ANOTHER_CODE_SENT);
    expect(CODE_SENT).toBe("Code sent");

    // Refused: the code already in the inbox still works, so the form stays
    // and the reason goes under it.
    script = [refused(429, "Too many codes from this network. Try again in 15 minutes.")];
    const over = await anotherCode(URL_, door);
    expect(over.at).toBe("sent");
    expect(draw(over)).toContain("Too many codes from this network");
    expect(draw(over)).not.toContain(EMAIL_PLACEHOLDER);
  });

  /* The deployment changed under an open page. The server's sentence, on
     the address screen, which is where somebody can do something else. */
  it("goes back to the address when the deployment stops offering a code", async () => {
    const next = await sendTo(ANA, refused(400, NO_CODE_SIGNIN_HERE));
    expect(next).toEqual({ at: "door", said: NO_CODE_SIGNIN_HERE });
    expect(draw(next)).toContain(NO_CODE_SIGNIN_HERE);
  });
});

/* ── Google, which is a round trip rather than a request ──────────────── */

describe("Google", () => {
  it("answers where to send the browser, and navigates nothing itself", async () => {
    script = [{ status: 200, body: { authorizeUrl: "https://accounts.google.com/o/oauth2/v2/auth?x=1" } }];
    const leaving = await startGoogle(URL_, "/");

    expect(asked).toEqual([{ path: "/api/v1/auth/google/start", body: { backTo: "/" } }]);
    expect(leaving).toEqual({ go: true, to: "https://accounts.google.com/o/oauth2/v2/auth?x=1" });
  });

  it("stays on the page with a reason when the deployment will not start one", async () => {
    script = [refused(400, "This Firetower doesn't sign in with Google. Ask an administrator for a password.")];
    const leaving = await startGoogle(URL_, "/");

    expect(leaving.go).toBe(false);
    if (leaving.go) throw new Error("unreachable");
    expect(draw(leaving.door)).toContain("doesn't sign in with Google");
  });

  /**
   * **What the address bar says when the browser comes back**, and the
   * three refusals it can carry.
   *
   * The server sends a token rather than a sentence, because this value
   * travels in a URL anybody can edit — a sentence would let somebody put
   * their own words on this Firetower's sign-in page with a link. So the
   * mapping is here, and anything unrecognised reads as the sentence that
   * offers the other way in rather than as nothing.
   */
  it("reads the handle and the three reasons out of the query string", () => {
    expect(landedFromGoogle("")).toEqual({ what: "nothing" });
    expect(landedFromGoogle("?other=1")).toEqual({ what: "nothing" });
    expect(landedFromGoogle("?ftGoogle=abc123")).toEqual({ what: "claim", handle: "abc123" });

    const said = (q: string) => {
      const landed = landedFromGoogle(q);
      if (landed.what !== "problem") throw new Error(`${q} is not a problem`);
      return landed.door.at === "door" ? landed.door.said : undefined;
    };
    expect(said("?ftGoogleProblem=refused")).toBe(GOOGLE_DID_NOT_SIGN_YOU_IN);
    expect(said("?ftGoogleProblem=expired")).toBe(GOOGLE_SIGNIN_OVER);
    expect(said("?ftGoogleProblem=domain")).toBe(GOOGLE_DOMAIN_NOT_ACCEPTED);
    // A value this build does not know is not nothing.
    expect(said("?ftGoogleProblem=something-newer")).toBe(GOOGLE_DID_NOT_SIGN_YOU_IN);
  });
});

/* ── The self-hoster, who must see none of this ───────────────────────── */

/**
 * **The hardest standing constraint on this release**, and the half of it
 * that lives in the client.
 *
 * The server's half is `policy::tests::a_self_hosted_installation_is_not_
 * offered_a_bare_code`, which holds that `code` is never *standing* on an
 * installation nobody configured for it. This is the other end of the same
 * wire: given a `/bootstrap` that does not name it, the card draws exactly
 * what it drew before this release.
 *
 * Both are needed and neither implies the other. A server that never
 * advertises it and a client that draws the page anyway is a dead form; a
 * client that reads the flag correctly and a server that sets it by default
 * is every self-hoster's sign-in page replaced on upgrade.
 */
describe("a self-hosted Firetower", () => {
  /**
   * **Where the door opens, which is the assertion the rest of this file
   * cannot make.**
   *
   * Nothing is handed in, so the card decides — and the deployment is what
   * it decides from. This is the one case that would notice a build where
   * every Firetower opened at the cloud page, which is the shape of the
   * regression the owner's hardest constraint is about.
   */
  it("opens at the password, because nothing told it otherwise", () => {
    const self = opensAt(SELF_HOSTED);
    expect(self).toContain(USERNAME_FIELD);
    expect(self).toContain(PASSWORD_FIELD);
    expect(self).not.toContain(SIGN_HEADING);

    // The control, and the pair is the test: the same card, with the
    // deployment changed, opens at the other one.
    const cloud = opensAt(CLOUD);
    expect(cloud).toContain(SIGN_HEADING);
    expect(cloud).not.toContain(USERNAME_FIELD);

    // And a deployment offering Google alone still opens there, because
    // the question is whether a password is worth asking for rather than
    // whether an address field will be drawn.
    const googleOnly = opensAt({ ...CLOUD, authModes: ["google"] });
    expect(googleOnly).toContain(SIGN_HEADING);
    expect(googleOnly).not.toContain(USERNAME_FIELD);
  });

  it("draws the password form it has always drawn", () => {
    const html = draw({ at: "password" }, SELF_HOSTED);

    expect(html).toContain("Who are you here?");
    expect(html).toContain(USERNAME_FIELD);
    expect(html).toContain(PASSWORD_FIELD);
    expect(html).toContain("Forgotten it? Ask an administrator to reset it.");

    /* **Not one thing from the cloud page**, and the list is the strings the
       cloud page actually draws *now*. Two of these named
       `SIGN_IN_TO_FIRETOWER` and `RUN_ANY_CODING_AGENT` until the onboarding
       took the heading and the sub-head — at which point nothing anywhere
       drew either, and asserting their absence from a self-hosted screen was
       true of every build including one that had deleted this whole file.
       A string has to be drawn somewhere for its absence here to mean
       anything, which is what the control below is. */
    for (const cloudOnly of [
      SIGN_HEADING,
      SIGN_SUB,
      CONTINUE_WITH_GOOGLE,
      EMAIL_PLACEHOLDER,
      BY_CONTINUING,
    ]) {
      expect(html, `a self-hoster is shown "${cloudOnly}"`).not.toContain(cloudOnly);
      /* **The control, and without it the loop above is decoration.** Each
         of these has to be drawn *somewhere* for its absence here to be a
         fact about self-hosting rather than a fact about the string having
         been deleted. The cloud door is where. */
      expect(draw({ at: "door" }, CLOUD), `nothing draws "${cloudOnly}"`).toContain(cloudOnly);
    }
  });

  /**
   * **And the invitation screen the owner asked to delete is still there**,
   * which is the one place this implementation deliberately does not do
   * what the request said in so many words.
   *
   * *We don't want that second page* is about the cloud, and on the cloud
   * there is no second page — `CloudSignIn` is the whole door. That
   * component is also how an invited colleague completes their account on
   * every installation that is not the cloud, and deleting it would take
   * the only way into a self-hosted Firetower that an invitation leads to.
   */
  it("still offers the invited colleague the way in they have", () => {
    const html = draw({ at: "password" }, SELF_HOSTED);
    expect(html).toContain("First time here? Set up your account");
    expect(html).toContain('data-testid="set-up-account"');
  });

  /* The deployment with no relay, which is most of them: one way in, and
     no line under it. */
  it("draws no extra line where a code cannot be sent", () => {
    const bare: Bootstrap = { ...SELF_HOSTED, authModes: ["password"] };
    const html = draw({ at: "password" }, bare);
    expect(html).toContain(PASSWORD_FIELD);
    expect(html).not.toContain("First time here?");
    expect(html).not.toContain(CONTINUE_WITH_GOOGLE);
  });

  /**
   * **The control for the three above.** Every one of them asserts that
   * something is *absent*, which is a shape that passes just as well
   * against a page that draws nothing at all — and against a build where
   * the whole feature was never written. The same card, on the same
   * fixtures, with the deployment changed, has to draw it.
   */
  it("is the deployment that decides, not the card", () => {
    const self = draw({ at: "password" }, SELF_HOSTED);
    const cloud = draw({ at: "door" }, CLOUD);

    expect(self).toContain(USERNAME_FIELD);
    expect(cloud).not.toContain(USERNAME_FIELD);
    expect(cloud).toContain(CONTINUE_WITH_GOOGLE);
    expect(self).not.toContain(CONTINUE_WITH_GOOGLE);
    /* **`SIGN_HEADING`, not `SIGN_IN`.** This line read `toContain(SIGN_IN)`
       — *Sign in* — and passed against the door state only because the old
       heading was *Sign in to Firetower* and contained it. `SIGN_IN` is the
       code screen's button and that screen is not drawn here, so the
       assertion was testing the heading by accident and would have gone on
       passing over a missing button for ever. The heading is what it meant. */
    expect(cloud).toContain(SIGN_HEADING);
  });
});

/* ── Which frame the door is drawn in ─────────────────────────────────── */

/**
 * The tower, and the one condition that puts it there.
 *
 * Asserted as the whole table rather than as the case that motivated it.
 * Three of the four answers are *no*, and a `false` on its own is also what
 * a build that had deleted the branch returns — so the `true` is in the same
 * test, which is the QA plan's Rule 1 applied to a boolean.
 */
describe("the frame the door is drawn in", () => {
  const BACK = () => {};

  it("is the tower only where the deployment is a cloud one and the address is fixed", () => {
    expect({
      cloudServedPage: onTheTower(CLOUD, undefined),
      cloudInTheApp: onTheTower(CLOUD, BACK),
      selfHostedServedPage: onTheTower(SELF_HOSTED, undefined),
      selfHostedInTheApp: onTheTower(SELF_HOSTED, BACK),
    }).toEqual({
      cloudServedPage: true,
      cloudInTheApp: false,
      selfHostedServedPage: false,
      selfHostedInTheApp: false,
    });
  });

  /**
   * **A self-hoster cannot reach it by any route.**
   *
   * Not just the two above: every `authModes` a self-hosted installation can
   * answer, against both frames. `atTheDoor` is the seam, and the thing that
   * would break this is somebody widening it to mean *is a browser* rather
   * than *signs in without a password*.
   */
  it.each([
    ["password"],
    ["password", "code+password"],
    ["code+password"],
    /* **The three that were missing, and the first of them broke.** Every
       mode set here lacked `code` and `google`, so `atTheDoor` was false
       for all of them and the assertion held without ever reaching the
       condition it is about. A self-hosted installation configured for
       emailed codes is passwordless **and** sells nothing, and it drew the
       tower. */
    ["code"],
    ["code", "google"],
    ["google"],
  ])("never draws the tower for a deployment offering %s", (...modes) => {
    const boot: Bootstrap = { ...SELF_HOSTED, authModes: modes };
    expect(onTheTower(boot, undefined)).toBe(false);
    expect(onTheTower(boot, BACK)).toBe(false);
  });

  /**
   * **The control on the three new rows**, without which they hold for an
   * `onTheTower` that had stopped answering true to anybody. The same mode
   * sets, on a deployment that sells organisations.
   */
  it.each([["code"], ["code", "google"], ["google"]])(
    "still draws it on a cloud deployment offering %s",
    (...modes) => {
      expect(onTheTower({ ...CLOUD, authModes: modes }, undefined)).toBe(true);
    },
  );

  /**
   * **A self-hoster's door says what it has always said.**
   *
   * The door's two lines moved to `onboarding-copy.ts` for the cloud and
   * were then drawn unconditionally, so an installation using emailed codes
   * was told its agents run *in cloud sandboxes* — the cloud's own sentence
   * about a product it does not have, whatever that sentence says this
   * month. What it said before this release, and says again, is *Run any
   * coding agent, on your own servers*.
   *
   * Both halves of every pair in the same test: *the cloud line is absent*
   * holds for a door that draws nothing, and *the self-hosted line is
   * present* holds for one that draws both.
   */
  it("draws the cloud's two lines where organisations are sold", () => {
    const html = draw({ at: "door" }, CLOUD);
    expect(html).toContain(SIGN_HEADING);
    expect(html).toContain(SIGN_SUB);
    expect(html).not.toContain(SIGN_IN_TO_FIRETOWER);
    expect(html).not.toContain(RUN_ANY_CODING_AGENT);
  });

  it("draws the self-hoster's where nothing is sold", () => {
    const html = draw({ at: "door" }, SELF_HOSTED_CODE);
    expect(html).toContain(SIGN_IN_TO_FIRETOWER);
    expect(html).toContain(RUN_ANY_CODING_AGENT);
    expect(html).not.toContain(SIGN_HEADING);
    expect(html).not.toContain(SIGN_SUB);
    /* The door still works — this deployment does sign people in with a
       code, and the control for it is there. What changed is the sentence
       over it, and nothing else. */
    expect(html).toContain(EMAIL_ME_A_CODE);
    /* And no tower in the markup, which is the frame's half of the same
       mistake. */
    expect(html).not.toContain('class="sc"');
    expect(html).not.toContain('data-testid="onboarding"');
  });

  /** The same fork on the second screen, where the code is typed. */
  it("says the deployment's own thing on the code screen too", () => {
    const sent: Door = { at: "sent", email: ANA, expiresInSeconds: 600 };
    const cloud = draw(sent, CLOUD);
    expect(cloud).toContain(SIGN_HEADING);
    expect(cloud).toContain(ENTER_THE_CODE);
    expect(cloud).not.toContain(CHECK_YOUR_EMAIL);

    const own = draw(sent, SELF_HOSTED_CODE);
    expect(own).toContain(CHECK_YOUR_EMAIL);
    expect(own).not.toContain(SIGN_HEADING);
    expect(own).not.toContain(ENTER_THE_CODE);
    /* The address and the expiry stay on both: they are facts about this
       attempt rather than about the deployment. */
    expect(own).toContain(ANA);
  });

  /**
   * The panel naming which Firetower this is goes with the frame.
   *
   * On a served page there is one Firetower and no second to tell it apart
   * from; in the app somebody picked, and both the name and the way back out
   * of it have to stay. Both halves here, because *no panel* is also what a
   * broken render looks like.
   */
  it("keeps the Firetower panel wherever there was a choice", () => {
    const servedPage = readable(
      renderToStaticMarkup(
        <Who url={URL_} boot={CLOUD} from={{ at: "door" }} onIn={() => {}} onLocked={() => {}} />,
      ),
    );
    const inTheApp = readable(
      renderToStaticMarkup(
        <Who
          url={URL_}
          boot={CLOUD}
          from={{ at: "door" }}
          onBack={BACK}
          onIn={() => {}}
          onLocked={() => {}}
        />,
      ),
    );
    expect(servedPage).not.toContain('class="found"');
    expect(inTheApp).toContain('class="found"');
    expect(inTheApp).toContain("Firetower");
    /* And a self-hoster keeps it on a served page too, which is the half
       that would go if the condition were read as "is a browser". */
    const selfHosted = draw({ at: "password" }, SELF_HOSTED);
    expect(selfHosted).toContain('class="found"');
  });
});
