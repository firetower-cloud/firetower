/**
 * The ways this client treats as proving an address are the server's.
 *
 * **`canProveAnAddress` is a transcription of a server rule, and this is what
 * stops the transcription going stale.** Its own documentation said so before
 * this file existed — *a transcription of a server rule, which is the defect
 * in it* — and then named the day it would come apart: *Google is the other
 * [way that proves an address] and is not implemented, and they would come
 * apart the day it is.* That day was 0.92.0. `google` and `code` were wired,
 * `FIRETOWER_AUTH_METHODS=code,google` went live on the hosted product, and
 * the client still asked `authModes.includes("password+code")` — so on the one
 * deployment with no password door at all, the People pane drew the door whose
 * whole content is a password: *Add a person*, a username for the inviter to
 * choose, and a password the server mints and shows once.
 *
 * A comment is not a guard. This is the guard.
 *
 * ## What it reads, and why that is not the same as reading the answer
 *
 * `SignIn::can_prove_an_address` asks, of each way the door offers:
 *
 * ```rust
 * w.proves_email() && w.completable(there) && !w.only_without_a_password()
 * ```
 *
 * The middle term is a deployment's own state — a relay, a registered client
 * — and `/bootstrap` has already applied it by the time `authModes` reaches
 * this client, so the client cannot and need not ask it. The other two are
 * properties of the **way**, read off its steps, and they are what this file
 * derives from `policy.rs` and holds `canProveAnAddress` to:
 *
 * | | |
 * |---|---|
 * | `proves_email` | some step is `Code` or `Google` |
 * | `only_without_a_password` | some step is `SetPassword` |
 *
 * So the check is not *does the client agree with a list somebody wrote here*
 * — it is *does the client agree with the steps the server declares*. A sixth
 * way added to `Way::EVERY` is a red suite here on the commit that adds it,
 * which is the whole point: the fifth one was not.
 *
 * **And the two rule bodies are pinned as text**, because deriving them here
 * from the same assumption the code makes is the guard that shares a premise
 * with the thing it guards. If `proves_email` stops being *Code or Google*,
 * the pin fails and somebody reads this file rather than it quietly
 * continuing to agree with itself.
 *
 * ## It does not check the third term, and says so
 *
 * `ways_offered` has a last-resort branch that advertises ways nothing can
 * finish, loudly, rather than an empty list. In that state the server answers
 * `can_prove_an_address` false and this client answers true, and the sheet
 * takes the server's refusal at submit. That gap is `canProveAnAddress`'s
 * own documentation's — *the honest fix is a first-class field beside
 * `authModes`* — and is not closed here.
 *
 * **`desktop.yml` watches `crates/ft-server/src/auth/policy.rs`** so this runs
 * on the edit it exists to catch. A check that does not run on the change it
 * is checking is not a check.
 *
 * There is no phone half. `canProveAnAddress` has no caller on the phone —
 * `docs/which-surface.md`: *"Mobile reads and starts work. It writes no access
 * of any kind."* — and the two `signin.ts` files are held whole-file equal by
 * `signin-copy-port.test.ts`, so the phone's copy cannot drift from the desk's
 * on its own.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import type { Bootstrap } from "~/api/generated/model";
import { canProveAnAddress, canSetUpAnAccount } from "~/signin";

const POLICY = new URL("../../../../crates/ft-server/src/auth/policy.rs", import.meta.url);

/** `invite-copy-port.test.ts`'s reader, and its reasoning about CRLF. */
const read = (at: URL) => readFileSync(at, "utf8").replace(/\r\n/g, "\n");

/** Just the field any of this reads. */
const boot = (authModes: string[]) => ({ authModes }) as Bootstrap;

/**
 * Every `Way` the server declares, as the name it is called on the wire and
 * the steps it is made of.
 *
 * Both come from `match self` arms in `impl Way`, which is the one spelling
 * this file understands. `implemented`'s arms are `Way::X => true` and match
 * neither pattern.
 *
 * **A way named here with no steps is dropped, and that state cannot exist
 * in a tree that compiles** — `Way::steps` is a `match self` over a closed
 * enum, so a sixth way with no arm is a Rust compile error rather than a way
 * this parser silently loses. It is worth saying because mutating the Rust
 * as *text* can produce exactly that state, and did: the first version of
 * the sixth-way mutation arm added only the `name` arm and this file stayed
 * green, which looked like a hole and is an artefact of mutating without
 * compiling.
 */
function waysOf(source: string): Map<string, string[]> {
  const steps = new Map<string, string[]>();
  for (const m of source.matchAll(/Way::(\w+) => &\[([^\]]*)\],/g)) {
    steps.set(
      m[1],
      m[2]
        .split(",")
        .map((s) => s.trim().replace(/^Step::/, ""))
        .filter(Boolean),
    );
  }
  const out = new Map<string, string[]>();
  for (const m of source.matchAll(/Way::(\w+) => "([^"]+)",/g)) {
    const made = steps.get(m[1]);
    if (made) out.set(m[2], made);
  }
  return out;
}

describe("which ways prove an address", () => {
  const source = read(POLICY);
  const ways = waysOf(source);

  /**
   * **The control on everything below.** A parser that matched nothing would
   * make every loop here vacuous, which is this repository's defining defect
   * wearing a port test's clothes. The floor is the five ways that exist, so
   * a sixth raises it deliberately rather than slipping under.
   */
  it("reads the server's ways and what each is made of", () => {
    expect(
      [...ways.keys()].sort(),
      "a way was added or removed on the server. Whether it proves an address \
for an account that already has a password is a decision, and this file is \
where the client makes it",
    ).toEqual(["code", "code+password", "google", "password", "password+code"].sort());
    expect(ways.get("password+code")).toEqual(["Password", "Code"]);
    expect(ways.get("code+password")).toEqual(["Code", "SetPassword"]);
    expect(ways.get("google")).toEqual(["Google"]);
  });

  /**
   * **The two rules, as the server writes them.** Derived here, they would be
   * this file agreeing with its own assumption; pinned, a change to either is
   * a red suite and a decision somebody makes on purpose.
   */
  it("still reads the rules this file derives from", () => {
    /* **Both pinned as the whole function body**, not as the expression
       inside it. `policy.rs`'s own suite asserts `proves_email` against a
       second copy of the same `matches!`, so a pin on the expression alone
       is satisfied by the test's copy and survives the implementation being
       changed under it — which is what the first version of this did, found
       by mutating the implementation and watching this stay green. */
    expect(source, "Way::proves_email is no longer Code-or-Google").toContain(
      [
        "    pub fn proves_email(self) -> bool {",
        "        self.steps()",
        "            .iter()",
        "            .any(|s| matches!(s, Step::Code | Step::Google))",
        "    }",
      ].join("\n"),
    );
    expect(source, "Way::only_without_a_password is no longer SetPassword").toContain(
      [
        "    pub fn only_without_a_password(self) -> bool {",
        "        self.steps().contains(&Step::SetPassword)",
        "    }",
      ].join("\n"),
    );
  });

  const proves = (made: string[]) =>
    made.some((s) => s === "Code" || s === "Google") && !made.includes("SetPassword");

  it("answers for each way exactly as the server's rule does", () => {
    for (const [name, made] of ways) {
      expect(canProveAnAddress(boot([name])), `${name} (${made.join(" then ")})`).toBe(proves(made));
    }
  });

  /**
   * **And the other predicate is the other question**, which is the half a
   * repair to this one could flatten by accident. `code+password` proves an
   * address and is still not `canProveAnAddress`: it can only be walked by an
   * account that has never had a password, so a colleague who already has one
   * could not use it to prove theirs. `api::invitations::invite` asks
   * whichever of the two the address in front of it calls for, and the pane
   * draws its control on either.
   */
  it("keeps the first-sign-in question apart from this one", () => {
    for (const [name, made] of ways) {
      expect(canSetUpAnAccount(boot([name])), `${name} (${made.join(" then ")})`).toBe(
        made.includes("SetPassword"),
      );
    }
    expect(canProveAnAddress(boot(["code+password"]))).toBe(false);
    expect(canSetUpAnAccount(boot(["code+password"]))).toBe(true);
  });

  /**
   * **A token is matched whole.** `code` is not `code+password` and not the
   * second step of `password+code`; `signsInWithACode` already carries that
   * argument and this is the same hazard one predicate over. A substring
   * reading would make `code+password` alone answer true above, which is the
   * one answer that would strand a colleague's invitation for ever.
   */
  it("matches a way's name whole, not as a substring", () => {
    expect(canProveAnAddress(boot(["code+password"]))).toBe(false);
    expect(canProveAnAddress(boot(["password"]))).toBe(false);
    /* The two tokens `/bootstrap` adds that are not ways at all. */
    expect(canProveAnAddress(boot(["proxy"]))).toBe(false);
    expect(canProveAnAddress(boot(["open"]))).toBe(false);
    expect(canProveAnAddress(boot([]))).toBe(false);
  });

  /**
   * **The deployment this was found on**, named rather than left implicit:
   * `FIRETOWER_AUTH_METHODS=code,google`, which is what the hosted product
   * stands since 0.92.0 and has no password door in it at all.
   */
  it("answers true for the door the hosted product actually stands", () => {
    expect(canProveAnAddress(boot(["code", "google"]))).toBe(true);
  });
});
