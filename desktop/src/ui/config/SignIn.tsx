/**
 * How people prove who they are on this Firetower.
 *
 * **All policy, no plumbing.** `docs/cloud-auth/architecture.md` splits
 * configuration in two: plumbing is what wires this container to the outside
 * world and is the operator's; policy is what this organisation requires of
 * its people and is the administrator's. This pane is the second half, which
 * is why it is present on **both** deployment shapes — a hosted tenant does
 * not operate their container and does own their sign-in policy. That split is
 * what `organisation.ts`'s third tier exists to express.
 *
 * ## A row is a sequence, not a method
 *
 * The single most important thing about this screen. **`password+code` is one
 * way in with two steps** — a password, then an eight-digit code emailed to
 * the address on the account — and it is not "password or code". So the
 * password row carries a three-value choice over *what follows a password*
 * rather than an on-and-off switch, and there is no separate *Emailed code*
 * row: drawing one would say a code is an independent way in, which on
 * neither deployment shape is true. Nothing here signs anybody in with a code
 * alone.
 *
 * The server models it the same way and refuses anything else: `Way` is an
 * enum of whole sequences, `password+code` is one token in the column and one
 * token in `/bootstrap`, and `Step::Code` is never the first step of anything.
 * This file reads that answer rather than reconstructing it.
 *
 * ## Three drawings, and all three are the same component over different data
 *
 * The approved prototype draws this pane three times — a self-hoster's, a
 * self-hoster whose operator set a floor, and a hosted tenant's. **They are
 * not three branches.** What changes is the effective policy and the
 * allowlist, both of which arrive from `GET /auth/policy`, and every
 * difference on screen is computed from them:
 *
 * | Drawn | When |
 * |---|---|
 * | `pane-signin-self` | self-hosted, no allowlist |
 * | `pane-signin-floor` | self-hosted, the operator named an allowlist |
 * | `pane-signin-hosted` | somebody else operates this container |
 *
 * Deriving it is not tidiness. A pane that worked out its own notion of what
 * is permitted is the defect `organisation.ts` opens by describing — *"a rule
 * written at the point a control is drawn is a rule nobody can test and nobody
 * can find again"* — and it would drift from the handler, which is the only
 * thing that actually enforces any of this.
 *
 * ## What is absent, and what is merely quiet
 *
 * **Options the allowlist forbids are absent, not greyed.** The convention is
 * argued at `organisation.ts`: *a disabled pane invites a support question; an
 * absent one does not.* So on a deployment that will not take a password on
 * its own, *Alone* is not in the menu at all.
 *
 * **Password is demoted, not warned about.** Where it is permitted on its own
 * there is one quiet line of guidance under the list and nothing else: no
 * glyph, no amber, no brick. Nothing on this pane has failed. The sentence
 * says what changed about the world rather than what is wrong with the
 * setting — it was safe behind a VPN, and it is the weakest sequence on the
 * list once an instance is reachable from anywhere. An administrator who
 * reads it and keeps password has made a decision rather than missed a
 * warning.
 *
 * ## Two sections the prototype draws and this does not
 *
 * **Who may join by Google** and **Sessions**, both deliberately held back,
 * both with their column already in `auth_policy` so neither needs a
 * migration when it arrives.
 *
 * The domain list governs who gets an account by signing in with Google,
 * which is the next slice's — there is no Google to sign in with yet, and a
 * list that decides nothing is a control that lies about what it does.
 * Session lifetime needs the sliding expiry in `accounts::session_user`
 * decided as well as the lifetime at `open_session`; honouring one and not the
 * other would give a shortened session that slid back out to thirty days on
 * its first request, which is worse than not offering the control.
 *
 * ## Why `.lvl` and not a switch
 *
 * This pane is a list of things that are on or off, which is the shape a
 * design system usually answers with a switch. **This one has no switch** —
 * it has two Buttons (Telemetry), a Segmented control, or a bare checkbox, and
 * none of the three works at row scale. `.lvl` is what People's role row and
 * Directories' level row already use for a per-row choice, and the pill says
 * the state in a word. Adding a switch later is a one-class change to these
 * rows.
 */
import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { Check, ChevronDown, Lock } from "lucide-react";
import { Badge, GoogleMark, Icon, MicrosoftMark } from "~/components/ui";
import {
  getSignInPolicyQueryKey,
  useChangeSignInPolicy,
  useSignInPolicy,
} from "~/api/generated/auth/auth";
import { getBootstrapQueryKey, useBootstrap } from "~/api/generated/meta/meta";
import { Way, type ChangeSignInPolicy, type SignInPolicy } from "~/api/generated/model";
import { trouble, why } from "~/data";
import { Group, Row, Section, WhereTo } from "~/ui/config/bits";
import { Pop } from "~/ui/Pop";
import { deploymentMode } from "~/ui/config/organisation";

/* ── Copy ─────────────────────────────────────────────────────────────────

   Every customer-facing string on this pane, in one block, lifted verbatim
   from the approved prototype's copy table. Together rather than spread
   through the rows below so they can be read and replaced as a set, which is
   also how a QA pass compares them character by character. */

const SAYS = {
  title: "Sign-in",
  note: "How people prove who they are on this Firetower.",
  waysIn: "Ways in",
  waysInNote:
    "Each row is a sequence, not a method. The password row says what follows it, so password, then a code is one way in rather than two. A sequence nobody may use is absent from the sign-in screen, not greyed out on it.",
  password: "Password",
  passwordAlone: "A username and a password, kept here.",
  passwordThenCode: "Then an eight-digit code, emailed to the address on the account.",
  google: "Google",
  googleSays: "One step. No code after it.",
  microsoft: "Microsoft",
  microsoftSays: "Drawn, and not in v1. Google is the provider that ships.",
  /* The three states of the password row, and the two of a provider's. Said
     in a word, because the pill is the control as well as the state. */
  alone: "Alone",
  thenACode: "Then a code",
  notPermitted: "Not permitted",
  permitted: "Permitted",
  floorTag: "Not on its own",
  secondSlice: "Second slice",
  notInV1: "Not in v1",
  guidance:
    "Password alone was safe when a VPN was the real boundary. On a Firetower anyone can reach it is the weakest sequence here — adding a code proves the address as well as the person.",
  floorHead: "This deployment will not accept a password on its own.",
  floorBody:
    "It has to be followed by a code, or replaced by Google. Set in the environment, and changed where it is set.",
  hosted:
    "Firetower Cloud always asks for a code after a password. A password reset changes the password only — the next sign-in still takes a code.",
} as const;

/* ── The rules, as functions over the policy ───────────────────────────── */

/** What the password row currently is. */
type PasswordState = "alone" | "then-a-code" | "not-permitted";

/**
 * Which of the three the password row says.
 *
 * **`alone` wins when both are permitted**, which is a state the API can hold
 * and this menu cannot produce. It is the honest label for it: if a password
 * on its own is accepted, then a password on its own gets you in, and that is
 * the fact somebody reading this row needs. The specification anticipates the
 * server holding combinations the pane cannot set — the door is tested against
 * every one of them.
 */
export function passwordState(ways: Way[]): PasswordState {
  if (ways.includes(Way.password)) return "alone";
  if (ways.includes(Way["password+code"])) return "then-a-code";
  return "not-permitted";
}

/**
 * What the password row sends when somebody picks one of the three.
 *
 * **It names the two password sequences and nothing else**, which is the
 * property that matters rather than the values. This pane is shown the
 * *effective* policy — already narrowed by the operator's allowlist — so a
 * write built from what is on screen would send the allowlist back as the
 * administrator's own choice. QA reproduced that: toggling Google on a
 * narrowed deployment deleted `password` from storage, invisibly, until the
 * variable left the container.
 *
 * The wire type has no field for a whole set any more, so this cannot be
 * written the dangerous way. What is left for a function to get wrong is
 * naming a way the row does not own, and that is what the tests pin.
 */
export function changeForPassword(picked: PasswordState): ChangeSignInPolicy {
  const alone = Way.password;
  const thenCode = Way["password+code"];
  switch (picked) {
    case "alone":
      return { permit: [alone], forbid: [thenCode] };
    case "then-a-code":
      return { permit: [thenCode], forbid: [alone] };
    case "not-permitted":
      return { permit: [], forbid: [alone, thenCode] };
  }
}

/** What a provider row sends. One way named, in one direction. */
export function changeForProvider(way: Way, permitted: boolean): ChangeSignInPolicy {
  return permitted ? { permit: [way], forbid: [] } : { permit: [], forbid: [way] };
}

/**
 * Which of the three password choices this deployment offers.
 *
 * **Absent rather than greyed**, so a choice the operator forbids is not in
 * the menu to be pressed. `allowlist` is `null` where the operator named
 * nothing, which is every way.
 *
 * *Not permitted* is offered whatever the allowlist says: an allowlist is a
 * ceiling rather than a requirement, and an administrator may always drop a
 * way in. What stops them dropping all of them is the handler, which refuses
 * a policy with no way in at all.
 */
export function passwordChoices(allowlist: Way[] | null | undefined): PasswordState[] {
  const may = (w: Way) => !allowlist || allowlist.includes(w);
  return [
    ...(may(Way.password) ? (["alone"] as const) : []),
    ...(may(Way["password+code"]) ? (["then-a-code"] as const) : []),
    "not-permitted",
  ];
}

/** Which of the three drawings this is, by the name the prototype gives it. */
export function drawnAs(
  mode: "self-hosted" | "hosted",
  allowlist: Way[] | null | undefined,
): string {
  if (mode === "hosted") return "pane-signin-hosted";
  return allowlist ? "pane-signin-floor" : "pane-signin-self";
}

/**
 * Which sentence goes under the list, if any.
 *
 * Three states and they are not interchangeable:
 *
 * - `guidance` — a password on its own is permitted. One quiet line toward
 *   the stronger sequence. Never a warning.
 * - `floor` — it is not permitted, and the operator is why. Says so, and says
 *   where it is set, which is the one thing that tells somebody what to do
 *   about it.
 * - `hosted` — it is not permitted and we are the operator. The constraint is
 *   how the product works rather than something a colleague configured, so it
 *   is stated as a fact about the product.
 *
 * The hosted sentence is only right while a password on its own is genuinely
 * refused. A hosted deployment whose operator permitted it would be told
 * something untrue, so that case falls through to the guidance like any other.
 */
export function noteFor(
  mode: "self-hosted" | "hosted",
  allowlist: Way[] | null | undefined,
): "guidance" | "floor" | "hosted" {
  const aloneIsAllowed = !allowlist || allowlist.includes(Way.password);
  if (aloneIsAllowed) return "guidance";
  return mode === "hosted" ? "hosted" : "floor";
}

/* ── The pane ─────────────────────────────────────────────────────────── */

export function SignIn() {
  const policy = useSignInPolicy();
  const boot = useBootstrap({ query: { staleTime: 60_000 } });
  const mode = deploymentMode(boot.data?.deployment);
  const [said, setSaid] = useState<string | null>(null);

  const bad = policy.error ? (trouble(policy.error) ?? "error") : null;

  return (
    <Section
      title={SAYS.title}
      note={SAYS.note}
      settling={policy.isPending}
      trouble={bad}
      error={policy.error ? why(policy.error) : null}
      onRetry={() => void policy.refetch()}
    >
      {policy.data && (
        <Ways policy={policy.data} mode={mode} said={said} onSaid={setSaid} />
      )}
    </Section>
  );
}

function Ways({
  policy,
  mode,
  said,
  onSaid,
}: {
  policy: SignInPolicy;
  mode: "self-hosted" | "hosted";
  said: string | null;
  onSaid: (said: string | null) => void;
}) {
  const cache = useQueryClient();
  const write = useChangeSignInPolicy();
  const allowlist = policy.allowlist ?? null;
  const note = noteFor(mode, allowlist);

  /* **A change, never a replacement.** `data` is whatever the row that was
     pressed hands over, and no row hands over more than the ways it owns —
     see `changeForPassword`. Nothing here reads `policy.effective` to build a
     write, because that list is narrowed and writing it back is the defect
     this shape removes. */
  const save = (change: ChangeSignInPolicy) => {
    onSaid(null);
    write
      .mutateAsync({ data: change })
      .then(() =>
        /* **Both reads, because the door is the other one.** This pane shows
           what was saved; `/bootstrap` is what every client asks to know how
           to knock, and the whole point of the policy being swappable is that
           the door changes with no restart. Leaving it stale would make the
           feature look like it had not worked. Named rather than a bare
           `invalidateQueries()`, which would refetch every list in the
           window to move one setting. */
        Promise.all([
          cache.invalidateQueries({ queryKey: getSignInPolicyQueryKey() }),
          cache.invalidateQueries({ queryKey: getBootstrapQueryKey() }),
        ]),
      )
      .catch((e) => onSaid(why(e)));
  };

  return (
    <div data-testid={drawnAs(mode, allowlist)}>
      <Group
        title={SAYS.waysIn}
        note={SAYS.waysInNote}
        /* **Under the list, because it is about the list** rather than about
           any one row — and inside the section, so it keeps the 72ch cap.
           The margin is on the wrapper rather than the note: `.lsec .note`
           sets its own 3px for the line under a heading, and this one sits
           below rows. */
        under={
          <div className="mt-3.5">
            {note === "guidance" && (
              <p className="note" data-testid="signin-password-guidance">
                {SAYS.guidance}
              </p>
            )}
            {note === "floor" && (
              <WhereTo icon={<Icon of={Lock} size={16} />} testId="signin-operator-floor">
                <b>{SAYS.floorHead}</b> {SAYS.floorBody}
              </WhereTo>
            )}
            {note === "hosted" && (
              <p className="note" data-testid="signin-hosted">
                {SAYS.hosted}
              </p>
            )}
          </div>
        }
      >
        {/* **One row for the password and whatever follows it.** Two rows
            would read as two doors. */}
        <Row
          glyph={<Icon of={Lock} size={16} />}
          name={SAYS.password}
          sub={
            passwordState(policy.effective) === "then-a-code"
              ? SAYS.passwordThenCode
              : SAYS.passwordAlone
          }
        >
          {/* The floor is a tag and a sentence, not a disabled control. The
              constraint is on the *combination* — a password, but not on its
              own — so it is said where combinations are decided rather than
              nailed to this row as a lock. A reader can still turn the
              password off; what they cannot do is turn everything else off. */}
          {note === "floor" && <Badge>{SAYS.floorTag}</Badge>}
          <Level
            label={PASSWORD_LABEL[passwordState(policy.effective)]}
            busy={write.isPending}
            options={passwordChoices(allowlist).map((choice) => ({
              key: choice,
              label: PASSWORD_LABEL[choice],
              says: PASSWORD_SAYS[choice],
              on: choice === passwordState(policy.effective),
            }))}
            onPick={(key) => save(changeForPassword(key as PasswordState))}
          />
        </Row>

        <Row glyph={<GoogleMark size={18} />} name={SAYS.google} sub={SAYS.googleSays}>
          {/* Drawn, and the way in it names does not work yet: there is no
              Google client to register and no round trip to make. The tag is
              the disclosure the prototype chose over hiding the row, so an
              administrator can see what is coming. */}
          <Badge>{SAYS.secondSlice}</Badge>
          <Level
            label={policy.effective.includes(Way.google) ? SAYS.permitted : SAYS.notPermitted}
            busy={write.isPending}
            options={[
              {
                key: "yes",
                label: SAYS.permitted,
                on: policy.effective.includes(Way.google),
              },
              {
                key: "no",
                label: SAYS.notPermitted,
                on: !policy.effective.includes(Way.google),
              },
            ]}
            onPick={(key) => save(changeForProvider(Way.google, key === "yes"))}
          />
        </Row>

        {/* No control at all, because there is nothing to choose: Microsoft is
            not a way in this build can be set to. Drawn because the prototype
            draws it, so a reader asking "is Microsoft supported" is answered
            on the pane rather than in a support thread. */}
        <Row
          glyph={<MicrosoftMark size={18} />}
          name={SAYS.microsoft}
          sub={SAYS.microsoftSays}
        >
          <Badge>{SAYS.notInV1}</Badge>
        </Row>
      </Group>

      {said && <p className="mt-3 text-meta text-brick">{said}</p>}
    </div>
  );
}

const PASSWORD_LABEL: Record<PasswordState, string> = {
  alone: SAYS.alone,
  "then-a-code": SAYS.thenACode,
  "not-permitted": SAYS.notPermitted,
};

/** The reason to choose each, which is what somebody deciding is weighing. */
const PASSWORD_SAYS: Record<PasswordState, string> = {
  alone: SAYS.passwordAlone,
  "then-a-code": SAYS.passwordThenCode,
  "not-permitted": "Nobody signs in with a password here.",
};

/**
 * A per-row choice: the pill says the state, the rest opens on demand.
 *
 * `People.tsx`'s `RoleMenu` and `Directories.tsx`'s level menu are the same
 * control; this is the third, and it is local rather than extracted because
 * the other two carry their own row's shape with them and merging all three is
 * a refactor that belongs to nobody's ticket.
 */
function Level({
  label,
  options,
  onPick,
  busy,
}: {
  label: string;
  options: { key: string; label: string; says?: string; on: boolean }[];
  onPick: (key: string) => void;
  busy?: boolean;
}) {
  const [open, setOpen] = useState<HTMLElement | null>(null);
  return (
    <>
      <button
        type="button"
        aria-haspopup="menu"
        disabled={busy}
        onClick={(e) => setOpen(open ? null : e.currentTarget)}
        className="lvl"
      >
        {label}
        <Icon of={ChevronDown} size={12} />
      </button>
      {open && (
        <Pop anchor={open} onClose={() => setOpen(null)} width={286}>
          <div role="menu" className="py-1">
            {options.map((o) => (
              <button
                key={o.key}
                type="button"
                role="menuitem"
                onClick={() => {
                  setOpen(null);
                  if (!o.on) onPick(o.key);
                }}
                /* Top-aligned, because these rows are two lines tall:
                   `.mi` centres its children, which would put the tick
                   beside the second line of a sentence rather than beside
                   the word it marks. `People.tsx` does the same. */
                className="mi items-start"
              >
                <span className="ic mt-0.5">{o.on ? <Icon of={Check} size={14} /> : null}</span>
                <span className="tx">
                  <b>{o.label}</b>
                  {o.says && <s className="whitespace-normal">{o.says}</s>}
                </span>
              </button>
            ))}
          </div>
        </Pop>
      )}
    </>
  );
}
