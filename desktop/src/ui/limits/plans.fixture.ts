/**
 * A plan, as the server would send one — **including the two fields the
 * client is forbidden to work out for itself.**
 *
 * `switchable` and `canReportLimits` are computed server-side and read, never
 * derived, by anything under `~/ui/limits`. That leaves a fixture with a job:
 * it has to stand in for the server, which means somebody has to write the
 * derivation *somewhere*. Here, once, labelled as a stand-in — rather than in
 * four test files that would each drift from `limits.rs` on their own
 * schedule, which is the shape of the bug this feature exists to end.
 *
 * Any test that cares about these two passes them explicitly. The defaults
 * are only so that a test about something else does not have to think about
 * them.
 */
import type { Account, Limit } from "~/api/generated/model";
import type { Plan } from "./rules";

/**
 * What the server answers, mirrored.
 *
 * Kimi Code and Cursor Agent go through a reader that emits no limit event
 * and a poll hard-coded to `allowed`, so neither can ever reach `blocked`.
 * Everything else can. `crates/ft-server/src/limits.rs` is the original.
 */
const CAN_REPORT = (kind: string) => kind !== "KimiCode" && kind !== "CursorAgent";

/** Refusing right now — `blocked` or `rejected`, and nothing else. */
const refusing = (limits: Limit[]) =>
  limits.some((l) => l.status === "blocked" || l.status === "rejected");

export function makePlan(
  id: string,
  kind: string,
  limits: Limit[],
  over: Partial<Plan> = {},
): Plan {
  const canReportLimits = over.canReportLimits ?? CAN_REPORT(kind);
  return {
    id,
    name: id,
    kind,
    mode: "Subscription",
    enabled: true,
    state: "connected",
    credentialSet: true,
    isDefault: false,
    revision: 1,
    limits,
    canReportLimits,
    switchable: over.switchable ?? (canReportLimits && !refusing(limits)),
    ...over,
  } as unknown as Account as Plan;
}

/** One window, with whatever a test is about put on top of it. */
export const makeLimit =
  (now: number) =>
  (over: Partial<Limit> & { scope: string }): Limit => ({
    status: "allowed",
    resetsAt: null,
    usedPercent: null,
    observedAt: new Date(now - 4 * 60_000).toISOString(),
    ...over,
  });
