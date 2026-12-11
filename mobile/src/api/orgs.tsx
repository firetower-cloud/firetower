/**
 * Which organisation this phone is looking at, and how it moves.
 *
 * **A port of `desktop/src/ui/orgs.tsx`**, and the reasoning is that file's.
 * The short version, because it is the part that ships broken if it is got
 * wrong: `/auth/me` carries three organisation-shaped fields and only
 * `current` moves on a switch. `organization` and `/bootstrap`'s
 * `installationId` both name the **installation**, which is a different
 * question — so a chip drawn from either changes nothing when the switcher is
 * used.
 *
 * `/bootstrap` answers before `/auth/me` does and carries an organisation
 * name. Drawing it would be a wrong name corrected a moment later, so nothing
 * names an organisation until `current` is in hand.
 *
 * ## Switching is not an access write
 *
 * This client writes no access of any kind, deliberately. Which organisation
 * you are looking at is your own session state rather than a grant, so the
 * phone keeps it.
 */
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useQueryClient, type QueryClient } from "@tanstack/react-query";
import { router } from "expo-router";
import { useMe, useSwitchOrg } from "~/api/generated/auth/auth";
import type { Membership } from "~/api/generated/model";
import { forgetConversations } from "~/api/conversation";
import { currentIdentity } from "~/api/identity";
import { ApiError } from "~/client/http";

export type Org = Membership;

/** What the chrome draws, as one value. See the desktop's `OrgChrome`. */
export type OrgChrome =
  | { at: "nothing" }
  /**
   * Signed in, and a member of nothing. See the desktop's `OrgChrome`.
   *
   * **Its own state here too, even though signing up is web-only.** It used
   * to be `nothing`, which is also what a Firetower that is not answering
   * returns — so the chip drew the *Firetower's* name as though it were an
   * organisation and the five tabs below it each asked a question the server
   * refuses. `OrgGate` draws the door for it now.
   */
  | { at: "unplaced" }
  | { at: "settling" }
  | { at: "here"; here: Org; orgs: Org[] }
  | { at: "gone"; lost: Org; others: Org[] };

export type OrgRead = {
  me: { organizations?: Org[] | null; current?: { id: string; name: string } | null } | null | undefined;
  answered: boolean;
  lastSeen: Org | null;
  reach: "live" | "unreachable";
};

/** The whole decision, as a function of what has been read. Pure, and the
 *  only thing this client has that a test can ask about what it draws. */
export function orgChrome(read: OrgRead): OrgChrome {
  const orgs = read.me?.organizations ?? [];
  const current = read.me?.current ?? null;

  if (!read.answered) {
    return read.reach === "unreachable" ? { at: "nothing" } : { at: "settling" };
  }

  if (current) {
    const here = orgs.find((o) => o.id === current.id);
    if (!here) return { at: "nothing" };
    return orgs.length > 1 ? { at: "here", here, orgs } : { at: "nothing" };
  }

  /* Only a transition this app watched can mean a membership ended: `/auth/me`
     answers `current: null` for a caller a trusted proxy identified too. */
  if (read.lastSeen && !orgs.some((o) => o.id === read.lastSeen!.id)) {
    return { at: "gone", lost: read.lastSeen, others: orgs };
  }
  /* After `gone`, which is the order the desk takes and for its reason:
     somebody whose last membership was revoked under this app is owed the
     surface that names what went. */
  if (orgs.length === 0) return { at: "unplaced" };
  return { at: "nothing" };
}

/**
 * What the header chip says, and what it opens.
 *
 * **Pure, and it is the assertion this client can make.** There is no
 * renderer in `pnpm test` here, so the question *does the chip follow
 * `current`* has to be answerable without one. The chip draws exactly this
 * and nothing else.
 *
 * `firetower` is the Firetower's own name, from the registry row — what the
 * chip has always drawn. It stays when there is one organisation, which is
 * every installation today: the *name* stays where it is on every surface and
 * the *choosing* appears only when there is a choice.
 */
export function chipFace(
  chrome: OrgChrome,
  firetower: string,
): { name: string | null; mark: "monogram" | "initial"; organisations: boolean } {
  if (chrome.at === "settling") return { name: null, mark: "initial", organisations: false };
  /* **No name at all**, where the fall-through below would draw the
     Firetower's. With no membership that is a name for a place this person
     is not in, on the one surface that is supposed to say where they are. */
  if (chrome.at === "unplaced") return { name: null, mark: "initial", organisations: false };
  if (chrome.at === "here") return { name: chrome.here.name, mark: "monogram", organisations: true };
  if (chrome.at === "gone") return { name: chrome.lost.name, mark: "monogram", organisations: true };
  return { name: firetower, mark: "initial", organisations: false };
}

/**
 * The monogram: two letters, from the organisation's name and nothing else.
 *
 * `markOf`, ported from `desktop/src/fleet.ts` unchanged. Two words give
 * their two initials and one word gives its first two letters, and the fleet
 * is never consulted — so a mark can be learned, and connecting a *Nova* does
 * not silently re-letter *Northwind*.
 *
 * **The Firetower rows keep their single letter.** This is the organisation's
 * mark, which is a new thing on this surface; re-lettering the Firetowers
 * would be a change to what somebody with one organisation sees, and the
 * whole design turns on not making one.
 */
export function markOf(org: string): string {
  const words = org.split(/[^\p{L}\p{N}]+/u).filter(Boolean);
  const letters = [...(words.length > 1 ? words[0][0] + words[1][0] : (words[0] ?? ""))];
  if (letters.length === 0) return "?";
  return letters[0].toUpperCase() + (letters[1] ?? "").toLowerCase();
}

/** Arriving in the other organisation. Everything held belongs to the one
 *  being left, so none of it survives. */
export function arrived(cache: QueryClient, who: string) {
  cache.clear();
  forgetConversations(who);
  /* Back to the home tab: whatever was open belonged to the organisation
     being left, and its id is a 404 in the next one. */
  router.replace("/");
}

/**
 * Whether `current` moved **under** this page rather than because of it.
 *
 * `user_sessions.current_org_id` is one row per sign-in, and two tabs of one
 * browser share a token — so a switch in either moves both. That is the
 * honest consequence of the organisation being session state rather than
 * client state, and it is what makes a reload survive; it also means a tab
 * nobody touched can find itself in another organisation.
 *
 * What it must not do is find itself there **quietly**. Every request from
 * that tab already resolves from the moved column, so leaving the chrome
 * naming the old organisation over the new one's rows is exactly the defect
 * the switcher exists to prevent, arriving by the back door.
 *
 * `actedOn` is the organisation this page has settled into, set by a switch
 * it performed itself and by the first `current` it ever read. Null means it
 * has not settled anywhere yet, which is not a move.
 */
export function movedUnderneath(actedOn: string | null, current: string | null): boolean {
  return !!actedOn && !!current && actedOn !== current;
}

export type Orgs = {
  chrome: OrgChrome;
  pending: string | null;
  trouble: { kind: "gone"; org: string } | { kind: "unreachable" } | null;
  stale: boolean;
  switchTo: (org: Org) => void;
};

const Ctx = createContext<Orgs | null>(null);

/**
 * Holds the switch for the chip and the sheet it opens.
 *
 * **Reachability is this read's own.** The desk has a fleet sweep to ask; a
 * phone talks to one Firetower at a time and has nothing equivalent, so what
 * stands in for it is whether `/auth/me` is currently failing. Which is the
 * honest answer for this control: the rows it draws come from that read, so a
 * read that is not succeeding is rows that are last known.
 */
export function OrgProvider({ children }: { children: ReactNode }) {
  const me = useMe();
  /* `refetch` rather than the query object: `useMe()` answers a new object
     every render, so depending on it would rebuild `switchTo` — and with it
     the context value — on every one of them. `refetch` is stable. */
  const reread = me.refetch;
  const cache = useQueryClient();
  /* `mutateAsync` rather than the mutation object, for `refetch`'s reason:
     `useSwitchOrg()` answers a new object every render too. */
  const move = useSwitchOrg().mutateAsync;
  const [pending, setPending] = useState<string | null>(null);
  const [trouble, setTrouble] = useState<Orgs["trouble"]>(null);

  const lastSeen = useRef<Org | null>(null);
  /* Which organisation this app has settled into. Written by a switch it
     performed itself, so its own move is not read as somebody else's. */
  const actedOn = useRef<string | null>(null);
  const current = me.data?.current ?? null;
  const orgs = useMemo(() => me.data?.organizations ?? [], [me.data]);
  const seen = current ? (orgs.find((o) => o.id === current.id) ?? null) : null;
  if (seen) lastSeen.current = seen;

  /* `lastSeen` is derived from `me.data` and changes only when it does, so
     the two deps are the whole of what this reads. Memoised because the
     value below is built from it. */
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const reach: "live" | "unreachable" = me.isError ? "unreachable" : "live";
  const chrome = useMemo(
    () => orgChrome({ me: me.data, answered: !!me.data, lastSeen: lastSeen.current, reach }),
    [me.data, reach],
  );

  const switchTo = useCallback(
    (org: Org) => {
      if (pending) return;
      setPending(org.id);
      setTrouble(null);
      move({ data: { orgId: org.id } })
        .then(() => {
          setPending(null);
          /* Before `arrived`, so the re-read that follows does not look like
             another sign-in having moved us. */
          actedOn.current = org.id;
          arrived(cache, currentIdentity());
        })
        .catch((e: unknown) => {
          setPending(null);
          /* 404 can only mean the membership has gone: every row offered came
             from this client's own `organizations`, and the server answers an
             organisation you are not in exactly as it answers one that does
             not exist. Its message is therefore unusable and is not shown. */
          if (e instanceof ApiError && e.status === 404) {
            setTrouble({ kind: "gone", org: org.name });
            void reread();
            return;
          }
          setTrouble({ kind: "unreachable" });
        });
    },
    [cache, move, pending, reread],
  );

  /* **Another browser on this sign-in switched.** Same path as a local
     switch: what was held belongs to the organisation being left. */
  useEffect(() => {
    const now = current?.id ?? null;
    if (!now) return;
    if (movedUnderneath(actedOn.current, now)) {
      actedOn.current = now;
      arrived(cache, currentIdentity());
      return;
    }
    actedOn.current = now;
  }, [cache, current?.id]);

  const value = useMemo<Orgs>(
    () => ({
      chrome,
      pending,
      trouble,
      stale: reach === "unreachable" || trouble?.kind === "unreachable",
      switchTo,
    }),
    [chrome, pending, trouble, reach, switchTo],
  );

  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useOrgs(): Orgs {
  return (
    useContext(Ctx) ?? {
      chrome: { at: "nothing" },
      pending: null,
      trouble: null,
      stale: false,
      switchTo: () => {},
    }
  );
}
