/**
 * Connecting the chosen agent, which is **one account and never two**.
 *
 * ## The defect this is a module because of
 *
 * The step used to create an account here unconditionally. On the
 * device-code path that was the *second* one: `Flow`'s effect had already
 * created an account, asked for a device code against it and recorded it,
 * and this then made another with `secret: null` — never signed in, never
 * issued a code — made **that** one the default, and put **that** id in
 * `answers.accountId`, which is what `finish` starts the first session
 * under.
 *
 * So somebody who paid, approved a Codex code in their browser and reached
 * *Your Firetower is up* landed on a default account holding no
 * credential, with the one holding theirs orphaned beside it.
 *
 * **One account is what the product's own screen does.**
 * `config/ConnectAccount.tsx` creates a row once, retries the login
 * against `made.id` and makes `made.id` the default; it never creates a
 * second and nothing anywhere records a reason to. `Flow`'s own paragraph
 * said *make the named account, then attach the credential, then make it
 * the default* — singular — and the code underneath it did not.
 *
 * ## Why it is a module rather than a closure in `Flow`
 *
 * `finish.ts`'s reason exactly, and this is the second time it has been
 * the right one. The sequence is two network calls inside a component, so
 * the only thing a test could hold was `Flow.tsx`'s source text — and a
 * commented-out line still contains `createAccount.mutateAsync`. The
 * mutations are passed in, as `purchase.ts` and `finish.ts` take them, so
 * the order and the count can be executed by a test rather than described
 * to one.
 */

/** What this needs to know about the agent, which is three fields. */
export type ConnectingAgent = {
  kind: string;
  label: string;
  /** The server's answer, never a comparison against the name. */
  signsInWithACode: boolean;
};

/** What a created account answers with, narrowed to what is read. */
type MadeAccount = { id: string };

/**
 * Make the chosen agent's account the default, creating one only if there
 * is not one already.
 *
 * Answers with the account the flow should carry forward, or `null` when
 * there is nothing to connect.
 *
 * **The code path never creates.** `canConnect` requires a device code,
 * and a code exists only because the effect made an account and signed it
 * in — so an absent id there is unreachable, and the one thing that must
 * not happen in response is creating a replacement, which is the defect
 * above. It answers `null` and writes nothing.
 *
 * **The token path always creates**, because nothing has run before it:
 * the token in hand *is* the credential and goes on the row.
 */
export async function connectAgent({
  agent,
  signedInAccountId,
  token,
  createAccount,
  updateAccount,
}: {
  agent: ConnectingAgent;
  /** The account the device code was issued against, where there was one. */
  signedInAccountId: string;
  /** What was pasted, on the path that pastes something. */
  token: string;
  createAccount: (args: {
    data: { kind: string; name: string; mode: string; secret: string | null };
  }) => Promise<MadeAccount>;
  updateAccount: (args: { id: string; data: { isDefault: boolean } }) => Promise<unknown>;
}): Promise<string | null> {
  if (agent.signsInWithACode) {
    if (!signedInAccountId) return null;
    await updateAccount({ id: signedInAccountId, data: { isDefault: true } });
    return signedInAccountId;
  }
  const made = await createAccount({
    data: {
      kind: agent.kind,
      name: agent.label,
      mode: "Subscription",
      secret: token.trim(),
    },
  });
  await updateAccount({ id: made.id, data: { isDefault: true } });
  return made.id;
}
