/**
 * Connecting the chosen agent: one account, and the default is the one
 * holding the credential.
 *
 * **The defect this exists for was found by driving, not by reading.** The
 * device-code path created two accounts — the effect made one and signed
 * it in, then **Connect** made a second with `secret: null` and made
 * *that* the default and the id the first session starts under. A customer
 * who paid, approved their Codex code in a browser and reached *Your
 * Firetower is up* was running under an account that had never been signed
 * in.
 *
 * Every test here **executes the real sequence** against recording fakes,
 * which is the whole point of the module: the two mutations are passed in,
 * so a test can count them. The suite has no DOM and the previous version
 * of this lived in a component, where the only thing an assertion could
 * hold was its source text.
 */
import { describe, expect, it } from "vitest";
import { connectAgent, type ConnectingAgent } from "~/ui/onboarding/connect-agent";

const CODEX: ConnectingAgent = { kind: "Codex", label: "Codex", signsInWithACode: true };
const CLAUDE: ConnectingAgent = {
  kind: "ClaudeCode",
  label: "Claude Code",
  signsInWithACode: false,
};

/**
 * The two mutations, recording what they were called with.
 *
 * `created` carries the secret each row was made with, because *how many
 * accounts* and *which one holds the credential* are the two questions
 * here and a count alone answers only the first.
 */
function spies() {
  const created: { kind: string; name: string; secret: string | null }[] = [];
  const defaulted: string[] = [];
  let next = 0;
  return {
    created,
    defaulted,
    createAccount: async ({ data }: { data: { kind: string; name: string; secret: string | null } }) => {
      created.push({ kind: data.kind, name: data.name, secret: data.secret });
      return { id: `made_${++next}` };
    },
    updateAccount: async ({ id, data }: { id: string; data: { isDefault: boolean } }) => {
      if (data.isDefault) defaulted.push(id);
      return undefined;
    },
  };
}

describe("an agent that signs in with a code", () => {
  /**
   * **The reported defect, as the three facts it broke.**
   *
   * No second account; the default is the one the code was issued
   * against; and that is the id the flow carries on with — which is what
   * `finish` starts the session under.
   */
  it("connects the account the code was issued against, and makes no other", async () => {
    const s = spies();
    const id = await connectAgent({
      agent: CODEX,
      signedInAccountId: "acct_signed_in",
      token: "",
      createAccount: s.createAccount,
      updateAccount: s.updateAccount,
    });

    expect(s.created).toEqual([]);
    expect(s.defaulted).toEqual(["acct_signed_in"]);
    expect(id).toBe("acct_signed_in");
  });

  /**
   * **It never creates a replacement when there is no account.**
   *
   * Unreachable through the interface — `canConnect` wants a device code,
   * and a code exists only because an account was made and signed in —
   * but it is the exact shape of the defect, so it is pinned. Creating
   * one here is what put a credential-less row in front of a paying
   * customer.
   */
  it("writes nothing at all rather than making one to default", async () => {
    const s = spies();
    const id = await connectAgent({
      agent: CODEX,
      signedInAccountId: "",
      token: "",
      createAccount: s.createAccount,
      updateAccount: s.updateAccount,
    });

    expect(id).toBeNull();
    expect(s.created).toEqual([]);
    expect(s.defaulted).toEqual([]);
  });

  /**
   * **A token typed into the other half is never attached to it.**
   *
   * The field belongs to the token agent. If somebody typed into it, then
   * switched, a sequence that passed the token along would put a stray
   * string on an account signed in by code.
   */
  it("ignores anything left in the token field", async () => {
    const s = spies();
    await connectAgent({
      agent: CODEX,
      signedInAccountId: "acct_signed_in",
      token: "sk-ant-left-over",
      createAccount: s.createAccount,
      updateAccount: s.updateAccount,
    });
    expect(s.created).toEqual([]);
  });
});

describe("an agent that takes a pasted token", () => {
  /**
   * **This path has no account yet and must make one** — the control, so
   * that *never creates* above is about the code path rather than about a
   * function that creates nothing ever.
   */
  it("makes exactly one account, carrying the token, and defaults it", async () => {
    const s = spies();
    const id = await connectAgent({
      agent: CLAUDE,
      signedInAccountId: "",
      token: "  sk-ant-abc123  ",
      createAccount: s.createAccount,
      updateAccount: s.updateAccount,
    });

    expect(s.created).toEqual([
      { kind: "ClaudeCode", name: "Claude Code", secret: "sk-ant-abc123" },
    ]);
    expect(s.defaulted).toEqual(["made_1"]);
    expect(id).toBe("made_1");
  });

  /**
   * **The account it made is the account it defaults**, which is the other
   * half of the defect: a sequence that created one row and defaulted a
   * different one is exactly what shipped.
   */
  it("defaults the row it just made and no other", async () => {
    const s = spies();
    const id = await connectAgent({
      agent: CLAUDE,
      signedInAccountId: "acct_someone_elses",
      token: "sk-ant-abc123",
      createAccount: s.createAccount,
      updateAccount: s.updateAccount,
    });
    expect(s.defaulted).toEqual([id]);
    expect(id).toBe("made_1");
  });

  /** A refusal is thrown on rather than swallowed: the step shows it. */
  it("lets a refusal out", async () => {
    await expect(
      connectAgent({
        agent: CLAUDE,
        signedInAccountId: "",
        token: "nope",
        createAccount: async () => {
          throw new Error("That token was not accepted.");
        },
        updateAccount: async () => undefined,
      }),
    ).rejects.toThrow("That token was not accepted.");
  });
});
