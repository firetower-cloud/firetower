/**
 * Making a schedule from the sheet, which is the one route that leaves it on.
 *
 * **Pressing Create is the act of approval**, and that is what the pinned
 * consequence summary above the footer is for: somebody has read what an
 * unattended run may do, what it costs and what happens when it cannot
 * finish, and has agreed to it. Asking them to approve their own schedule
 * seconds later is the same decision twice.
 *
 * ## Why this is two calls and not a flag on one
 *
 * The rule is about the **route**, not about who is asking. `POST
 * /api/v1/schedules` writes an inactive schedule *whoever* calls it — a
 * person, the MCP tool, the API by hand, a copied schedule, a webhook
 * trigger that does not exist yet. Everything defaults inert, and there is
 * exactly one explicit act that turns one on: `POST /{id}/approve`.
 *
 * An `activate: true` on the create body would have been one call, and it
 * would have moved the decision from the route to the caller — anything able
 * to reach the endpoint could ask for an active schedule, and "an agent may
 * propose but may not activate" would then rest on who was asking rather
 * than on which path was taken. A rule written as `if the caller is a person`
 * is one that drifts the first time something new calls it.
 *
 * So the activating path is the one that already existed and is already the
 * one act an agent cannot reach: an HTTP handler, behind a signed-in
 * principal, which `delegate::handle` has no door to. Nothing new is exposed
 * here, which is what keeps an agent's proposal inactive.
 *
 * ## It fails toward off
 *
 * Two statements are not atomic. If the second does not land, what exists is
 * a schedule that is off — visible in the library, one switch away — and the
 * caller is told so. That is the safe direction, and it is the same state an
 * agent's proposal arrives in.
 */
import {
  approveSchedule,
  createSchedule,
  deleteSchedule,
  updateSchedule,
} from "~/api/generated/schedules/schedules";
import type { NewSchedule, Schedule } from "~/api/generated/model";
import { ApiError } from "~/client/http";
import * as COPY from "./copy";

/**
 * What happened, so the sheet can say the true thing either way.
 *
 * `refused` is the third case and belongs to a GitHub cause: the draft was
 * discarded, so the sentence to show is the create sheet's — the one ending
 * `Nothing was created.` — and there is no schedule left to name.
 */
export type Made =
  | { on: true; schedule: Schedule }
  | { on: false; schedule: Schedule; why: string }
  | { on: false; schedule: null; why: string };

export async function createAndTurnOn(req: NewSchedule, watching = false): Promise<Made> {
  /* Inactive, whoever asked. A refusal here — a cadence under the floor, a
     repository that is not theirs, a repository GitHub will not identify — is
     the caller's to report, so it is not caught. Everything refused at that
     point really has created nothing. */
  const schedule = await createSchedule(req);

  try {
    return {
      on: true,
      // The revision just written, which is the one the sheet described.
      schedule: await approveSchedule(schedule.id, { revision: schedule.revision }),
    };
  } catch (e) {
    /* **A GitHub trigger that could not be registered is discarded**, and
       that is what makes the sheet's sentence true.
       
       Prototype section 10 is explicit that "GitHub refused to create the
       hook" and "GitHub created it and never used it" are different states,
       and that the first never produces a trigger at all. Registration is the
       turn-on, which is the only seam, so a `Create and turn on` that gets
       that far has already written a draft — and only this, the client that
       made it, can throw it away. A clock keeps its draft: it is a row in the
       library one switch away, which is the safe direction and the state an
       agent's proposal arrives in anyway.
       
       Best effort. A discard that itself fails leaves a row that is off and
       unapproved, which `Waiting for you` now shows. */
    if (watching) {
      await deleteSchedule(schedule.id).catch(() => {});
      return { on: false, schedule: null, why: refusalOf(e, req) };
    }
    return {
      on: false,
      schedule,
      why:
        e instanceof Error
          ? e.message
          : "it was written down but could not be turned on",
    };
  }
}

/**
 * Which of the create sheet's sentences a refused registration is.
 *
 * **Chosen by code, never by reading the server's prose.** The server answers
 * the trigger page's variant of each — true where a row exists and somebody
 * is looking at it — and the sheet's variants are the same sentences with
 * `Nothing was created.` in them, which only this side can say honestly. A
 * substring match on the server's wording would work until somebody reworded
 * it, which is the mistake `ConnectorNeedsClient` already exists to avoid.
 *
 * Anything unrecognised falls through to what the server said, because that
 * is itself a sentence from the sheet — one sentence too few is better than
 * one that is wrong.
 */
function refusalOf(e: unknown, req: NewSchedule): string {
  const repo = req.github?.repo ?? "";
  if (e instanceof ApiError) {
    switch (e.code) {
      case "ProviderNotConnected":
        return COPY.ERR_SIGNIN;
      case "RepoAccessDenied":
        return COPY.errAdmin(repo);
      case "HookLimitReached":
        return COPY.errHookLimit(repo);
      case "NotFound":
        return COPY.errNoRepo(repo);
      case "ActionFailed":
        return COPY.ERR_NO_GITHUB;
      case "Internal":
        return COPY.ERR_WRITE;
    }
  }
  return e instanceof Error ? e.message : COPY.ERR_WRITE;
}

/**
 * Saving an edit, which is the same two acts in the same order.
 *
 * **An edit un-approves.** `PATCH /schedules/{id}` bumps `revision`, clears
 * `approved_at` and switches the schedule off — anything else would let
 * somebody change what an approved run does without approving the change,
 * which is the whole of what approval is for. So a schedule that was *on*
 * before the edit is approved again at its new revision: the person has just
 * read the consequence summary and pressed Save, which is the same decision
 * pressing Create is.
 *
 * One that was **off** stays off. Editing is not a way to turn something on:
 * a proposal nobody has approved, or a schedule somebody paused, is left as
 * they left it and the switch is still theirs to press.
 */
export async function saveEdits(id: string, req: NewSchedule, wasOn: boolean): Promise<Made> {
  const schedule = await updateSchedule(id, req);
  if (!wasOn) {
    return { on: false, schedule, why: "it was switched off before you edited it" };
  }
  try {
    return {
      on: true,
      // The revision the edit just produced, which is the one on screen.
      schedule: await approveSchedule(id, { revision: schedule.revision }),
    };
  } catch (e) {
    /* **An edit is never discarded**, however the re-registration goes, and
       that is the difference from a create. The row existed before this and
       the change is saved; what failed is the turn-on. Deleting somebody's
       trigger because GitHub would not answer would destroy the thing they
       were editing.

       So the sheet's `Nothing was created.` variants are wrong here and the
       trigger page's are right — which is what the server already answers,
       so this passes it through. The row is off and unapproved, which
       `Waiting for you` shows. */
    return {
      on: false,
      schedule,
      why: e instanceof Error ? e.message : "the change was saved but could not be turned on",
    };
  }
}
