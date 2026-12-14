/**
 * The plan control in a conversation's composer, and the one sheet it opens.
 *
 * One control where there were none: which subscription this conversation is
 * spending, how much headroom is left, and what happens when it is gone. The
 * desk puts all three on one button for the reason its own head gives — they
 * are one subject — and this is that button at phone size.
 *
 * ## The chip is in the bar; the sheet is not
 *
 * **A `Modal` rendered inside the composer's horizontal control strip is
 * clipped by it.** That strip is a `ScrollView`, and on iOS a modal presented
 * from inside one comes up bounded by the scroller rather than by the screen:
 * the plan sheet lost everything after its first block and the context sheet
 * opened to its heading and nothing else, with the rows that survived inert
 * to taps. Yoga's own numbers looked right throughout — the layout was never
 * wrong, the paint was — which is why the web build showed it correct and a
 * device did not.
 *
 * So this file exports the two halves separately: `PlanChip`, which belongs
 * in the strip, and `PlanSheet`, which the composer mounts at its own root
 * beside `SkillSheet` and `AttachMenu`. The skills chip is the precedent and
 * it sits directly beside this one — it has always opened a sheet it does
 * not contain.
 *
 * ## It is a sheet of rows, not a nested popover
 *
 * The desk nests the on-limit pane inside the plan menu's own card; a phone
 * has no popover. `RunSheet` already translated that pattern once — a sheet
 * of rows, each row opening a `Picker` over it, with the picker a *child* of
 * the sheet so it presents over it and leaves it standing — and this follows
 * that precedent rather than inventing a second one.
 *
 * ## What the phone does not offer, and why
 *
 * **`Switch now` and `Which plans this can use` are not here.** Both are
 * actions rather than readings, and each needs a surface this client does not
 * have: switching by hand is where the cross-engine permission
 * acknowledgement lives, and the boundary is set on the selection sheet,
 * which is the one place a tick can destroy a six-plan selection in a press.
 * The sheet reports what is in force and leaves changing it to the desk and
 * the web console — bar the one setting that is a two-way choice and nothing
 * else, which is the on-limit mode.
 *
 * So every plan drawn here is a statement. A row that looks tappable and
 * refuses is worse than a sentence.
 */
import { useState } from "react";
import { Pressable, ScrollView, Text, View } from "react-native";
import { ArrowLeftRight, ChevronDown, ChevronRight } from "lucide-react-native";
import * as Haptics from "expo-haptics";
import type { Agent, Switch } from "~/api/generated/model";
import { useAccounts, useSessionAccount, usable } from "~/api/accounts";
import { consistent, useLimitPolicy, useSaveLimitPolicy, type Workspaceish } from "~/api/limit-policy";
import { useAgents, why } from "~/data";
import { AgentMark } from "~/ui/AgentMark";
import { Picker } from "~/ui/Picker";
import { Sheet } from "~/ui/Sheet";
import { COPY, clockSaid } from "./copy";
import { Gauge, GaugeLine } from "./Gauge";
import { PlanRow } from "./PlanRow";
import { Twin } from "./Twin";
import {
  ageText,
  binding,
  canReportLimits,
  chainExcluded,
  chainTargets,
  checkedAt,
  modeSaid,
  others,
  planTitle,
  qualifier,
  readout,
  staleWindow,
  windowShort,
  type ChipState,
  type LimitMode,
  type Plan,
  type RankedPlan,
} from "./rules";
import { size } from "~/design/tokens.generated";
import { useTheme } from "~/design/theme";

/** How many of the ranked plans are drawn before the list says how many more. */
const SHOWN = 3;

/**
 * What the composer needs to know about this conversation's plan, read once.
 *
 * The desk's `usePlanState`, and its two load-bearing comments hold here
 * unchanged: the policy is the **workspace's**, and it is **null until it has
 * been read** rather than an empty default — *I do not know yet* and *you
 * have nothing ticked* are different sentences, and a chip drawn on the
 * fallback would say `No plan ticked` on every cold open.
 */
export function usePlanState(session: Workspaceish) {
  /* The clock, read during render. There is no `useNow` on this client and
     this does not need one: the account state and the policy beside it are
     both polled every five seconds, so the figure and any countdown in it are
     redrawn on their own. `view.ts` reads the clock the same way. */
  const now = Date.now();
  const current = useSessionAccount(session.id);
  const accounts = useAccounts();
  const agents = useAgents();
  const policy = useLimitPolicy(session).data ?? null;

  const account = (current.data?.account ?? null) as Plan | null;
  const all = (accounts.data ?? []) as Plan[];
  /* The boundary. Nothing outside the ticks is offered, ranked or reached
     for, including when everything inside them is spent. */
  const pool = all.filter((a) => usable(a) && !!policy?.selection.includes(a.id));
  const switches = Array.isArray(current.data?.switches) ? current.data.switches : [];
  /* **The order the sweep will actually take**, computed server-side by
     `accounts::ranked_chain` and read, never re-derived. Guarded on shape
     the way `switches` beside it is: an answer that is there but is not this
     shape used to take the whole workspace down. */
  const chain: RankedPlan[] = Array.isArray(current.data?.chain) ? current.data.chain : [];
  const last = switches.at(-1);

  /* The saved selection whose plans are exactly the ones in force, if there
     is one. It is in the readout and never on the chip. */
  const named = policy?.selections.find(
    (s) =>
      s.accountIds.length === policy.selection.length &&
      s.accountIds.every((id) => policy.selection.includes(id)),
  );

  const state: ChipState = {
    mode: (policy?.mode ?? "smart") as LimitMode,
    stopped: !!policy && !policy.switchingEnabled,
    switching: last?.state === "switching",
    /* Where it is going. The session still holds the plan it is leaving
       until the move lands, so the account in hand is the wrong one to name. */
    movingTo:
      last?.state === "switching"
        ? (all.find((a) => a.id === last.toAccountId)?.name ?? null)
        : null,
    switched: last?.state === "continued" || last?.state === "switched",
    selectionLabel: named?.name ?? null,
  };

  return {
    now,
    account,
    pool,
    chain,
    policy,
    state,
    last,
    /* Both reads, because the chip reports on both. An unanswered policy is
       not an empty selection. */
    loaded: !!current.data && !!policy,
    engineLabel: (kind: string) => agents.data.find((a) => a.kind === kind)?.label ?? kind,
  };
}

/**
 * The control in the composer's strip: how much is left, at a glance.
 *
 * It opens the sheet and does not contain it — see the head. `onOpen` rather
 * than state of its own, because the thing being opened is mounted two levels
 * up, outside the scroller that would clip it.
 */
export function PlanChip({ session, onOpen }: { session: Workspaceish; onOpen: () => void }) {
  const { color } = useTheme();
  const { now, account, policy, state, loaded, engineLabel } = usePlanState(session);

  /* Nothing to say until the answer arrives. A control drawn before it would
     report headroom for an account that may not be the one in use. */
  if (!loaded || !policy) return null;

  const empty = policy.selection.length === 0;
  const label = account ? engineLabel(account.kind) : "";
  const r = account && !empty ? readout(account, now) : null;
  /* The figure's shade. `stale` and `none` are both quiet: a reading we no
     longer vouch for must not be drawn at the strength of one we do. */
  const fig =
    r?.tone === "amber"
      ? color.amber
      : r?.tone === "brick"
        ? color.brick
        : r?.tone === "sage"
          ? color.text
          : color.mute;

  return (
    <Pressable
      testID="composer-plan"
      accessibilityLabel={
        account && !empty ? planTitle(account, state, label, now) : COPY.plan.cannotStart
      }
      onPress={() => {
        Haptics.selectionAsync();
        onOpen();
      }}
      className="flex-row items-center gap-1.5 px-2 py-2"
      hitSlop={4}
    >
      {account && !empty ? (
        state.switching ? (
          <>
            {/* **The plan being moved to, not the one being left.** The
                server claims the switch before it moves the session, so
                during `switching` the session still holds the source plan. */}
            <ArrowLeftRight color={color.slate} size={13} />
            <Text numberOfLines={1} className="max-w-[150px] font-medium text-ui text-dim">
              {COPY.plan.switchingTo(state.movingTo ?? account.name)}
            </Text>
          </>
        ) : (
          <>
            {/* The amber pip, and never ember: ember means an agent is
                waiting on you, and a switcher that has turned itself off is
                not that. */}
            {state.stopped ? (
              <View className="h-1.5 w-1.5 rounded-full" style={{ backgroundColor: color.amber }} />
            ) : state.switched ? (
              <ArrowLeftRight color={color.slate} size={13} />
            ) : null}
            <Twin account={account} now={now} />
            <Text
              testID="composer-plan-figure"
              numberOfLines={1}
              className="font-medium"
              style={{ color: fig, fontSize: size.ui, fontVariant: ["tabular-nums"] }}
            >
              {r?.fig}
            </Text>
            {/* **No cap on the one word the chip exists to carry.** The
                qualifier is a closed vocabulary of five short phrases and
                the longest, `Switching off`, measures 90 against the 110
                this used to clamp it to — slack a larger Dynamic Type
                setting spends, and spends on the reading that says the
                switcher has stopped. The strip scrolls; a cap here buys
                tidiness at the price of the thing being said. */}
            <Text numberOfLines={1} className="font-sans text-ui text-mute">
              · {qualifier(account, state, now)}
            </Text>
          </>
        )
      ) : (
        <Text testID="composer-plan-figure" className="font-medium text-ui text-mute">
          {COPY.plan.noneTicked}
        </Text>
      )}
      <ChevronDown color={color.mute} size={13} />
    </Pressable>
  );
}

/**
 * What the control opens: how much is left, and what happens when it is gone.
 *
 * Both halves of one subject, ordered by why anybody opens it — the windows
 * first, because people come here worried about running out, not to audit a
 * policy.
 */
export function PlanSheet({ session, onClose }: { session: Workspaceish; onClose: () => void }) {
  const { color } = useTheme();
  const [picking, setPicking] = useState(false);
  /* Read here rather than handed down from the chip. The two are no longer
     parent and child — the chip is in the composer's strip and this is at the
     composer's root — and react-query answers both from one cache, so asking
     twice costs nothing and threading a dozen props through two levels of
     somebody else's component would. */
  const { now, account, pool, chain, policy, state, last, loaded, engineLabel } =
    usePlanState(session);
  const save = useSaveLimitPolicy(session);

  /* The same guard the chip has: nothing until the answer is in. Mounted only
     while it is open, so this is the moment after a cold tap rather than a
     state anybody sits in. */
  if (!loaded || !policy) return null;

  const mode = (policy.mode ?? "smart") as LimitMode;
  const stopped = !policy.switchingEnabled;
  const label = account ? engineLabel(account.kind) : "";
  const history = switchSaid(last, pool);
  const trouble = save.error ? why(save.error) : null;
  const engineLabelOf = engineLabel;
  const onMode = (next: LimitMode) =>
    /* Saved on the spot, no Save button, and the sheet stays open. The
       setting is one value and this is the control for it; a staged edit
       would be a second state to be wrong about.

       `consistent` because the order has to stay inside the selection
       whatever else moved — the server refuses a write whose order names a
       plan outside it. */
    save.mutate(consistent(policy, { mode: next }));

  const bind = account ? binding(account) : null;
  const checked = account ? checkedAt(account) : null;
  const staleOne = account ? staleWindow(account, now) : undefined;
  const reports = !account || canReportLimits(account);

  /* The plan in use is **not** in this list — the sheet's own heading is that
     plan, three lines up. The server leaves it out of the chain for the same
     reason, so there is nothing to filter here. */
  const plan = (row: RankedPlan) => pool.find((a) => a.id === row.accountId);
  const targets = chainTargets(chain);
  const out = chainExcluded(chain)
    .map(plan)
    .filter((a): a is Plan => !!a);
  const shown = targets.slice(0, SHOWN);
  const more = targets.length - shown.length;

  return (
    <Sheet open onClose={onClose} maxHeight="86%">
      <Text className="px-5 pb-2 pt-1 font-narrow text-micro uppercase tracking-[0.18em] text-mute">
        Plan
      </Text>

      <ScrollView>
        {account ? (
          <View className="px-5 pb-1">
            <View className="flex-row items-center gap-2.5">
              <AgentMark agent={account.kind as Agent} size={15} tone={color.mute} />
              <Text numberOfLines={1} className="min-w-0 flex-1 font-medium text-title text-bone">
                {account.name}
              </Text>
              <Text className="font-narrow text-micro uppercase tracking-[0.18em] text-mute">
                {COPY.menu.inUse}
              </Text>
            </View>
            <Text numberOfLines={1} className="mt-0.5 font-sans text-meta text-mute">
              {label}
              {account.isDefault ? ` · ${COPY.menu.isDefault}` : ""}
            </Text>

            {bind ? (
              <Gauge limit={bind} now={now} />
            ) : (
              <Text className="mt-3 font-sans text-meta text-dim">
                {reports ? COPY.menu.noReadingWhy : COPY.plan.noReading}
              </Text>
            )}
            {others(account).map((l, i) => (
              <GaugeLine key={`${l.scope}-${i}`} limit={l} now={now} />
            ))}

            {/* The dangerous case: a Kimi plan draws a healthy gauge and a
                mode that says Smart, and neither is false. What is false is
                the inference — that something will catch this when it runs
                out. Amber, in the slot the stale-reading line uses, because
                it is the same class of statement: a fact that invalidates
                what is above it. */}
            {!reports ? (
              <Text testID="plan-no-signal" className="mt-3 font-sans text-meta text-amber">
                {COPY.menu.noSignalLine(label)}
              </Text>
            ) : null}

            {/* The reading's age, in one place and in both of its forms:
                amber when the reading has outlived the window it describes,
                because that is a fact which invalidates the gauges above it,
                and quiet when it has not. */}
            {checked != null ? (
              <Text
                testID="plan-observed"
                className={`mt-3 font-sans text-meta ${staleOne ? "text-amber" : "text-mute"}`}
              >
                {staleOne
                  ? COPY.menu.checkedStale(
                      ageText(now - checked),
                      windowShort(staleOne.scope).toLowerCase(),
                    )
                  : COPY.menu.checked(ageText(now - checked))}
              </Text>
            ) : null}

            {history ? (
              <Text testID="plan-history" className="mt-2 font-sans text-meta text-dim">
                {history}
              </Text>
            ) : null}
          </View>
        ) : (
          /* No plan to report headroom for, and the policy underneath is
             still this workspace's. `No plan ticked` is the *chip's* word —
             it has one line and has to name the state; the sheet has room
             for the consequence, which is the sentence the desk pairs with
             that face in its tooltip. */
          <Text className="px-5 pb-1 font-sans text-ui text-mute">{COPY.plan.cannotStart}</Text>
        )}

        {/* What happens when it is gone. One row that answers both questions
            a glance asks — what happens on a limit, and which plan is next. */}
        <Row
          label={COPY.menu.onLimit}
          value={stopped ? COPY.mode.stopped : modeSaid(mode)}
          warn={stopped}
          onPress={() => setPicking(true)}
        />

        {/* Ask me orders nothing in advance, so the list loses its numbers
            and says what it is instead. */}
        {mode === "ask" ? (
          <Text className="px-5 pb-1 pt-2 font-sans text-meta text-mute">{COPY.menu.askList}</Text>
        ) : null}

        {shown.map((row) => {
          const a = plan(row);
          if (!a) return null;
          return (
            <PlanRow
              key={row.accountId}
              account={a}
              now={now}
              engineLabel={engineLabelOf(a.kind)}
              /* The server's own number, which counts from nought. Ask me
                 orders nothing in advance, so it has none. */
              position={mode === "ask" ? undefined : (row.position ?? 0) + 1}
            />
          );
        })}
        {more > 0 ? (
          <Text testID="limit-order-more" className="px-5 py-1 font-sans text-meta text-mute">
            {COPY.menu.more(more)}
          </Text>
        ) : null}

        {/* Out of the numbering and below a rule rather than at the bottom of
            the list: last in a ranked list still reads as a candidate, and
            below a rule does not. */}
        {out.length > 0 ? (
          <View testID="limit-excluded-list" className="mt-1 border-t border-line-soft pt-2">
            <Text className="px-5 pb-1 font-narrow text-micro uppercase tracking-[0.18em] text-mute">
              {COPY.menu.excluded}
            </Text>
            {out.map((a) => (
              <PlanRow
                key={a.id}
                account={a}
                now={now}
                engineLabel={engineLabelOf(a.kind)}
                blankPosition={mode !== "ask"}
              />
            ))}
          </View>
        ) : null}

        {trouble ? (
          <Text className="px-5 py-2 font-sans text-meta text-brick">{trouble}</Text>
        ) : null}
      </ScrollView>

      {/* Inside the sheet, so it presents over it and leaves it up — and so
          "returns to the sheet" is free, because the sheet never closed. */}
      <Picker
        open={picking}
        title={COPY.menu.onLimit}
        chosen={mode}
        choices={[
          { id: "smart", label: COPY.mode.smart, detail: COPY.menu.smartHint },
          { id: "ask", label: COPY.mode.ask, detail: COPY.menu.askHint },
        ]}
        onPick={(id) => {
          onMode(id as LimitMode);
          setPicking(false);
        }}
        onClose={() => setPicking(false)}
      />
    </Sheet>
  );
}

/**
 * One row: what it changes on the left, what is in force on the right.
 *
 * `RunSheet`'s row, in the one shape a sheet of rows has in this app. It is
 * written here rather than imported because that one carries its own
 * `run-row-` test ids; the padding, the height and the chevron are the same
 * numbers on purpose.
 */
function Row({
  label,
  value,
  warn,
  onPress,
}: {
  label: string;
  value: string;
  /** The only one of the four readings with a mark on it. */
  warn?: boolean;
  onPress: () => void;
}) {
  const { color } = useTheme();
  return (
    <Pressable
      testID="limit-summary"
      onPress={onPress}
      className="mt-2 min-h-[56px] flex-row items-center gap-3 border-t border-line-soft px-5 py-2.5"
      android_ripple={{ color: color.overlay }}
    >
      <Text numberOfLines={1} className="min-w-0 flex-1 font-sans text-dim" style={{ fontSize: size.ui }}>
        {label}
      </Text>
      {warn ? (
        <View className="h-1.5 w-1.5 rounded-full" style={{ backgroundColor: color.amber }} />
      ) : null}
      <Text numberOfLines={1} className="shrink font-sans text-bone" style={{ fontSize: size.ui }}>
        {value}
      </Text>
      <ChevronRight color={color.mute} size={15} />
    </Pressable>
  );
}

/**
 * The record of a switch that has happened, which the sheet holds for the
 * rest of the conversation.
 *
 * Only for one that landed. A switch in flight is on the chip.
 *
 * **`fromAccountId`, not `toAccountId`.** On the desk it was looked up by
 * where the switch went, and for a landed switch that is the plan in hand —
 * so the lookup never found anything and the sentence never drew. Null is a
 * real answer: a session on host-local authentication has no plan to leave.
 */
function switchSaid(last: Switch | undefined, pool: Plan[]): string | undefined {
  if (!last || (last.state !== "continued" && last.state !== "switched")) return undefined;
  const from = last.fromAccountId ? pool.find((a) => a.id === last.fromAccountId) : undefined;
  const at = clockSaid(last.createdAt);
  if (!from || !at || !last.reason) return last.detail ?? undefined;
  return COPY.menu.history(from.name, at, windowShort(last.reason).toLowerCase());
}
