/**
 * Firetower's approval gate for pi.
 *
 * pi has no host-approval protocol of its own: nothing in its RPC layer asks a
 * client whether a tool may run. A host gates tool calls through an extension
 * instead, which is what this is — pi's blocking `tool_call` hook, answered
 * over the `extension_ui_request` / `extension_ui_response` subprotocol by
 * `ft_worker::pi`.
 *
 * **This is a cooperative gate, not a sandbox.** It runs inside the process it
 * is gating, as the same operating-system user, and an agent running as that
 * user can defeat any same-user mechanism. Keeping one out needs a boundary
 * the operating system draws, which Firetower does not have here. What the
 * gate is for is narrower and worth stating exactly: **Firetower never prompts
 * a model while its own enforcement point might be absent.**
 *
 * That last sentence is the whole reason for the shape below.
 *
 * **This is the only `tool_call` handler, and that is load-bearing.** pi's own
 * contract is that later handlers see earlier handlers' mutations to
 * `event.input`, with no re-validation — so a second handler would rewrite the
 * arguments after somebody approved them, and nothing here could tell. The
 * bridge launches pi with `-ne` so no other extension is loaded; see
 * `ft_worker::pi::run`. Do not assume the input shown below is what executes
 * without that flag in place.
 *
 * 1. **The `tool_call` hook is registered first, and the host is given
 *    something it can watch fire.** An extension that loads but registers no
 *    `tool_call` hook leaves execution *permitted* — a handler that throws
 *    blocks the call, but no handler at all means the tool simply runs, and
 *    nothing reports it. A command registered afterwards would only prove that
 *    *a command was registered*, which is a different fact and is exactly the
 *    one an exception, a reorder, or a `return` added later can break without
 *    saying so. So the proof is a second hook, `user_bash`, which the bridge
 *    triggers over RPC and watches arrive before it will send a prompt.
 * 2. **That second registration is data-dependent on the first, and on the
 *    first happening *in this window*.** `pi.on` returns an unsubscribe
 *    function, and `live` cannot hold one until `pi.on("tool_call", …)` has
 *    returned. Reordering these two statements is a temporal-dead-zone error
 *    that stops pi starting; an exception inside `pi.on` never reaches the
 *    second; a `return` between them leaves the probe unregistered.
 *
 *    `typeof live === "function"` alone would not be enough, and the gap is
 *    exactly where the bug this replaced lived. It proves `pi.on` returned
 *    *somewhere in this process*, not that a hook is registered in the window
 *    running now — so a gate that cached the unsubscribe in module scope, a
 *    reasonable-looking optimisation, would pass the probe after a session
 *    switch with no enforcement hook behind it. [`COUNTED`] closes that, and
 *    closes it as a mechanism rather than a comment.
 * 3. **No `timeout`.** A dialog carrying one is auto-resolved *agent-side*,
 *    and `confirm` auto-resolves to `false` — so a person who takes four
 *    minutes would be silently denied by pi rather than by Firetower. The
 *    deadline is the host's: it answers `cancelled: true` when it decides
 *    nobody is coming, which also delivers `false`.
 * 4. **The turn's signal is passed in.** Without it a `confirm` outstanding
 *    when the turn is aborted **stays blocked** — verified against v1.8.0 —
 *    so a stopped session would wait on a dialog for ever. With it the
 *    cancellation settles and the tool still does not run.
 * 5. **No state that could let a call through.** pi invokes this default
 *    export *again* on a session switch, so anything remembered between calls
 *    is remembered under conditions nothing here controls. The standing
 *    "allow always" rules therefore live on the Firetower side, which is the
 *    only side that outlives a switch and the only side that can safely say
 *    yes.
 *
 *    [`COUNTED`] is the single exception and is not one in spirit: it can only
 *    ever *withhold* the proof, never manufacture it, so the worst a confused
 *    one does is refuse to start a session. That is the only direction state
 *    in this file may fail in, and it is why this rule is written as "no
 *    state that could let a call through" rather than "no state".
 * 6. **Only boolean `true` is an approval.** A truthy object, a string,
 *    `undefined`, or anything thrown and caught all block. **This is why a
 *    slow approver denies: the person who never answers and the person who
 *    pressed Deny reach the tool as the same `false`.**
 *
 * **What the gate does not cover.** It gates the *model's* tool calls, and
 * nothing else. pi's RPC `bash` command runs a shell command **without passing
 * through `tool_call`** — measured against v1.8.0: zero `extension_ui_request`,
 * and the command ran. That is not a hole today for one reason only, and it is
 * the whole of what makes this safe: **the bridge is the only writer to pi's
 * stdin.** Anything that proxies that stdin, or exposes `bash` to anything but
 * `ft_worker::pi`, defeats approvals completely and silently. Whoever builds
 * one should trip over this paragraph first.
 *
 * The title is the routing key. `notify`, `setStatus`, `setWidget`,
 * `setTitle` and `set_editor_text` are fire-and-forget and still arrive as
 * `extension_ui_request` carrying an `id` — so *a UI request arrived* does not
 * mean *an approval was asked*. The host matches on the method, on these
 * titles, and on the connection token below; anything else it leaves alone.
 */

/**
 * The connection this is gating for, set by the bridge that launched pi.
 *
 * In every dialog title, so an answer written for one bridge process cannot
 * authorise a tool call in the next one, which may well have reused the
 * request id. Absent means nothing is listening, and a gate nobody is behind
 * is worse than no gate at all — so every call blocks.
 */
const TOKEN_VAR = "FIRETOWER_PI_APPROVAL";

/** Kept verbatim in `ft_core::pi::APPROVAL_TITLE`. */
const TITLE = "firetower:approve";

/** Kept verbatim in `ft_core::pi::PROBE_TITLE`. */
const PROBE_TITLE = "firetower:probe";

/**
 * The command the bridge sends to make the gate show itself.
 *
 * Never executed: the handler answers with a result, which pi records without
 * running anything. Kept verbatim in `ft_core::pi::PROBE_COMMAND`.
 */
const PROBE_COMMAND = "firetower-gate-probe";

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

/**
 * Unsubscribe functions already counted as proof that a hook was registered.
 *
 * `pi.on` returns a **fresh** function on every call — measured against
 * v1.8.0, including for the same handler registered twice. So an unsubscribe
 * this has seen before came from an earlier window, and a window that
 * produced no new one did not register the hook in it.
 *
 * This is the one thing the gate keeps between invocations, and it is kept
 * deliberately: it can only ever *withhold* the proof, never manufacture it.
 * State that fails towards refusing is the only kind this file may have.
 */
const COUNTED = new WeakSet<object>();

export default function (pi: any) {
  const token = process.env[TOKEN_VAR];

  // **First, and the only thing that actually gates anything.**
  const live = pi.on("tool_call", async (event: any, ctx: any) => {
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

  // **Second, and only if the first returned in this window.** This is what
  // the bridge watches fire. It cannot be registered without `live`, `live`
  // cannot exist without the hook above it, and an unsubscribe already
  // counted belongs to a window that is gone — so a cached one proves
  // nothing and registers nothing.
  if (typeof live === "function" && !COUNTED.has(live) && token) {
    COUNTED.add(live);
    pi.on("user_bash", async (event: any, ctx: any) => {
      // Everything else is somebody else's command. Returning nothing
      // continues to the next handler and then to local execution, which is
      // what an ordinary `!` should do.
      if (!event || event.command !== PROBE_COMMAND) {
        return undefined;
      }
      try {
        await ctx.ui.confirm(`${PROBE_TITLE}:${token}`, "{}", { signal: ctx.signal });
      } catch {
        // The host saw the dialog or it did not. Either way nothing runs.
      }
      // A result rather than a backend: pi records the command as finished
      // and executes nothing.
      return { result: { output: "", exitCode: 0, cancelled: false, truncated: false } };
    });
  }
}
