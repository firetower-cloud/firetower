/**
 * The foot of the rail: who you are, and the overflow beside you.
 *
 * Two controls in one row, and a menu behind each. The person's row takes the
 * width because it has a name to show; the gear takes a square because its
 * glyph is one everybody already knows.
 *
 * | control | menu | what is in it |
 * |---|---|---|
 * | the person | `nav-account-menu` | Account · Updates · Appearance · Sign out |
 * | the gear | `nav-settings-menu` | Settings · Invite people · Billing · Get the mobile app · the two switches |
 *
 * **The division is *you* against *this organisation*.** Everything in the
 * account menu is true of you and this window — your standing, the build you
 * are running, whether it is light or dark, and the end of the session.
 * Everything in the gear's menu is something you do to the organisation or
 * about where you are. Settings is a place again, so it is a row again; the
 * reason it stopped being one was that its last pane was the Vault, and a
 * word for a category opening one screen about secrets is a mislabelled door.
 * It opens on Repositories now and lists sixteen panes.
 *
 * ## Two marks on the avatar, and exactly two things that may set them
 *
 * | mark | where | means | token |
 * |---|---|---|---|
 * | ember dot | top right | an agent is waiting on you somewhere you are not | `--color-ember` |
 * | `.news` | bottom right | **an available update, and nothing else** | `--color-text` |
 *
 * **Each mark means one thing, and that is the whole constraint.** A dot that
 * can mean several things means nothing: you cannot act on it, so you learn to
 * ignore it. So nothing else may dot this avatar — not a run already going, not
 * a failed update check, not an unread release note. If something new deserves
 * to be seen from here, it gets its own row in the menu and the row says what
 * it is; the marks stay at two. `updatesRow` holds the Updates half of that
 * rule, which is why `dot` there is not the same boolean as "worth knowing".
 *
 * They are drawn apart and in different colours because they are different
 * facts. Ember is reserved for *an agent is waiting on you*, and a newer build
 * is not that.
 *
 * ## Served in a browser, the avatar has one mark and the gear one switch
 *
 * There is one Firetower behind a page a control plane served — it is the
 * origin the page came from — so *Switch Firetower*, the page behind it and
 * the mark beside it are answers to a question that cannot be asked. The
 * ember dot goes with them for the same reason and not a different one:
 * *waiting somewhere you are not* needs an elsewhere, and there is none.
 *
 * **What is left is one mark, and it is `.news`.** A deployment with an
 * upgrade waiting is just as real in a browser, and `Updates` still offers
 * it. What a browser cannot light it with is *this app's own build*, which
 * `update.ts` already settles by never checking outside a shell. See
 * `~/installed-app`.
 *
 * *Switch organisation* is not gated that way and must not become so: a
 * served page has one Firetower and can have any number of memberships in it.
 *
 * `Fleet.tsx`'s headline and its grouping survive here, in the switch list.
 */
import { useState } from "react";
import {
  ChevronLeft,
  ChevronRight,
  CircleFadingArrowUp,
  KeyRound,
  LogOut,
  Monitor,
  Moon,
  Plus,
  Smartphone,
  Sun,
  BookOpen,
  Building2,
  CreditCard,
  Settings,
  UsersRound,
} from "lucide-react";
import { useMutation } from "@tanstack/react-query";
import { Icon, Segmented } from "~/components/ui";
import { useLogout, useMe } from "~/api/generated/auth/auth";
import { dropCache } from "~/backend";
import { useUpdatesRow } from "~/data";
import { useFleet, waitingIn, type Backend } from "~/fleet";
import { forget } from "~/servers";
import { installedApp } from "~/installed-app";
import { navigate } from "~/shims/next-navigation";
import { useTheme, type Theme } from "~/theme";
import { useConfirm } from "~/ui/Confirm";
import { SIGN_OUT, SWITCH_FIRETOWER, SWITCH_ORGANISATION } from "~/ui/org-copy";
import { OrgMenu } from "~/ui/OrgSwitcher";
import { useOrgs } from "~/ui/orgs";
import { mayInvite, mayManageBilling } from "~/ui/config/organisation";
import { FIRST } from "~/ui/config/panes";
import { GetTheMobileApp } from "~/ui/GetTheMobileApp";
import { Pop } from "~/ui/Pop";

/**
 * Which card the gear's menu is showing.
 *
 * `rows` is the menu itself; the other two are the switchers, which are lists
 * rather than rows and open over it. One state rather than two booleans,
 * because *both open at once* is not a thing either of them means.
 */
type Switching = "rows" | "firetower" | "organisation";

export function RailFoot({
  backend,
  waitingElsewhere,
  onSwitch,
  onForgot,
}: {
  backend: Backend;
  waitingElsewhere: boolean;
  /** Which Firetower the window is in. Owned by `App`, because the whole
   *  backend provider is keyed on it. */
  onSwitch: (serverId: string) => void;
  onForgot: () => void;
}) {
  const [who$, setWho] = useState<HTMLElement | null>(null);
  const [cog$, setCog] = useState<HTMLElement | null>(null);
  const [page, setPage] = useState<Switching>("rows");
  /* Here rather than in the menu, because the popover unmounts when the
     dialog takes the pointer and the foot does not. The same reason `page` is
     held here: what the menu opens outlives the menu. */
  const [gettingTheApp, setGettingTheApp] = useState(false);
  const me = useMe();
  const who = me.data?.user?.username ?? backend.user;
  /* One read for both halves of the signal — the mark on this button and the
     row inside the menu have to agree, and two calls could straddle a refetch
     and disagree for a frame. */
  const updates = useUpdatesRow();
  /* An elsewhere to be waited on in needs more than one Firetower, which a
     served page never has. */
  const elsewhere = waitingElsewhere && installedApp();

  const mark = elsewhere ? " · someone is waiting elsewhere" : "";
  return (
    <>
      <div className="rfoot">
        <button
          data-testid="nav-account"
          onClick={(e) => {
            /* **Read before the updater, never inside it.** `currentTarget`
               is nulled when React pools the event, and a `useState`
               updater is re-invoked during render under `StrictMode` — by
               which point it is null, so the anchor stored null and the
               popover never mounted. The first press was swallowed and the
               second worked. `main.tsx` has `StrictMode` ungated, so it
               cost every dev build and every dev-mode demo; a production
               bundle opened on the first press, which is why it did not
               ship. The gear below reads it the same way. */
            const at = e.currentTarget;
            setWho((held) => (held ? null : at));
          }}
          aria-haspopup="menu"
          aria-expanded={!!who$}
          title={`${who} — ${backend.org}${mark}${updates.dot ? ` · ${updates.label}` : ""}`}
          aria-label="You, and which Firetower you are in"
          className="rwho"
        >
          <span className="av">
            {initials(who)}
            {elsewhere && <span className="wait" title="Waiting somewhere you are not" />}
            {/* Bottom right, and never ember: the two marks have to stay
                tellable apart at a glance, because they want different things
                of you. */}
            {updates.dot && <span className="news" title={updates.label} />}
          </span>
          <span className="nm">{who}</span>
        </button>

        <button
          data-testid="nav-settings-button"
          onClick={(e) => {
            /* Captured before the updater — see the note on the person's
               row above. */
            const at = e.currentTarget;
            setPage("rows");
            setCog((held) => (held ? null : at));
          }}
          aria-haspopup="menu"
          aria-expanded={!!cog$}
          title="Settings"
          aria-label="Settings"
          className="rcog"
        >
          <Icon of={Settings} size={16} />
        </button>
      </div>

      {who$ && (
        <Pop anchor={who$} onClose={() => setWho(null)} beside width={252}>
          <Profile backend={backend} who={who} updates={updates} onClose={() => setWho(null)} onForgot={onForgot} />
        </Pop>
      )}

      {cog$ && (
        <Pop anchor={cog$} onClose={() => setCog(null)} beside width={page === "rows" ? 252 : 296}>
          {page === "rows" ? (
            <SettingsMenu
              backend={backend}
              elsewhere={elsewhere}
              onSwitchFiretower={() => setPage("firetower")}
              onSwitchOrganisation={() => setPage("organisation")}
              onGetTheApp={() => {
                setCog(null);
                setGettingTheApp(true);
              }}
              onClose={() => setCog(null)}
            />
          ) : page === "firetower" ? (
            <FiretowerSwitcher backend={backend} onSwitch={onSwitch} onBack={() => setPage("rows")} onClose={() => setCog(null)} />
          ) : (
            <OrganisationPage onBack={() => setPage("rows")} />
          )}
        </Pop>
      )}

      {/* `backend.url` rather than `window.location.origin`: in a browser
          `probe.ts` has already resolved the two to the same thing, and in the
          installed app this is the Firetower the window is on. One read is
          correct in both clients. */}
      {gettingTheApp && <GetTheMobileApp address={backend.url} onClose={() => setGettingTheApp(false)} />}
    </>
  );
}

/**
 * The gear's menu: what you do to this organisation, and where you are.
 *
 * Exported for the tests that render it on both sides of the shell question.
 * It is only drawn inside the popover above, so a static render of `RailFoot`
 * reaches the two buttons and nothing under them.
 *
 * Five rows and no more, which is the owner's list — Settings, Invite people,
 * Billing, Get the mobile app, Switch organisation — plus *Switch Firetower*,
 * which is the same question as the last of them asked about a different
 * object and is the window's alone.
 *
 * **Two of the rows are conditional, and both were conditional before this.**
 * Inviting is an administrator's (`mayInvite`), and Billing is a cloud
 * administrator's (`mayManageBilling`, which is `/auth/me`'s own field).
 * Absent rather than greyed, which is `config/organisation.ts`'s rule one
 * function down: a disabled row invites a support question and an absent one
 * does not.
 *
 * **Neither of them is the Settings menu's business.** A row here is a
 * shortcut to a pane the Settings page lists anyway, so hiding one costs
 * nothing but the shortcut — `Configuration.tsx` is what actually refuses
 * `/configuration/billing`, and it falls back rather than drawing a refusal.
 */
export function SettingsMenu({
  backend,
  elsewhere,
  onSwitchFiretower,
  onSwitchOrganisation,
  onGetTheApp,
  onClose,
}: {
  backend: Backend;
  elsewhere: boolean;
  onSwitchFiretower: () => void;
  onSwitchOrganisation: () => void;
  onGetTheApp: () => void;
  onClose: () => void;
}) {
  const me = useMe();
  const fleet = useFleet();
  const orgs = useOrgs();
  const go = (to: string) => {
    onClose();
    navigate(to);
  };
  /* The same card `OrgControl` used to open from the top of the rail, offered
     only where there is somewhere to go. One membership is every installation
     today, and a press that produces no choice teaches people the control is
     not worth pressing. */
  const several = orgs.chrome.at === "here" ? orgs.chrome.orgs.length : 0;

  return (
    <div data-testid="nav-settings-menu" className="contents">
      {/* **Settings opens on Repositories**, which is the first row of its own
          menu — `panes.ts`'s `FIRST`, read rather than written out, so this
          row and the address bar cannot disagree about where Settings is. */}
      <Item icon={Settings} label="Settings" testid="menu-settings" onPick={() => go(`/configuration/${FIRST}`)} />
      {mayInvite(me.data?.user) && (
        <Item icon={UsersRound} label="Invite people" testid="menu-invite" onPick={() => go("/configuration/people")} />
      )}
      {mayManageBilling(me.data) && (
        <Item icon={CreditCard} label="Billing" testid="menu-billing" onPick={() => go("/configuration/billing")} />
      )}
      {/* **In both clients, ungated, and with no keycap.** Everything
          `installedApp()` hides falls out of one of its two sentences — the
          window, or there being several Firetowers. This falls out of
          neither: it is a fact about a third device, and a browser can do it
          exactly as well as a window can. Better, arguably — the person
          reading a served page is the one who has not got the apps yet.

          **And it never takes a mark**, in any state, for any reason. This
          file's rule is that exactly two things may dot the avatar; a new APK
          is not one of them and must not become one. */}
      <Item icon={Smartphone} label="Get the mobile app" testid="menu-mobile" onPick={onGetTheApp} />
      {/* A product row before a development one, so a dev build and a shipped
          build have the same menu down to the last product row. */}
      {import.meta.env.DEV && <Item icon={BookOpen} label="Style guide" onPick={() => go("/style")} />}

      {(several > 1 || installedApp()) && <Rule />}
      {several > 1 && (
        <Page
          icon={Building2}
          label={SWITCH_ORGANISATION}
          sub={`${several} organisations`}
          testid="menu-switch-org"
          onPick={onSwitchOrganisation}
        />
      )}
      {/* **The door to the Firetower switcher, and the only one.** Gone in a
          browser with the page behind it: `onSwitchFiretower` is the only
          thing that sets that page, so taking this away is what makes it
          unreachable rather than a branch left hanging. */}
      {installedApp() && (
        <Page
          icon={Building2}
          label={SWITCH_FIRETOWER}
          sub={`In ${backend.org} · ${fleet.length} connected`}
          mark={backend.mark}
          reach={backend.reach}
          waiting={elsewhere}
          testid="menu-switch-firetower"
          onPick={onSwitchFiretower}
        />
      )}
    </div>
  );
}

/** `OrgMenu`, with the way back the gear's second page needs. */
function OrganisationPage({ onBack }: { onBack: () => void }) {
  const { chrome } = useOrgs();
  if (chrome.at !== "here") return null;
  return (
    <>
      <button onClick={onBack} className="mrow" data-testid="menu-switch-org-back">
        <span className="shrink-0 text-mute">
          <Icon of={ChevronLeft} size={14} />
        </span>
        <span className="min-w-0 flex-1 truncate text-mute">{SWITCH_ORGANISATION}</span>
      </button>
      <OrgMenu here={chrome.here} orgs={chrome.orgs} />
    </>
  );
}

/**
 * Initials from a username.
 *
 * One letter where there is only one word, two where the name says so —
 * `kevin` is "K" and `kevin.piacentini` is "KP". Never more: this is a 30px
 * circle and a third letter is the point at which it stops being read and
 * starts being decoded.
 */
export function initials(username: string): string {
  const parts = username.split(/[^\p{L}\p{N}]+/u).filter(Boolean);
  if (parts.length === 0) return "?";
  if (parts.length === 1) return parts[0].slice(0, 1).toUpperCase();
  return (parts[0][0] + parts[1][0]).toUpperCase();
}

/**
 * The person's menu: you, this build, and how the window looks.
 *
 * Four things, and `Account, Updates, Appearance and Sign out` is the whole
 * list. None of them is in the owner's five for the gear, and none of them is
 * about the organisation — which is exactly why they are here rather than
 * there.
 *
 * **Sign out stays, under a rule of its own.** It is the one row in either
 * menu that ends something, and dropping it in a reshuffle would be a
 * regression nobody asked for.
 *
 * Exported for `installed-only.test.tsx`, which renders it on both sides of
 * the shell question. It is only drawn inside the popover above, so a static
 * render of `RailFoot` reaches the two buttons and nothing under them.
 */
export function Profile({
  backend,
  who,
  updates,
  onClose,
  onForgot,
}: {
  backend: Backend;
  who: string;
  /** What the avatar's `.news` mark is about, in words. */
  updates: { label: string; dot: boolean };
  onClose: () => void;
  onForgot: () => void;
}) {
  const me = useMe();
  const confirm = useConfirm();
  const logout = useLogout();
  const fleet = useFleet();
  const [choice, resolved, setChoice] = useTheme();

  const leave = useMutation({
    mutationFn: async () => {
      await logout.mutateAsync(undefined as never).catch(() => {});
      forget(backend.id);
      dropCache(backend.id);
    },
    onSuccess: onForgot,
  });

  const go = (to: string) => {
    onClose();
    navigate(to);
  };

  return (
    <div data-testid="nav-account-menu" className="contents">
      <div className="px-2.5 pt-2 pb-1.5">
        <p className="truncate text-ui text-bone">{who}</p>
        <p className="truncate text-meta text-mute">{me.data?.user?.email ?? backend.url.replace(/^https?:\/\//, "")}</p>
      </div>
      <Rule />

      {/* **The Firetower switcher is not in this menu any more.** It was the
          row above Account, and it is a row in the gear's menu now beside
          *Switch organisation* — the two are the same question asked about
          two objects, and reading them together is the whole of why they
          were put side by side. Nothing about its gate changed: it is the
          window's, because a served page has one Firetower. */}
      <Item icon={KeyRound} label="Account" testid="menu-account" onPick={() => go("/account")} />
      {/* **There is no Settings row, and there is no ⌘, to advertise.** This
          one said *Settings* and opened the Vault — the last pane Settings
          had, after People, Teams, Directories and the deployment pane each
          left for somewhere they belonged. A row named for a category that
          opens one screen about secrets is a mislabelled door, and it cost
          somebody looking for a moved control the trip to find that out. The
          Vault is a pane of the Organisation destination now, listed by
          `config/organisation.ts`'s `settingsFor` and reached from the Settings menu like the
          four that went before it. */}
      {/* The row says which version; the mark on the avatar only says there is
          one. Neither is enough alone — a number nobody can see until they
          open a menu is not a signal, and a dot you cannot act on is noise. */}
      <Item icon={CircleFadingArrowUp} label={updates.label} testid="menu-updates" onPick={() => go("/updates")} />
      <Rule />
      {/* Appearance. Three choices rather than the two the artifact draws:
          **System is the default**, and it is the one that cannot be inferred
          from the other two — a window still in light at midnight is the bug
          a light theme ships with if nobody offers it.

          **One row, and icons rather than words.** It used to be two lines
          because all three wanted a word, and that read as a form in the
          middle of a menu; the user asked for something lighter. A monitor,
          a sun and a moon is the switch most apps already use, so the
          glyphs carry it, and the words are still each segment's name and
          tooltip. System keeps its place and its explanation on hover. */}
      <div className="flex items-center gap-2.5 px-2.5 py-1.5">
        <span className="shrink-0 text-mute">
          <Icon of={resolved === "light" ? Sun : Moon} size={16} />
        </span>
        <span className="min-w-0 flex-1 truncate">Appearance</span>
        {/* `Segmented`, not a third copy of it. This was a hand-rolled
            `.track` beside the component that exists for it, which is why it
            drifted far enough for somebody to notice. */}
        <Segmented
          label="Appearance"
          value={choice}
          onChange={setChoice}
          options={[
            ["system", "System", `System — follows the Mac, ${resolved} right now`, Monitor],
            ["light", "Light", undefined, Sun],
            ["dark", "Dark", undefined, Moon],
          ] as const}
        />
      </div>

      <Rule />
      {/* **It names no organisation any more.** With three memberships,
          *Sign out of Acme* is wrong twice over: what ends is a session on a
          Firetower, not a membership, and the organisation it named is the
          one you signed in to rather than the one you are in. The Firetower
          is what this act is about, and the confirmation is where it is
          said. */}
      <Item
        icon={LogOut}
        label={SIGN_OUT}
        testid="menu-sign-out"
        tone="danger"
        onPick={() =>
          void confirm({
            title: "Sign out of this Firetower?",
            body: "This sign-in is revoked on the server. The sessions carry on; you can sign in again with your password.",
            action: "Sign out",
            tone: "danger",
          }).then((ok) => ok && leave.mutate())
        }
      />
    </div>
  );
}

/**
 * Every connected Firetower, with what is true of it.
 *
 * **Unreachable is dimmed and dashed, never red.** Red is brick and means
 * something failed; a Firetower behind a VPN that is off has not failed, and
 * the memo expects that to be the common case. Its row stays, with what was
 * last known on it — a list that empties itself reads as work being lost.
 */
export function FiretowerSwitcher({
  backend,
  onSwitch,
  onBack,
  onClose,
}: {
  /** Null from the title bar before a Firetower has resolved. */
  backend: Backend | null;
  onSwitch: (serverId: string) => void;
  /** Absent when this is the whole menu rather than its second page. */
  onBack?: () => void;
  onClose: () => void;
}) {
  const fleet = useFleet();

  return (
    <>
      {onBack && (
        <>
          <button onClick={onBack} className="mrow text-dim">
            <span className="shrink-0">
              <Icon of={ChevronLeft} size={14} />
            </span>
            <span className="min-w-0 flex-1 truncate">Switch Firetower</span>
          </button>
          <Rule />
        </>
      )}

      {fleet.map(({ backend: b, sessions }) => {
        const dark = b.reach === "unreachable";
        const waiting = waitingIn(sessions);
        const working = sessions.filter((s) => s.status === "Working" || s.status === "Starting").length;
        return (
          <button
            key={b.id}
            onClick={() => {
              onClose();
              onSwitch(b.id);
            }}
            className={`mrow items-start py-2 ${dark ? "stale" : ""}`}
          >
            <span className="server-mark mt-px grid h-[26px] w-[26px] shrink-0 place-items-center text-micro" data-reach={b.reach}>
              {b.mark}
            </span>
            <span className="min-w-0 flex-1">
              <span className="block truncate text-bone">
                {b.org}
                {b.id === backend?.id && <span className="text-mute"> — you are here</span>}
              </span>
              <span className="block truncate text-meta text-mute">
                {dark ? (working > 0 ? `can’t reach it — ${working} running, last known` : "can’t reach it — last known") : b.user}
              </span>
            </span>
            {dark ? null : waiting > 0 ? (
              <span className="mt-1 flex shrink-0 items-center gap-1.5">
                <span className="h-2 w-2 rounded-full bg-ember" />
                <span className="text-meta text-text">{waiting}</span>
              </span>
            ) : (
              <span className="mt-1 shrink-0 text-meta whitespace-nowrap text-mute">{working} working</span>
            )}
          </button>
        );
      })}

      <Rule />
      <button
        onClick={() => {
          onClose();
          navigate("/connect");
        }}
        className="mrow"
      >
        <span className="shrink-0 text-mute">
          <Icon of={Plus} size={16} />
        </span>
        <span className="min-w-0 flex-1">
          <span className="block truncate text-bone">Connect a Firetower…</span>
          <span className="block truncate text-meta text-mute">An address, and the account you have there.</span>
        </span>
      </button>
    </>
  );
}

function Rule() {
  return <div className="mx-2.5 my-1.5 h-px bg-line" />;
}

/**
 * A row that opens another card over this one, rather than navigating.
 *
 * The chevron is the whole of what tells it from an `Item`: one goes
 * somewhere and the other goes deeper. The optional mark and ember dot are
 * the Firetower switcher's — which Firetower you are on, and whether somebody
 * is waiting on one you are not.
 */
function Page({
  icon,
  label,
  sub,
  mark,
  reach,
  waiting,
  testid,
  onPick,
}: {
  icon: typeof KeyRound;
  label: string;
  sub: string;
  mark?: string;
  reach?: Backend["reach"];
  waiting?: boolean;
  testid: string;
  onPick: () => void;
}) {
  return (
    <button onClick={onPick} data-testid={testid} className="mrow">
      {mark ? (
        <span className="server-mark grid h-6 w-6 shrink-0 place-items-center text-micro" data-reach={reach}>
          {mark}
        </span>
      ) : (
        <span className="shrink-0 text-mute">
          <Icon of={icon} size={16} />
        </span>
      )}
      <span className="min-w-0 flex-1">
        <span className="block truncate text-bone">{label}</span>
        <span className="block truncate text-meta text-mute">{sub}</span>
      </span>
      {waiting && <span className="h-2 w-2 shrink-0 rounded-full bg-ember" title="Waiting somewhere you are not" />}
      <span className="shrink-0 text-mute">
        <Icon of={ChevronRight} size={14} />
      </span>
    </button>
  );
}

function Item({
  icon,
  label,
  hint,
  tone,
  testid,
  onPick,
}: {
  icon: typeof KeyRound;
  label: string;
  /** A keycap at the end of the row. **Nothing passes one today** — the
   *  Settings row carried the only `⌘,` in this menu and both have gone — and
   *  it is kept rather than deleted because two tests are about its absence:
   *  `get-the-mobile-app.test.tsx` asserts that row draws no `text-micro`, and
   *  `installed-only.test.tsx` that a browser render advertises no key. Take
   *  this away and both pass for the wrong reason. */
  hint?: string;
  tone?: "danger";
  /** For a row a design contract names by id. */
  testid?: string;
  onPick: () => void;
}) {
  return (
    <button onClick={onPick} data-testid={testid} className={`mrow ${tone === "danger" ? "text-brick" : ""}`}>
      <span className={`shrink-0 ${tone === "danger" ? "text-brick" : "text-mute"}`}>
        <Icon of={icon} size={16} />
      </span>
      <span className="min-w-0 flex-1 truncate">{label}</span>
      {hint && <span className="shrink-0 text-micro text-mute">{hint}</span>}
    </button>
  );
}
