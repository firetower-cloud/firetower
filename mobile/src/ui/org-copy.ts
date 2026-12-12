/**
 * Every word the organisation switcher says, in one place.
 *
 * **A port of `desktop/src/ui/org-copy.ts`, and it has to stay one.** The two
 * clients draw the same control on different surfaces and a person moves
 * between them; a string that drifts here is the phone saying something the
 * desk does not. There is no shared package between the two — `probe.ts`,
 * `identity.ts` and `measure.ts` are ported the same way — so the rule is
 * written down rather than enforced.
 *
 * **Two deliberate differences, and they are the whole of the divergence.**
 * The desk has `switchTo`, which is a ⌘K command and there is no palette
 * here. This has the sheet's title and the row under its rule, which the
 * desk's popover does not carry — in a window the title bar already asks
 * which Firetower and in a browser there is nothing to ask, while a phone has
 * no title bar and this sheet is the only place that question has.
 *
 * Here rather than inline so the set can be read, reviewed and replaced
 * without reading the components — and because an approved prototype declared
 * all but one of these, character for character, and a QA pass compares them
 * that way. Six of them are the product's own, lifted unchanged from
 * `ProfileMenu`, `Dashboard`, `Servers.tsx` and `AccountLine` so the two
 * switchers read alike.
 *
 * British spelling, as `destinations.ts` has it.
 *
 * ## Where these came from, which is not this file
 *
 * The approved prototype, `.firetower/artifacts/org-switcher/index.html`.
 * Nineteen strings, every one of them already through the `human-ui-copy`
 * skill, and six reused verbatim from elsewhere in the product — *— you are
 * here* from `FiretowerSwitcher`, *Nothing matches.* from `Dashboard.tsx`,
 * *Switching…* from `AccountSwitcher`, *Switch Firetower* and *Firetowers*
 * from the fleet switcher — so that the two switchers read alike.
 *
 * **Say that plainly, because the check beside this one cannot.**
 * `org-copy-port.test.ts` holds the desk's copy and the phone's in agreement
 * with each other, and nothing anchors either to what was designed: a word
 * changed in both stays green while both have moved. Anchoring it is not
 * cheap — the prototype is a session artifact and is not in this repository,
 * so a test reading it would pass on the machine that has it and fail
 * everywhere else. So the anchor is this sentence: **there is a source, and
 * it is not these two files agreeing.**
 *
 * ## The one string that is not the prototype's
 *
 * [`RUNNING_CARRIES_ON`]. The prototype cut a sentence promising that
 * switching does not stop your agents, on the grounds that the activity count
 * beside each row — *2 running* against the organisation you left — shows the
 * same fact instead of saying it. Those counts need an API that can answer
 * *what is waiting for me where I am not*, and it cannot; they are not built
 * here. So the sentence comes back, which is what the designer asked for if
 * the counts were left out. Without either, the question the design was
 * handling goes unanswered.
 */

/**
 * What the control does, as the prototype's table of strings names it.
 *
 * Nothing renders it on its own — the control composes it with the
 * organisation's name through [`switchOrganisationFrom`], which is lowercase
 * after the dash. It is here because this module is the set of strings, and a
 * set with a member missing is not reviewable as one.
 */
export const SWITCH_ORGANISATION = "Switch organisation";

/**
 * The other axis, unchanged: which Firetower.
 *
 * Rendered on its own by the desk's title bar, and composed by the phone's
 * chip where there is one organisation — see [`switchFiretowerFrom`].
 */
export const SWITCH_FIRETOWER = "Switch Firetower";

/**
 * The control's tooltip and label, composed.
 *
 * Lowercase after the dash, which is how the prototype's markup renders it —
 * the entry in its table of strings is capitalised because it is naming the
 * string, not quoting the attribute.
 */
export const switchOrganisationFrom = (org: string) => `${org} — switch organisation`;

/** The same, where there is one organisation and the axis is the Firetower. */
export const switchFiretowerFrom = (org: string) => `${org} — switch Firetower`;

/** After the name of the organisation you are in. From `FiretowerSwitcher`. */
export const YOU_ARE_HERE = " — you are here";

/** Your role in an organisation. Both words are shown; neither is the
 *  default that goes unsaid. */
export const ROLE = { admin: "Administrator", member: "Member" } as const;

/** Replaces the role while a switch is in flight. From `AccountLine`. */
export const SWITCHING = "Switching…";

/**
 * A switch the server refused.
 *
 * Said from the client's own list rather than by repeating the server, whose
 * message is deliberately indistinguishable from *no such organisation* so it
 * cannot be used to enumerate. Every row offered came from `organizations`,
 * so a refusal can only mean the membership has gone.
 */
export const noLongerAMember = (org: string) => `You are no longer a member of ${org}.`;

/** The rows are last known and cannot be acted on. Dimmed, never red. */
export const UNREACHABLE = "Can’t reach this Firetower.";

/** The filter, above eight organisations. */
export const FIND_AN_ORGANISATION = "Find an organisation";

/** Nothing the filter matched. From `Dashboard.tsx`. */
export const NOTHING_MATCHES = "Nothing matches.";

/** Names the list on the surface that replaces the work. */
export const YOUR_OTHER_ORGANISATIONS = "Your other organisations";

/** Only when there are none. The empty space would otherwise read as loading. */
export const NO_OTHER_ORGANISATION = "You are not in any other organisation.";

/** The only control left on that surface. */
export const SIGN_OUT = "Sign out";

/** What the control is, for a screen reader, before it is opened. */
export const WHICH_ORGANISATION = "Which organisation you are in";

/**
 * What switching does not do.
 *
 * See the header: this is the sentence the activity counts were going to
 * replace, and they are not built.
 */
export const RUNNING_CARRIES_ON = "Agents keep running in the organisation you leave.";

/** The sheet's title. A sheet arriving over the screen needs one. */
export const ORGANISATIONS = "Organisations";

/** The row under the rule, to the fleet. Unchanged, from `Servers.tsx`. */
export const FIRETOWERS = "Firetowers";

/** How many Firetowers that row leads to. */
export const connected = (n: number) => `${n} connected`;

/* ── Signed in, and in no organisation ────────────────────────────────── */

/**
 * The heading on the no-organisation door, where there is something to do
 * about it.
 *
 * **The act, not the absence**, which is the approved prototype's own
 * reasoning: *You are not in any organisation* was cut because the empty
 * surface is already the finding, and leading with a negative makes a normal
 * first minute read as a fault. Lifted from `cloud-journeys`, character for
 * character.
 */
export const SET_UP_AN_ORGANISATION = "Set up an organisation";

/**
 * The other fork, and the address it names is the point.
 *
 * Somebody signing up may have a colleague who is already here, and without
 * this they buy an organisation their company already has. It also confirms
 * which account they are signed in to, which nothing else on this surface
 * does.
 */
export const orWait = (email: string) => `Or wait for an invitation to ${email}.`;

/** The action. *One* rather than repeating the heading three inches below it. */
export const SET_ONE_UP = "Set one up";

/**
 * Two facts before a press that feels irreversible: money, and a different
 * place.
 *
 * **Kept despite being cuttable** — a charge is one of the things the copy
 * standard says survives the edit.
 *
 * The site is the host of this deployment's billing address rather than a
 * constant, so a deployment that sells from somewhere else says somewhere
 * else. On `firetower.com` it renders exactly the prototype's sentence.
 */
export const paidOn = (site: string) => `You pay for it on ${site}.`;

/**
 * The heading where there is **nothing to do about it**.
 *
 * Reached on any deployment that sells no organisations — every self-hosted
 * one — by somebody whose invitation was withdrawn or expired between their
 * code and their password, which `api::auth::choose_first_password` logs
 * today. It is also the whole of the phone's version of this surface, because
 * signing up is web-only for now.
 *
 * **The prototype does not draw this state**, and its heading cannot be
 * borrowed: *Set up an organisation* over a screen with no way to set one up
 * is a promise the surface does not keep. So this one states what is true and
 * the line under it carries the remedy.
 */
export const NO_ORGANISATION = "You are not in an organisation";

/**
 * And who can fix it.
 *
 * Names the address for [`orWait`]'s reason — it is also which account this
 * is — and names a person rather than a screen, because there is no screen
 * the reader can reach.
 */
export const askForAnInvitation = (email: string) => `Ask an administrator to invite ${email}.`;
