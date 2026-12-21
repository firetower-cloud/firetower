/**
 * Whether this session is yours, or a colleague's you were let into.
 *
 * **Absence from your own list is not absence from the world**, and that one
 * confusion is behind both of the things this answers. A workspace shared at
 * `writer` runs on its owner's machine and spends its owner's plan; neither is
 * filed where you can see it, so every read that asks "is it in *my* list"
 * gets `no` and reports it as gone or as nothing ticked.
 *
 * So the rule is: a fact about the owner's machine or the owner's plan is a
 * fact this client cannot check, and a check it cannot make must not be
 * reported as a negative answer. `docs/multiplayer.md` is the argument.
 */
import { useMe } from "~/api/generated/auth/auth";
import type { Session } from "~/api/generated/model";

export function useIsMine(session: Session): boolean {
  const me = useMe();
  /* Unknown reads as yours. The alternative silently takes the plan control
     and the machine notice away from everybody for the moment after a reload,
     which is the same defect in the other direction. */
  const who = me.data?.user?.id;
  if (!who) return true;
  return session.owner === who;
}
