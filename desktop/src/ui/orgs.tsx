/**
 * Which organisation this browser is looking at, and how it moves.
 *
 * ## The field it reads is `me.current`
 *
 * `/auth/me` carries three organisation-shaped fields and only one of them
 * moves:
 *
 * | field | moves on a switch |
 * |---|---|
 * | `current` | **yes.** The organisation this *session* is looking at |
 * | `organization` | no. The **installation's** |
 * | `bootstrap.serverId` | no. The installation's, again |
 *
 * The chrome is drawn from `current`. The other two name the Firetower rather
 * than the place you are standing in, and a control drawn from one of them
 * changes nothing visible when it is pressed — which is the switcher silently
 * not working, and is the obvious transcription.
 *
 * ## Before `/auth/me` answers, a block and never a guess
 *
 * In a browser that window is on **every page load**, not once per app
 * launch. `/bootstrap` comes back first and carries an organisation name;
 * drawing it would be a wrong name corrected a moment later. So the mark is
 * `--color-settling` until `current` is in hand, and the name is never
 * remembered from the last load.
 *
 * ## A membership that ends while you are looking at it
 *
 * The server answers `current: null` once the membership behind it has gone,
 * and the organisation leaves `organizations`. It answers the same way for a
 * caller a trusted proxy identified, who has no session row to hold one — so
 * `current: null` on its own does not mean anybody was removed from anything.
 *
 * What makes it mean that is having **seen** the organisation first. This
 * module holds the last `current` it was given and reports a revocation only
 * for a transition it watched happen, which is also the only way it could
 * name the organisation that went. A reload loses that, and then nothing is
 * claimed. The honest fix is the server's: an organisation-gone refusal needs
 * a code of its own, which is a separate ticket.
 */
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import { useQueryClient, type QueryClient } from "@tanstack/react-query";
import { useMe, useSwitchOrg } from "~/api/generated/auth/auth";
import type { Membership } from "~/api/generated/model";
import { forgetConversations } from "~/api/conversation";
import { ApiError } from "~/client/http";
import { navigate, usePathname } from "~/shims/next-navigation";
import { DESTINATIONS, destinationAt } from "~/ui/destinations";
import { paneAt } from "~/ui/config/panes";

/** One organisation a person belongs to, and what they are in it. */
export type Org = Membership;

/**
 * What the chrome draws, as one value.
 *
 * Exhaustive on purpose: every state the approved prototype names is one of
 * these, so a state that is not handled is a type error rather than a blank
 * corner of the rail.
 */
export type OrgChrome =
  /**
   * No account, nothing answering yet, or a state nothing is drawn for. No
   * mark, no rule, nothing new.
   *
   * **It used to carry a fourth meaning and that was the defect.** A session
   * with no membership at all landed here, where it is indistinguishable
   * from a Firetower that is not answering — so the screens above could not
   * tell *you are in no organisation* from *this Firetower cannot be
   * reached*, which want opposite surfaces. [`OrgChrome.unplaced`] is that
   * meaning, given a name of its own.
   */
  | { at: "nothing" }
  /**
   * Signed in, and a member of nothing.
   *
   * **What a signup produces**, and what an invitation withdrawn between the
   * code and the password has always produced:
   * `api::auth::choose_first_password` logs *"chose a first password, and
   * belongs to no organisation"* for it.
   *
   * It is **not** [`at: "gone"`](OrgChrome), and the difference is the one
   * this state exists to keep: that one is a membership this page watched
   * end, and it can name what went. This one has nothing to name — there was
   * never anything here — so the surface for it is a door rather than an
   * explanation. `Gate` draws it, which is why no control in the rail has a
   * case for it: with no organisation the rail is not drawn at all.
   */
  | { at: "unplaced" }
  /** `/auth/me` has not answered. A settling block where the mark goes. */
  | { at: "settling" }
  /**
   * Exactly one membership. The mark, and nothing to choose.
   *
   * **It used to be `nothing`**, and in a browser that meant the name of the
   * organisation appeared nowhere on screen at all: `Titlebar.tsx` draws
   * nothing in a browser either, so the rail was the only surface left and it
   * was drawing null. Identity is not a choice — with one organisation the
   * mark says where you are, and with several it also lets you leave.
   */
  | { at: "only"; here: Org }
  /** Two or more, and we know which one you are in. */
  | { at: "here"; here: Org; orgs: Org[] }
  /** The membership behind `current` has gone while this page was open. */
  | { at: "gone"; lost: Org; others: Org[] };

/** What `orgChrome` is answered from. Everything it reads, and nothing else. */
export type OrgRead = {
  /** `/auth/me`'s answer, or null while there has not been one. */
  me: { organizations?: Org[] | null; current?: { id: string; name: string } | null } | null | undefined;
  /** Whether `/auth/me` has answered at all since this page loaded. */
  answered: boolean;
  /** The last organisation `current` named here, if this page saw one. */
  lastSeen: Org | null;
  /** Whether this Firetower is answering at all. */
  reach: "live" | "unreachable";
};

/**
 * The whole decision, as a function of what has been read.
 *
 * Pure and exported because the alternative is a test that drives the control
 * and then asserts the control changed. What has to be true is that **the
 * name on the page follows `current`**, and that is a question about this
 * function and about what the rail renders from it.
 */
export function orgChrome(read: OrgRead): OrgChrome {
  const orgs = read.me?.organizations ?? [];
  const current = read.me?.current ?? null;

  if (!read.answered) {
    /* A Firetower that is not answering has nothing to settle into. A block
       that pulses for ever is a promise of a value that is not coming. */
    return read.reach === "unreachable" ? { at: "nothing" } : { at: "settling" };
  }

  if (current) {
    const here = orgs.find((o) => o.id === current.id);
    /* `current` is resolved from `memberships` on the same request that
       builds `organizations`, so it is always one of them. If that ever
       stops being true, the role on the row would be a guess. */
    if (!here) return { at: "nothing" };
    return orgs.length > 1 ? { at: "here", here, orgs } : { at: "only", here };
  }

  /* No current organisation. Only a transition this page watched can mean a
     membership ended — see the header. */
  if (read.lastSeen && !orgs.some((o) => o.id === read.lastSeen!.id)) {
    return { at: "gone", lost: read.lastSeen, others: orgs };
  }

  /* **Before the catch-all, and after `gone`**, which is the order that
     keeps the invitation screens where they are: somebody whose last
     membership was revoked under them has seen the organisation and is owed
     the surface that names it. Somebody who never had one is owed the door.

     `orgs.length === 0` rather than `!current`, because a caller a trusted
     proxy identified has no session row to hold a current organisation and
     is a member of one all the same. */
  if (orgs.length === 0) return { at: "unplaced" };
  return { at: "nothing" };
}

/**
 * Where a switch lands: the place you are in, at its own address.
 *
 * **A configuration pane is answered by name rather than by its destination.**
 * It used to be the same lookup as everything else — the pane belonged to a
 * rail destination and the destination had an href — and that stopped being
 * true when the rail went down to four: the panes are the Settings page's now
 * and no row in `DESTINATIONS` carries one. Left as it was, every pane would
 * have landed on the Dashboard, so somebody switching organisation from People
 * would arrive somewhere they did not ask for.
 *
 * Answering `paneAt` is a slightly better promise than the one it replaces:
 * you keep the pane you were on rather than the opening pane of whatever
 * owned it. Every pane exists in every organisation, and the two that are
 * conditional are refused by `Configuration.tsx` into a pane that is not — so
 * this cannot land anybody on a screen they may not see.
 */
export function landing(path: string): string {
  if (path.startsWith("/configuration")) return `/configuration/${paneAt(path)}`;
  const at = destinationAt(path);
  return DESTINATIONS.find((d) => d.id === at)?.href ?? "/";
}

/**
 * Arriving in the other organisation.
 *
 * **Everything on screen belongs to the one being left.** Every list, every
 * transcript, every id in an address. A switch that moved the chrome and left
 * the cache warm is the defect this control would otherwise introduce — a new
 * name over the old organisation's rows — and it is worse than no control,
 * which is why the switcher was held back until a request actually resolved
 * from the session.
 *
 * So: the cache goes, the held transcripts go, and the window lands on the
 * **href of the destination it was in**. The destination survives because it
 * is a place rather than a thing; the object in it does not, because
 * `/sessions/abc` is a 404 in the next organisation.
 *
 * A function rather than three lines inside a callback so that what has to be
 * true after a switch can be asserted against a real `QueryClient`.
 */
export function arrived(cache: QueryClient, backendId: string, path: string) {
  cache.clear();
  /* Transcripts are kept outside the `QueryClient` — see `held` in
     `api/conversation.ts` — so clearing one does not clear the other. */
  forgetConversations(backendId);
  navigate(landing(path));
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

/** What the switcher offers and what pressing a row does. */
export type Orgs = {
  chrome: OrgChrome;
  /** The organisation a switch is in flight to, if one is. */
  pending: string | null;
  /** Which row's failure the foot line is about, and what it says. */
  trouble: { kind: "gone"; org: string } | { kind: "unreachable" } | null;
  /** Last known rather than live. The rows dim and cannot be acted on. */
  stale: boolean;
  switchTo: (org: Org) => void;
};

const Ctx = createContext<Orgs | null>(null);

/**
 * Whether this person belongs to more than one organisation.
 *
 * **A module value rather than the context above**, because the one thing
 * outside the context that has to know is the title bar — and `Titlebar` is
 * drawn above `BackendProvider`, so there is no QueryClient over it to read
 * `/auth/me` through and no provider to take this off. `fleet.ts` and
 * `servers.ts` are the precedent for a fact the whole window shares living
 * in a module with watchers.
 *
 * It is only ever written by [`OrgProvider`], from the same `orgChrome` the
 * rail is drawn from, so the bar and the rail cannot disagree.
 */
let several = false;
const watchers = new Set<() => void>();

export function setSeveralOrganisations(next: boolean) {
  if (next === several) return;
  several = next;
  watchers.forEach((w) => w());
}

const subscribe = (w: () => void) => {
  watchers.add(w);
  return () => void watchers.delete(w);
};
const read = () => several;

export function useSeveralOrganisations(): boolean {
  /* The same answer on a static render as on a live one: this is a module
     value, not something read off the DOM. */
  return useSyncExternalStore(subscribe, read, read);
}

/**
 * Holds the switch for everything that can start one.
 *
 * The gear's *Switch organisation* row at the foot of the rail and the
 * surface that replaces the work when a membership ends are two doors to one
 * act, and a switch started at either has to look the same.
 */
export function OrgProvider({
  backendId,
  reach,
  children,
}: {
  backendId: string;
  reach: "live" | "unreachable";
  children: ReactNode;
}) {
  /* **Re-read on focus**, which `backend.tsx` turns off for everything else.
     The organisation a session is looking at can move while this tab is in
     the background — another tab of this browser shares the token — and this
     is the one read where finding out late is the defect. */
  const me = useMe({ query: { refetchOnWindowFocus: true } });
  /* `refetch` rather than the query object: `useMe()` answers a new object
     every render, so depending on it would rebuild `switchTo` — and with it
     the context value — on every one of them. `refetch` is stable. */
  const reread = me.refetch;
  const cache = useQueryClient();
  const path = usePathname();
  /* `mutateAsync` rather than the mutation object, for `refetch`'s reason:
     `useSwitchOrg()` answers a new object every render too. */
  const move = useSwitchOrg().mutateAsync;
  const [pending, setPending] = useState<string | null>(null);
  const [trouble, setTrouble] = useState<Orgs["trouble"]>(null);

  /* A ref rather than state: it is read while deciding what to draw and
     never drawn on its own, so writing it must not cause a render. */
  const lastSeen = useRef<Org | null>(null);
  /* Which organisation this page has settled into. Written by a switch it
     performed itself, so its own move is not read as somebody else's. */
  const actedOn = useRef<string | null>(null);
  const current = me.data?.current ?? null;
  const orgs = useMemo(() => me.data?.organizations ?? [], [me.data]);
  const seen = current ? (orgs.find((o) => o.id === current.id) ?? null) : null;
  if (seen) lastSeen.current = seen;

  /* `lastSeen` is derived from `me.data` and changes only when it does, so
     the two deps are the whole of what this reads. Memoised because the
     value below is built from it, and a new object every render would
     re-render everything drawing an organisation on every render of this. */
  // eslint-disable-next-line react-hooks/exhaustive-deps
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
             another tab having moved us. */
          actedOn.current = org.id;
          arrived(cache, backendId, path);
        })
        .catch((e: unknown) => {
          setPending(null);
          /* **404 can only mean the membership has gone.** Every row offered
             came from this client's own `organizations`, and the server
             answers an organisation you are not in exactly as it answers one
             that does not exist — deliberately, so it cannot be used to
             enumerate. Its message is therefore unusable as copy and is not
             shown; the client says the one thing a refusal can mean here. */
          if (e instanceof ApiError && e.status === 404) {
            setTrouble({ kind: "gone", org: org.name });
            void reread();
            return;
          }
          setTrouble({ kind: "unreachable" });
        });
    },
    [backendId, cache, move, path, pending, reread],
  );

  /* In an effect rather than during the render: writing a module value while
     rendering is the one thing React asks components not to do. */
  useEffect(() => setSeveralOrganisations(chrome.at === "here"), [chrome.at]);

  /* **Another tab switched.** Same path as a local switch and no copy of its
     own: the cache goes, and this window lands on the href of the
     destination it was in. See `movedUnderneath`. */
  useEffect(() => {
    const now = current?.id ?? null;
    if (!now) return;
    if (movedUnderneath(actedOn.current, now)) {
      actedOn.current = now;
      arrived(cache, backendId, path);
      return;
    }
    actedOn.current = now;
  }, [backendId, cache, current?.id, path]);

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

  return <OrgsGiven value={value}>{children}</OrgsGiven>;
}

/**
 * The same context, handed a value outright.
 *
 * [`OrgProvider`] is the only thing that builds one from `/auth/me`; this is
 * what it puts it on. Separate because a state in flight — a switch pending,
 * a refusal under the rows — is a value rather than a sequence of events, and
 * being able to draw one directly is what lets the popover's states be
 * asserted on the markup rather than on the control.
 */
export function OrgsGiven({ value, children }: { value: Orgs; children: ReactNode }) {
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

/**
 * What the chrome reads.
 *
 * Answers `nothing` outside a provider, which is what the screens drawn
 * before a Firetower resolves want: the bootstrap window has no server to
 * ask and should draw no control rather than crash.
 */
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
