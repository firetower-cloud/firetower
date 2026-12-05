/**
 * Firetower's approval gate for pi.
 *
 * pi has no host-approval protocol of its own: nothing in its RPC layer asks a
 * client whether a tool may run. A host gates tool calls through an extension
 * instead, which is what this is — pi's blocking `tool_call` hook, answered
 * over the `extension_ui_request` / `extension_ui_response` subprotocol by
 * `ft_worker::pi`.
 *
 * **This is a cooperative gate, not a sandbox.** pi ships without one, by its
 * own SECURITY.md, and this runs inside the process it is gating as the same
 * operating-system user. An agent that set out to get past it could: nothing
 * here survives a hostile same-UID process, and keeping it out needs a
 * boundary the operating system draws, which Firetower does not have here.
 * What this does buy is that a tool call reaches a person before it runs.
 *
 * Five rules, and four of them are the difference between a gate and a
 * decoration.
 *
 * 1. **The hook is registered before anything else, and the proof of it
 *    after.** An extension that loads but never registers `tool_call` leaves
 *    execution *permitted* — a hook that throws blocks the call, but no hook
 *    at all means the tool simply runs, and nothing reports it. So the last
 *    thing this does is register a command naming the connection it is gating
 *    for, which the bridge asks pi about and refuses to send a prompt without.
 *    An early return, a logic bug or an exception between the two leaves the
 *    command unregistered, and the session does not start.
 * 2. **No `timeout`.** A dialog carrying one is auto-resolved *agent-side*,
 *    and `confirm` auto-resolves to `false` — so a person who takes four
 *    minutes would be silently denied by pi rather than by Firetower. The
 *    deadline is the host's: it answers `cancelled: true` when it decides
 *    nobody is coming, which also delivers `false`.
 * 3. **The turn's signal is passed in.** Without it a `confirm` outstanding
 *    when the turn is aborted **stays blocked** — verified against v1.8.0 —
 *    so a stopped session would wait on a dialog for ever. With it the
 *    cancellation settles and the tool still does not run.
 * 4. **No state outside the handler.** pi invokes this default export *again*
 *    on a session switch, so anything remembered between calls would be
 *    remembered twice or not at all. The standing "allow always" rules live
 *    on the Firetower side, which is the only side that outlives a switch.
 * 5. **Only boolean `true` is an approval.** A truthy object, a string,
 *    `undefined`, or anything thrown and caught all block. **This is why a
 *    slow approver denies: the person who never answers and the person who
 *    pressed Deny reach the tool as the same `false`.**
 *
 * The title is the routing key. `notify`, `setStatus`, `setWidget`,
 * `setTitle` and `set_editor_text` are fire-and-forget and still arrive as
 * `extension_ui_request` carrying an `id` — so *a UI request arrived* does not
 * mean *an approval was asked*. The host matches on the method, on this title,
 * and on the connection token below; anything else it leaves alone.
 */

/**
 * The connection this is gating for, set by the bridge that launched pi.
 *
 * In the dialog title so an answer written for one bridge process cannot
 * authorise a tool call in the next one, which may well have reused the
 * request id. Absent means nothing is listening, and a gate nobody is behind
 * is worse than no gate at all — so every call blocks.
 */
const TOKEN_VAR = "FIRETOWER_PI_APPROVAL";

/** What the host matches on. Kept verbatim in `ft_core::pi::APPROVAL_TITLE`. */
const TITLE = "firetower:approve";

/**
 * The command whose existence is the proof that the hook above is registered.
 *
 * Registered last and never run. `ft_worker::pi` asks pi for its commands and
 * will not send a prompt unless this one is there, registered by an extension,
 * describing *this* connection — see `ft_core::pi::gate_is_live`.
 */
const READY = "firetower-approve";

/**
 * What the model is told when the answer is no.
 *
 * pi's `confirm` carries one bit back, so the words somebody typed when they
 * denied cannot travel with it — unlike Claude Code, whose tool result carries
 * the reason verbatim. This sentence is the same one
 * `ft_core::turn::permission_result` sends there, and a test holds the two
 * together.
 */
const DENIED = "The person watching this session denied this.";

export default function (pi: any) {
  const token = process.env[TOKEN_VAR];

  // **First.** Everything below this line is about proving this line ran.
  pi.on("tool_call", async (event: any, ctx: any) => {
    try {
      // `json` and `print` modes answer no-ops rather than dialogs. Blocking
      // is the honest outcome: nobody could be asked, so nobody said yes.
      if (!token || !ctx || !ctx.hasUI || !ctx.ui) {
        return { block: true, reason: DENIED };
      }
      const asked = await ctx.ui.confirm(
        `${TITLE}:${token}`,
        JSON.stringify({ tool: event.toolName, input: event.input ?? {} }),
        // Not a timeout. This is the turn's own cancellation, without which a
        // dialog outstanding when the turn is aborted never resolves.
        { signal: ctx.signal },
      );
      if (asked !== true) {
        return { block: true, reason: DENIED };
      }
    } catch {
      return { block: true, reason: DENIED };
    }
  });

  // **Last.** Nothing reaches this if the line above did not run.
  pi.registerCommand(READY, {
    description: token ?? "",
    handler: async () => {},
  });
}
