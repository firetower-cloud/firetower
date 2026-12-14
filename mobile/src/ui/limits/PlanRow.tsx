/**
 * One plan in the order this conversation would try them.
 *
 * The desk's `PlanRow`, narrowed to the one list the phone draws. Its right
 * -hand column is a fixed width whatever it holds, so a plan with a figure
 * and a plan with a phrase line up and a mixed list stays a column.
 *
 * **No move buttons and no tick.** Manual is off the mode control on both
 * clients, and the phone offers neither the account pane nor the selection
 * sheet — so every row here is a statement rather than a control, and it is
 * drawn as one. A row that looks tappable and refuses is worse than a
 * sentence, which is `RunSheet`'s rule for the pinned-engine line.
 */
import { Text, View } from "react-native";
import type { Agent } from "~/api/generated/model";
import { AgentMark } from "~/ui/AgentMark";
import { COPY } from "./copy";
import {
  ageShort,
  binding,
  canReportLimits,
  checkedAt,
  excludedWhy,
  resets,
  staleAccount,
  tone,
  windowTight,
  type Plan,
} from "./rules";
import { size } from "~/design/tokens.generated";
import { useTheme } from "~/design/theme";

/** Below half an hour the age is noise on a line that already says plenty. */
const OLD_ENOUGH_TO_SAY = 30 * 60_000;

/**
 * The readout column's **floor**, not its width.
 *
 * The desk fixes this column so that a plan with a figure and a plan with a
 * phrase line up and a mixed list stays a column, and that is worth keeping.
 * Fixing it outright is not: `No reading yet` measures 84 against 96, so the
 * column had twelve points of slack, and anything that widens text on a
 * device — a larger Dynamic Type setting, a font measured a shade wider than
 * the metrics say — spends them. It did.
 *
 * **And the string it spends them on is the one that must not be cut.**
 * `No reading yet` ellipsised to `No reading…`, which is not a shortening: it
 * is the *other* phrase in the same two-word vocabulary, with the opposite
 * meaning. `rules.ts` is explicit that *yet* is a promise one is coming and
 * that on an engine which can never report it is a lie — telling the two
 * apart is the whole requirement, and a column narrow enough to collapse
 * them defeats it from the layout side.
 *
 * So the column is a minimum: short figures still line up, a long phrase
 * takes the room it needs, and the name beside it gives way — which is the
 * half you can still recognise from its first few characters, where this one
 * cannot be recognised from anything but its last word.
 */
const READOUT_FLOOR = 96;

/**
 * The short form, for a line that already says plenty.
 *
 * The desk's `AGENT_SHORT`, retyped. There is no module the two clients
 * share and this one has never had the table at all — `mobile/src/ui/
 * AgentMark.tsx` draws the marks and names none of them.
 */
const SHORT: Record<string, string> = {
  ClaudeCode: "claude",
  Codex: "codex",
  KimiCode: "kimi",
  CursorAgent: "cursor",
  Shell: "shell",
};

export function PlanRow({
  account,
  now,
  position,
  blankPosition,
  engineLabel,
}: {
  account: Plan;
  now: number;
  /** Its place in the order. Absent under Ask me, which orders nothing. */
  position?: number;
  /** Hold the column open without numbering the row. Excluded rows do this. */
  blankPosition?: boolean;
  /** `Claude Code`, as this install names it. Never the stored `ClaudeCode`. */
  engineLabel: string;
}) {
  const { color } = useTheme();
  const bind = binding(account);
  const stale = staleAccount(account, now);
  const left = bind?.usedPercent == null ? null : Math.round(100 - bind.usedPercent);
  const why = excludedWhy(account);
  const checked = checkedAt(account);
  const short = SHORT[account.kind] ?? account.kind.toLowerCase();

  /* On an engine that can never report, the reason takes the line instead of
     the window and the reset: a reset answers "when does it come back", and
     this one never went away. The provider name is already in the reason, so
     the short form is dropped rather than said twice. */
  const sub =
    why === "no-signal"
      ? COPY.menu.noSignalWhy(engineLabel)
      : !bind
        ? `${short} — ${COPY.menu.noReadingWhy.toLowerCase()}`
        : [
            `${short} · ${windowTight(bind.scope)}, ${resets(bind.resetsAt, now) ?? "no reset time"}`,
            checked != null && now - checked >= OLD_ENOUGH_TO_SAY ? ageShort(now - checked) : null,
          ]
            .filter(Boolean)
            .join(" · ");

  /* A plan currently refusing says so in the words the chip uses, rather than
     drawing "0% left" and leaving somebody to work out that nought is a stop. */
  const figure =
    left == null
      ? canReportLimits(account)
        ? COPY.plan.noReadingYet
        : COPY.plan.noReading
      : why === "blocked"
        ? COPY.plan.nothingLeft
        : COPY.plan.left(left);

  /* No track at all where no reading can ever arrive. An empty outline is the
     drawing for "none has come in"; using it here would promise one. */
  const noTrack = left == null && !canReportLimits(account);
  const shade =
    why === "blocked" || !bind || stale
      ? why === "blocked"
        ? color.brick
        : color.mute
      : tone(bind) === "amber"
        ? color["amber-soft"]
        : color[tone(bind)];

  return (
    <View className="min-h-[56px] flex-row items-center gap-2.5 px-5 py-2">
      {position != null ? (
        <Text
          className="w-4 font-sans text-meta text-mute"
          style={{ fontVariant: ["tabular-nums"] }}
        >
          {position}
        </Text>
      ) : blankPosition ? (
        <View className="w-4" />
      ) : null}
      <AgentMark agent={account.kind as Agent} size={14} tone={color.mute} />
      <View className="min-w-0 flex-1">
        <Text numberOfLines={1} className="font-medium text-ui text-bone">
          {account.name}
        </Text>
        <Text numberOfLines={1} className="mt-0.5 font-sans text-meta text-mute">
          {sub}
        </Text>
      </View>
      <View className="items-end gap-1.5" style={{ minWidth: READOUT_FLOOR }}>
        <Text
          numberOfLines={1}
          className="font-sans"
          style={{ color: shade, fontSize: size.meta, fontVariant: ["tabular-nums"] }}
        >
          {figure}
        </Text>
        {!noTrack ? (
          <View className="h-[3px] w-14 overflow-hidden rounded-full" style={{ backgroundColor: color.overlay }}>
            {left != null ? (
              <View
                style={{
                  height: "100%",
                  width: `${left}%`,
                  borderRadius: 999,
                  ...(stale
                    ? { borderWidth: 1, borderColor: color.mute }
                    : { backgroundColor: shade }),
                }}
              />
            ) : null}
          </View>
        ) : null}
      </View>
    </View>
  );
}
