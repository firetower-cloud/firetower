/**
 * The two clients and the control plane say the same words about signing in.
 *
 * Three claims, and the middle one is load-bearing in a way the other two
 * are not.
 *
 * 1. **The desk's copy and the phone's are one set.** The reason
 *    `org-copy-port.test.ts` gives: there is no shared package between the
 *    two clients, and a person moves between the two surfaces.
 *
 * 2. **Every sentence the clients quote from the server is the server's.**
 *    `POST /auth/challenge/answer` answers four refusals with one status and
 *    one `ErrorCode`, and one of them keeps you on the code form while three
 *    end the attempt. The client tells them apart by the sentence, so a
 *    sentence that drifts is not a cosmetic difference: it is a code form
 *    that stops recognising *out of guesses* and strands somebody on a
 *    challenge the server has thrown away. This is what makes that safe —
 *    the drift is a red suite rather than a silent behaviour change.
 *
 * 3. **The number of guesses the client counts down from is the server's**,
 *    and so is **the number of boxes the field draws**. Neither is published:
 *    the refusal carries no count and the challenge carries no length, so the
 *    client has to know `WRONG` and `DIGITS`.
 *
 * The two sequencers are held to each other at the bottom, whole-file: the
 * phone's is a verbatim port of the desk's bar two lines, both of which are
 * named here.
 *
 * **One of these strings is declared by both clients and drawn only by the
 * desk**: `codeSentTo`. Signing up is web-only for now, so the phone's door
 * never takes the branch that sets `viaSignup` — but the two copy modules
 * are one set, so a name on one is a name on the other.
 * `org-copy-port.test.ts` makes the same call about `YOU_ARE_HERE` in the
 * other direction and has the reasoning. Nothing checks which client draws
 * what; this sentence is the whole of the enforcement.
 *
 * **Three names that were here are gone**, and `the door's copy` below is
 * what holds them gone. `SIGNUP_LINK` was the second of two lines under the
 * password form and is deleted; `WHERE_TO_SEND` and `WHERE_TO_SEND_NEW` were
 * the two address screens' sub-heads and went with the merge that left one
 * address screen. The surviving line is asserted character for character,
 * because *keep this one unchanged* is not a thing a diff can be trusted
 * with.
 *
 * **It is the same test in both suites, and that is the path filters'
 * doing.** `desktop.yml` runs on `desktop/**` and `mobile.yml` on
 * `mobile/**`, so a change to one client never runs the other's suite. Both
 * workflows also watch `crates/ft-server/src/auth/copy.rs` and
 * `challenge.rs`, which is what makes claims 2 and 3 run on the edit that
 * would break them.
 *
 * Read as text rather than imported: the Rust is not importable, and the two
 * clients live in different packages with different resolvers.
 */
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

/**
 * Read a file the same way on every platform.
 *
 * **Git on Windows checks out with CRLF by default**, so on that runner every
 * file below arrives with `\r\n` where macOS and Linux see `\n`. That is not
 * cosmetic here: [`rustStrings`] joins Rust's line continuations by matching a
 * backslash followed by a newline, and `\` + `\r\n` is not `\` + `\n` — so the
 * two constants that span more than one line came back with a stray carriage
 * return and an unjoined backslash still in them, and only there.
 *
 * **It passed on two platforms out of three and failed on the one it had not
 * been run on**, which is this file's own subject one layer up: a check is
 * worth what it is enforceable on, and this one was enforceable on part of
 * the fleet. So the normalising is at the read rather than in each parser,
 * and *the same answer from a Windows checkout* below drives this function
 * over a real CRLF file — so the Windows answer is checked everywhere rather
 * than only on Windows.
 */
const lf = (text: string) => text.replace(/\r\n/g, "\n");
const read = (at: URL | string) => lf(readFileSync(at, "utf8"));

const DESK_COPY = new URL("../../../desktop/src/ui/signin-copy.ts", import.meta.url);
const PHONE_COPY = new URL("../../../mobile/src/ui/signin-copy.ts", import.meta.url);
const DESK_FLOW = new URL("../../../desktop/src/signin.ts", import.meta.url);
const PHONE_FLOW = new URL("../../../mobile/src/api/signin.ts", import.meta.url);
const DESK_DOOR = new URL("../../../desktop/src/ui/Connect.tsx", import.meta.url);
const PHONE_DOOR = new URL("../../../mobile/app/connect.tsx", import.meta.url);
const DESK_STYLES = new URL("../../../desktop/src/styles.css", import.meta.url);
/** Where the cloud door's own seven words live. The phone has no counterpart. */
const DESK_ONBOARDING_COPY = new URL(
  "../../../desktop/src/ui/onboarding/onboarding-copy.ts",
  import.meta.url,
);
const SERVER_COPY = new URL("../../../crates/ft-server/src/auth/copy.rs", import.meta.url);
const SERVER_CHALLENGE = new URL("../../../crates/ft-server/src/auth/challenge.rs", import.meta.url);
const SERVER_AUTH = new URL("../../../crates/ft-server/src/api/auth.rs", import.meta.url);
const SERVER_GOOGLE = new URL("../../../crates/ft-server/src/oauth/google.rs", import.meta.url);
const PHONE_GOOGLE = new URL("../../../mobile/src/api/google.ts", import.meta.url);
const PHONE_CONFIG = new URL("../../../mobile/app.config.ts", import.meta.url);

/**
 * The constants a client quotes rather than writes.
 *
 * Listed rather than inferred from the names that happen to match, so that
 * adding a tenth is a decision somebody writes down. The check below also
 * runs the other way: a client constant whose name is a server constant's
 * and is **not** in this list fails, because it is a sentence that looks
 * quoted and is not held to anything.
 */
const FROM_THE_SERVER = [
  "WRONG_CODE",
  "OUT_OF_GUESSES",
  "CODE_EXPIRED",
  "CHALLENGE_UNKNOWN",
  "TOO_MANY_CODES",
  "NO_ADDRESS_TO_SEND_TO",
  "COULD_NOT_SEND",
  "NO_CODE_NEEDED",
  "NEEDS_A_CODE",
  "NOT_THE_FIRST_CODE",
  "FIRST_SIGNIN_OVER",
  "ALREADY_HAS_A_PASSWORD",
  "NO_FIRST_SIGNIN_HERE",
  /* The one page: `code` and `google`. Six more sentences the clients show
     as the server sent them, held to `auth/copy.rs` by the same comparison
     as the thirteen above.

     `NOT_THE_CODE` is deliberately the same words as `NOT_THE_FIRST_CODE`
     and is a separate name at both ends, because the two doors are
     separate: `copy::tests::the_two_code_refusals_are_one_sentence` is
     what keeps them together while they should be. */
  "NOT_THE_CODE",
  "NO_CODE_SIGNIN_HERE",
  "NO_GOOGLE_HERE",
  "GOOGLE_DID_NOT_SIGN_YOU_IN",
  "GOOGLE_SIGNIN_OVER",
  "GOOGLE_DOMAIN_NOT_ACCEPTED",
];

/**
 * Every exported string in a client copy module, as `name → what it
 * produces`.
 *
 * A constant gives its literal; a template function gives its template with
 * the parameters left in, which is what makes `A code went to ${masked}.`
 * comparable across two files that both have to produce that sentence.
 */
function strings(source: string): Map<string, string> {
  const out = new Map<string, string>();
  /* Constants, on one line or wrapped onto the next by the formatter. */
  for (const m of source.matchAll(/^export const (\w+) =\s*\n?\s*"([^"]*)";$/gm)) {
    out.set(m[1], m[2]);
  }
  /* Templates: export const name = (args) => `...`; */
  for (const m of source.matchAll(/^export const (\w+) = \([^)]*\) =>\s*\n?\s*`([^`]*)`;$/gm)) {
    out.set(m[1], m[2]);
  }
  /* The one conditional: a singular and a plural. */
  const both = source.match(
    /^export const (\w+) = \(n: number\) => \(n === 1 \? "([^"]*)" : `([^`]*)`\);$/m,
  );
  if (both) {
    out.set(`${both[1]}.one`, both[2]);
    out.set(`${both[1]}.many`, both[3]);
  }
  return out;
}

/**
 * Every `pub const NAME: &str = "…";` in a Rust module.
 *
 * Rust's line continuation is applied: a `\` at the end of a line eats the
 * newline and the next line's leading whitespace, so the literal in the
 * source is not the string the server sends.
 */
function rustStrings(source: string): Map<string, string> {
  const out = new Map<string, string>();
  for (const m of source.matchAll(/pub const (\w+): &str =\s*"([^"]*)";/g)) {
    out.set(m[1], m[2].replace(/\\\n\s*/g, ""));
  }
  return out;
}

describe("the phone's sign-in copy is the desk's", () => {
  const desk = strings(read(DESK_COPY));
  const phone = strings(read(PHONE_COPY));

  /* The control on everything below: a regex that matched nothing would make
     two empty maps equal, which is the shape of a check that cannot fail. */
  it("reads both files", () => {
    expect(desk.size).toBeGreaterThan(15);
    expect(phone.size).toBeGreaterThan(15);
    expect(desk.get("CHECK_YOUR_EMAIL")).toBe("Check your email");
    expect(phone.get("triesLeft.one")).toBe("1 try left");
  });

  it("declares the same names", () => {
    expect([...phone.keys()].sort()).toEqual([...desk.keys()].sort());
  });

  it("says the same thing for every one of them", () => {
    for (const [name, said] of desk) {
      expect(phone.get(name), `${name} differs between the two clients`).toBe(said);
    }
  });
});

describe("the sentences the clients quote are the server's", () => {
  const server = rustStrings(read(SERVER_COPY));
  const desk = strings(read(DESK_COPY));

  it("read the Rust", () => {
    expect(server.size).toBeGreaterThanOrEqual(FROM_THE_SERVER.length);
    // A continuation that was not joined would leave a backslash in here.
    expect(server.get("NO_ADDRESS_TO_SEND_TO")).toBe(
      "This account has no email address, so no code can be sent. Your password alone will sign you in until an administrator adds one.",
    );
  });

  for (const name of FROM_THE_SERVER) {
    it(`${name} is byte-for-byte what the server sends`, () => {
      const said = server.get(name);
      expect(said, `${name} is not a const in auth/copy.rs any more`).toBeTruthy();
      expect(desk.get(name)).toBe(said);
    });
  }

  /* And the other direction: a client constant that shares a name with a
     server one, and is not declared a quotation, is a sentence pretending to
     be held to something. */
  it("claims every server sentence it has a name for", () => {
    const shared = [...desk.keys()].filter((n) => server.has(n));
    expect(shared.sort()).toEqual([...FROM_THE_SERVER].sort());
  });
});

describe("the guesses the client counts down from", () => {
  it("are the ones the server allows", () => {
    const rust = read(SERVER_CHALLENGE).match(/const WRONG: usize = (\d+);/);
    expect(rust, "WRONG is not a const in auth/challenge.rs any more").toBeTruthy();
    const client = read(DESK_FLOW).match(/export const GUESSES = (\d+);/);
    expect(client, "GUESSES is not a const in signin.ts any more").toBeTruthy();
    expect(client?.[1]).toBe(rust?.[1]);
  });
});

/**
 * How many boxes the field draws.
 *
 * The same shape as the guess limit above and for the same reason: the
 * challenge response carries no length, so a field that draws one box per
 * digit has to know the number. A server that moved to six would leave two
 * boxes nobody can fill and a code that never completes itself, with nothing
 * else going red.
 */
describe("the boxes the field draws", () => {
  it("are as many as the server's code has digits", () => {
    const rust = read(SERVER_CHALLENGE).match(/const DIGITS: u32 = (\d+);/);
    expect(rust, "DIGITS is not a const in auth/challenge.rs any more").toBeTruthy();
    const client = read(DESK_FLOW).match(/export const DIGITS = (\d+);/);
    expect(client, "DIGITS is not a const in signin.ts any more").toBeTruthy();
    expect(client?.[1]).toBe(rust?.[1]);
  });
});

/**
 * The platform this suite could not see.
 *
 * Everything above reads files out of the checkout, so what it proves is a
 * fact about *this* checkout's line endings. On the Windows leg of
 * `desktop.yml` that is a different file, and the four cases that read the
 * Rust went red there while every other platform was green.
 *
 * So the CRLF checkout is made rather than waited for: the real files are
 * rewritten with Windows line endings into a temporary directory and read
 * back through [`read`], the same entry point the cases above use. Done this
 * way, deleting the normalising from `read` fails here on a Mac.
 *
 * Each case carries its own control, because a fixture where the fixed and
 * the broken reader agree would prove nothing: the un-normalised parse is
 * asserted to be *different*, which is what says the line endings were the
 * thing.
 */
describe("the same answer from a Windows checkout", () => {
  /** The same bytes, with the line endings a Windows checkout has. */
  const asWindows = (at: URL, name: string): string => {
    const where = join(mkdtempSync(join(tmpdir(), "signin-copy-")), name);
    writeFileSync(where, readFileSync(at, "utf8").replace(/\r?\n/g, "\r\n"));
    return where;
  };

  it("parses the server's constants, continuations and all", () => {
    const crlf = asWindows(SERVER_COPY, "copy.rs");
    expect(rustStrings(read(crlf))).toEqual(rustStrings(read(SERVER_COPY)));

    // The control. `\` + `\r\n` is not the continuation the join matches, so
    // a reader that does not normalise keeps the backslash and the carriage
    // return — on the two constants that span a line, and nowhere else.
    const raw = rustStrings(readFileSync(crlf, "utf8"));
    expect(raw.get("NO_ADDRESS_TO_SEND_TO")).not.toBe(
      rustStrings(read(SERVER_COPY)).get("NO_ADDRESS_TO_SEND_TO"),
    );
    expect(raw.get("TOO_MANY_CODES")).toBe(
      rustStrings(read(SERVER_COPY)).get("TOO_MANY_CODES"),
    );
  });

  /**
   * **This one is green without the normalising, and that is written down
   * rather than left to be discovered.** [`strings`] anchors its patterns on
   * a multiline `$`, which JavaScript matches before a carriage return as
   * well as before a newline, so those regexes have always been insensitive
   * to this. It is luck, not design — the two parsers in this file were
   * written the same afternoon and only one of them happened to be right.
   *
   * Kept as the net for the next pattern added here. `rustStrings` was also
   * fine until it grew one that matched `\n` directly.
   */
  it("parses both clients' copy modules, as it already did", () => {
    for (const at of [DESK_COPY, PHONE_COPY]) {
      expect(strings(read(asWindows(at, "signin-copy.ts")))).toEqual(strings(read(at)));
    }
  });

  it("holds the two sequencers to each other", () => {
    // The whole-file comparison is the one that would quietly keep working on
    // a Windows runner — both files arrive with the same endings — and stop
    // the moment only one of them did. Read normalised, it cannot.
    expect(read(asWindows(PHONE_FLOW, "signin.ts"))).toBe(read(PHONE_FLOW));
    expect(read(asWindows(DESK_FLOW, "signin.ts"))).toBe(read(DESK_FLOW));
  });
});

describe("the phone's sign-in sequence is the desk's", () => {
  /**
   * The two documented differences, and nothing else.
   *
   * Whole-file rather than export by export, because this is a port rather
   * than a parallel implementation: every line of it has to mean the same
   * thing on both clients, including the comments that say why.
   */
  const PORTED = [
    [
      " * `mobile/src/api/signin.ts` is a port of this file, held to it by\n * `signin-port.test.ts`.",
      " * A port of `desktop/src/signin.ts`, held to it by `signin-port.test.ts`.\n * The only differences are the two import paths below.",
    ],
    ['from "~/probe";', 'from "~/api/probe";'],
  ] as const;

  it("is the same file, bar the header and the import", () => {
    let desk = read(DESK_FLOW);
    for (const [from, to] of PORTED) {
      expect(desk, `the desk's sequencer no longer contains: ${from.slice(0, 40)}`).toContain(from);
      desk = desk.replace(from, to);
    }
    expect(read(PHONE_FLOW)).toBe(desk);
  });
});

/**
 * The way into a first sign-in is drawn quietly on both clients.
 *
 * **The two said the same four words at two different volumes**, which is
 * one of them being wrong about how important they are. The phone drew
 * *First time here? Set up your account* as an underlined `--color-slate`
 * link under the password field — the brightest thing on that part of the
 * screen — and the desk draws it as plain `--color-dim` text. The desk is
 * right: most people who read that line have a password and should read past
 * it.
 *
 * Here rather than in a screen test because **the phone's suite renders no
 * screens** — every mobile test is over a pure module, and adding a renderer
 * to assert one class name is a change to that arrangement rather than a
 * check. Read as text, which is what the rest of this file does anyway.
 *
 * It is the weight that is pinned, not the markup: both clients may draw this
 * however they like as long as neither makes it a link.
 */
describe("the way in is the same weight on both clients", () => {
  /**
   * What styles the line, on whichever client.
   *
   * **The class attribute, not the text around it.** The first version of
   * this sliced a few hundred characters either side of the usage and asked
   * whether the word *underline* was in them — which went red on the commit
   * that fixed the drift, because the comment explaining the fix names the
   * two things it removed. A check that a correct implementation cannot
   * satisfy is worse than no check.
   *
   * `lastIndexOf`, because the first mention on both clients is the import
   * at the top of the file. The nearest preceding `className` is the one on
   * the element that carries the words, on both.
   */
  const wayIn = (at: URL): string => {
    const source = read(at);
    const where = source.lastIndexOf("FIRST_TIME_HERE");
    expect(where, `FIRST_TIME_HERE is not drawn in ${at.pathname}`).toBeGreaterThan(-1);
    const styled = [...source.slice(0, where).matchAll(/className="([^"]*)"/g)].at(-1)?.[1] ?? "";
    expect(styled, `nothing styles the way in in ${at.pathname}`).not.toBe("");
    return styled;
  };

  /* The control on the two below. A helper that found no class would make
     every `not.toContain` pass, which is the shape of a check that cannot
     fail — so the helper asserts it found one, and this names the element
     QA knows it by on each client. */
  it("finds the control on both", () => {
    expect(read(DESK_DOOR)).toContain('data-testid="set-up-account"');
    expect(read(PHONE_DOOR)).toContain('testID="set-up-account"');
    expect(wayIn(DESK_DOOR)).not.toBe("");
    expect(wayIn(PHONE_DOOR)).not.toBe("");
  });

  it("is not a link on either", () => {
    for (const at of [DESK_DOOR, PHONE_DOOR]) {
      const styled = wayIn(at);
      expect(styled, `${at.pathname} underlines it`).not.toContain("underline");
      expect(styled, `${at.pathname} draws it in slate`).not.toContain("slate");
    }
  });

  /**
   * And it is the dim colour on both. The desk reaches it through `.alt`,
   * which `styles.css` defines once for this card; the phone names it on the
   * element. Different routes, one value — so the route is read on each and
   * the value is asserted.
   */
  it("is the dim colour on both", () => {
    expect(wayIn(DESK_DOOR)).toContain("alt");
    expect(read(DESK_STYLES)).toMatch(/\.first \.alt \{[^}]*color: var\(--color-dim\)/);
    expect(wayIn(PHONE_DOOR)).toContain("text-dim");
  });
});

/**
 * The door says one thing, and it is the sentence that already shipped.
 *
 * **The surviving line is asserted as a literal rather than compared across
 * the two clients.** Everything above proves the desk and the phone agree;
 * two clients that drifted together would satisfy all of it. The approved
 * design keeps this string character for character, so the characters are
 * written out here — the one check a reviewer reading the diff could not
 * do by eye.
 *
 * **And the three that went are held gone**, because a deletion that comes
 * back is as quiet as a reword. `strings` reads declarations, so a name
 * mentioned in a comment — all three are, where they say why they left —
 * does not count as present.
 */
describe("the copy the door is left with", () => {
  const desk = strings(read(DESK_COPY));
  const phone = strings(read(PHONE_COPY));

  it("is the invitation line, unchanged", () => {
    for (const [name, copy] of [["the desk", desk], ["the phone", phone]] as const) {
      expect(copy.get("FIRST_TIME_HERE"), `${name} has reworded the one line`).toBe(
        "First time here? Set up your account",
      );
    }
  });

  /* `New here? Set up an account`, and the two sub-heads over the address
     field. `signup.test.tsx` has the behaviour; this is the names. */
  for (const gone of ["SIGNUP_LINK", "WHERE_TO_SEND", "WHERE_TO_SEND_NEW"]) {
    it(`has no ${gone}`, () => {
      expect(desk.has(gone), `the desk declares ${gone} again`).toBe(false);
      expect(phone.has(gone), `the phone declares ${gone} again`).toBe(false);
    });
  }

  /**
   * **The pair the self-hosted door draws, named rather than left to the
   * general equality above.**
   *
   * They stopped being drawn and nobody noticed. The cloud door's two
   * lines moved to `onboarding-copy.ts` and were then drawn on every
   * deployment, so an installation signing people in with emailed codes was
   * told its agents run *in cloud sandboxes* — whatever the cloud's own
   * sentence happened to say that week, about a product it has not got, in
   * place of *on your own servers*.
   *
   * The equality above would still have passed with both of these orphaned,
   * because the phone kept drawing them and the desk simply stopped. So
   * they are named here, and what makes the name mean something is
   * `cloud-signin.test.tsx`, which asserts the desk draws exactly these two
   * where `billingUrl` is null.
   */
  it("is the self-hosted door's two lines, unchanged", () => {
    for (const [name, copy] of [["the desk", desk], ["the phone", phone]] as const) {
      expect(copy.get("SIGN_IN_TO_FIRETOWER"), `${name} has reworded the heading`).toBe(
        "Sign in to Firetower",
      );
      expect(copy.get("RUN_ANY_CODING_AGENT"), `${name} has reworded the line under it`).toBe(
        "Run any coding agent, on your own servers",
      );
    }
  });

  /* The control on the five above: a `strings` that stopped matching would
     make every `has` false and every `get` undefined. */
  it("read the modules", () => {
    expect(desk.get("SET_UP_YOUR_ACCOUNT")).toBe("Set up your account");
    expect(phone.get("SEND_A_CODE")).toBe("Send a code");
  });
});

/**
 * **The cloud door's own words are the desk's alone, and that separation is
 * what protects the phone.**
 *
 * The seven the onboarding took — the heading, the line under it, the code
 * button, the rule between the two ways in, the two legal labels and the
 * code screen's instruction — are declared in `onboarding-copy.ts` rather
 * than edited into `signin-copy.ts`, because the names they would have
 * replaced are drawn by `FirstSignIn.tsx` and `SignInCode.tsx` as well and
 * are held character-for-character against the phone two blocks up.
 * Rewording them in place would have reworded a self-hoster's invitation
 * screen and the phone's door.
 *
 * **Nothing enforced that until now.** The reasoning was a comment. What
 * makes it a rule is below: no name may be declared in both modules, so a
 * later edit to the cloud's copy cannot reach the ported set at all. It is
 * the structural version of the regression this release already shipped
 * once.
 */
describe("the cloud door's words and the ported ones are two sets", () => {
  const ported = strings(read(DESK_COPY));
  const cloud = strings(read(DESK_ONBOARDING_COPY));

  it("read both modules", () => {
    expect(ported.size).toBeGreaterThan(15);
    expect(cloud.size).toBeGreaterThan(15);
    expect(cloud.get("SIGN_HEADING")).toBe("Your coding agents, always on");
  });

  /**
   * **Every name declared in both, with what each one says.**
   *
   * They are not disjoint and must not be: four of these are §7's *places
   * the brief's prose and the prototype disagree*, where the prototype wins
   * for the cloud door and the existing word stays everywhere else —
   * `Terms` against `terms`, `Privacy Policy` against `privacy policy`, and
   * a `NO_CODE_NEEDED` that is a whole different sentence. It was four
   * until the owner's polish pass put the divider in upper case on the
   * cloud door too; `OR` is now one of the seven that are the same string
   * twice, which is harmless and still worth knowing about.
   *
   * **The hazard is that they look like one constant.** Editing
   * `signin-copy.ts`'s `OR` to lower case, believing it is the door's,
   * rewords the self-hosted invitation screen and the phone — which is this
   * release's shipped regression in miniature. So the pairs are written
   * out: changing either side is a red test that names which surface each
   * value feeds, rather than a diff nobody connects to the other module.
   */
  it("names what is declared twice, and what each copy says", () => {
    const both = [...cloud.keys()]
      .filter((n) => ported.has(n))
      .sort()
      .map((n) => [n, ported.get(n), cloud.get(n)]);
    expect(both).toEqual([
      ["BY_CONTINUING", "By continuing you agree to the", "By continuing you agree to the"],
      ["CODE_FIELD", "Sign-in code", "Sign-in code"],
      ["CONTINUE_WITH_GOOGLE", "Continue with Google", "Continue with Google"],
      ["EMAIL_FIELD", "Email address", "Email address"],
      ["EMAIL_PLACEHOLDER", "you@company.com", "you@company.com"],
      [
        "NO_CODE_NEEDED",
        "This Firetower signs in with a password. There is no code.",
        "No code needed",
      ],
      /* **The same word on both sides now, and it was the owner who closed
         the gap.** The cloud door's divider was the prototype's lower-case
         *or*, drawn as a bare word because the rule either side of it only
         ever existed under `.first`; the owner asked for the ordinary
         thing — centred, upper case, a rule each side — so the cloud's
         copy has become what the ported one has always said. The row stays
         because the hazard it names has not gone anywhere: these are still
         two constants, and lower-casing this one would reword a
         self-hoster's invitation screen and the phone. */
      ["OR", "OR", "OR"],
      ["PRIVACY_POLICY", "Privacy Policy", "privacy policy"],
      ["TERMS", "Terms", "terms"],
      ["USE_A_DIFFERENT_ADDRESS", "Use a different address", "Use a different address"],
    ]);
  });

  /**
   * **The owner's own sentence, character for character.**
   *
   * Everything else that touches this line — both of this door's test
   * files, in eight places — compares the markup against `SIGN_SUB`, which
   * is exactly the shape that lets the constant be reworded with the whole
   * suite green. The heading one line up is pinned against that for the
   * same reason. This is the line under it, and the owner wrote it: it is a
   * contract rather than a draft, and *improving* it is what this fails
   * for.
   */
  it("is the line under the heading, as the owner wrote it", () => {
    expect(cloud.get("SIGN_SUB")).toBe(
      "Run Claude Code, Codex, and other coding agents with as many subscriptions as you like, in cloud sandboxes or on your own infrastructure.",
    );
  });

  /**
   * And the seven the door actually draws are all on the cloud side, so a
   * later rewording lands where it is meant to. Named because *share no
   * name* is also satisfied by an empty module.
   */
  it("holds the door's seven on the cloud side", () => {
    for (const name of [
      "SIGN_HEADING",
      "SIGN_SUB",
      "EMAIL_ME_A_CODE",
      "OR",
      "TERMS",
      "PRIVACY_POLICY",
      "ENTER_THE_CODE",
    ]) {
      expect(cloud.has(name), `${name} is not the onboarding's`).toBe(true);
    }
  });
});

/**
 * Where a finished Google sign-in lands on the phone.
 *
 * **Two constants and one round trip.** `api::auth::APP_LANDING` is what
 * the server matches whole before it will redirect anywhere off its own
 * interface, and `mobile/src/api/google.ts`'s is what the app asks for and
 * what the system browser watches for. A drift in either is not a visible
 * failure: the browser sits on a page it does not recognise, the app waits
 * for a navigation that never matches, and the sign-in hangs with nothing
 * said. So it is held here, where the Rust is already being read.
 *
 * **The parameter names are held by the same reasoning one line up**, and
 * for a surface the desk already has — `GOOGLE_HANDLE` and `GOOGLE_PROBLEM`
 * are declared in the sequencer both clients share, so those are checked
 * for both and this one only for the phone.
 *
 * Nothing on the desk has an app landing. It is a page: the redirect comes
 * back to a path on the interface it was served from, which is what
 * `safe_back_to` admits without any of this.
 */
describe("the app's landing is the server's", () => {
  const rust = read(SERVER_AUTH);

  /** `pub const NAME: &str = "…";`, for the three constants read here. */
  const constant = (name: string): string | undefined =>
    rust.match(new RegExp(`pub const ${name}: &str = "([^"]*)";`))?.[1];

  it("read the Rust", () => {
    expect(constant("HANDLE"), "HANDLE is not a const in api/auth.rs any more").toBe("ftGoogle");
    expect(constant("PROBLEM")).toBe("ftGoogleProblem");
  });

  it("is the same URL on the phone and on the control plane", () => {
    const server = constant("APP_LANDING");
    expect(server, "APP_LANDING is not a const in api/auth.rs any more").toBeTruthy();
    const phone = read(PHONE_GOOGLE).match(/export const APP_LANDING = "([^"]*)";/);
    expect(phone, "APP_LANDING is not a const in api/google.ts any more").toBeTruthy();
    expect(phone?.[1]).toBe(server);
  });

  /**
   * And it is the scheme this app actually registers.
   *
   * The third place the same fact lives, and the one nobody would think to
   * check: `app.config.ts` declares the scheme to the two platforms, and a
   * landing on a scheme the app has not claimed is a redirect the system
   * hands to nothing. Read off the config rather than assumed.
   */
  it("is on the scheme the app registers", () => {
    const scheme = read(PHONE_CONFIG).match(/^  scheme: "([^"]*)",$/m);
    expect(scheme, "scheme is not declared in app.config.ts any more").toBeTruthy();
    expect(constant("APP_LANDING")).toMatch(new RegExp(`^${scheme?.[1]}://`));
  });

  /**
   * **Google is told the web callback and never this.** The owner's console
   * task turns on it: a mobile sign-in needs no second OAuth client and no
   * second redirect URI, because the app's scheme never reaches Google.
   * `oauth::google::redirect_uri` is built from `api_url` whoever started
   * the round trip, and `api::auth::tests::google_is_never_told_about_the_app`
   * holds the same claim on the Rust side.
   */
  it("is not what Google is told to redirect to", () => {
    const redirect = read(SERVER_GOOGLE).match(/format!\(\s*"(\{\}[^"]*)",/);
    expect(redirect, "redirect_uri no longer builds its URI with format!").toBeTruthy();
    expect(redirect?.[1]).toBe("{}/api/v1/auth/google/callback");
    expect(redirect?.[1]).not.toContain("firetower://");
  });
});
