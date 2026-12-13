/**
 * Who starts the work: a team, or a profile on its own.
 *
 * The desk's `ProfileMenu`, as a sheet, and it takes what that takes — the
 * profiles, the teams, which of the two is in force, and what to do about a
 * choice.
 *
 * ## Two groups, because a flat list of profiles cannot say what a team is
 *
 * This drew `orderProfiles` and nothing else. Every profile a team is built
 * out of was therefore on screen as a bare row, with nothing saying which team
 * it belonged to and no way to start one — the composer could start a single
 * agent and that was all. The desk has had the teams above the profiles since
 * teams existed, and `startables` in `~/api/start` is that order as a fold.
 *
 * **You never talk to a team. You talk to its lead, with the team behind it.**
 * So every team row names its lead and says how many agents the pick runs,
 * because picking something that quietly starts eight is the misleading case
 * the list is shaped around. A profile that leads a team appears in both
 * groups: they start different things, and the rows say which.
 *
 * ## The consequence is stated, not implied
 *
 * One agent or eight is the whole of what this choice decides, and the chip in
 * the composer shows a name — a name says nothing about how many agents a send
 * will start. So the footer says it, in the desk's own words, and says nothing
 * at all before a choice is made.
 *
 * ## Why this is a `Sheet` and not a `Picker`
 *
 * `Picker` is the app's one shape for *choose one of these*, and everything
 * the composer's shelf opens is one. This is not quite one: it needs a search
 * field above the rows, a per-row chip, and a footer paragraph saying what a
 * profile is for — and `Picker` has slots for none of the three. Growing them
 * onto it would put three unused props on the four pickers that do not want
 * them.
 *
 * ## “Just an agent” is a choice, not a blank
 *
 * It is drawn in the same weight as any row — not greyed, not italic, not a
 * placeholder — because it is not one. Most sessions are started that way, it
 * is the value the API takes when `profile` and `team` are both omitted, and
 * the desk prints the same words. What steps up to `bone` is the *chip in the
 * composer*, which is where "something is in force" has to be legible without
 * opening anything.
 *
 * And it is drawn **only with nothing typed**: it is neither a team nor a
 * profile and cannot match a search for one.
 *
 * ## The search box does not take focus
 *
 * This is the one place the desk's behaviour must not be copied. A sheet that
 * opens with the keyboard up covers the list it just opened — on a phone the
 * keyboard is half the screen, and the first thing you would have to do is
 * dismiss it to see what you came for. It appears above three rows — the
 * teams counted too, because the two groups are searched as one list — which
 * is the desk's own threshold, and it waits to be tapped.
 *
 * ## At nothing, it is not empty
 *
 * Nothing to pick is one row — *Just an agent*, ticked — and the footer. A
 * sheet that says *nothing here* over a working choice is a lie about the only
 * option you have.
 *
 * **And the footer loses the desk's button, deliberately.** The desk offers
 * *Create a profile* and navigates to `/configuration/roles`. There is no
 * Profiles screen here and there should not be one: a profile is authored on a
 * desk, and this client reads and starts work. So the footer keeps the
 * explanation and says where one is made instead. That is a real parity gap
 * and it is the right one — the alternative is a phone screen for authoring
 * personas, which is a feature rather than a fix.
 */
import { useMemo, useState } from "react";
import { Pressable, ScrollView, Text, TextInput, View } from "react-native";
import { Check, Network, Search, UserRound } from "lucide-react-native";
import type { Agent, AgentTeam, Role } from "~/api/generated/model";
import { consequence, searchable, startableMatches, startables } from "~/api/start";
import { AgentMark } from "~/ui/AgentMark";
import { Sheet } from "~/ui/Sheet";
import { useTheme } from "~/design/theme";
import { size } from "~/design/tokens.generated";

/**
 * One 56pt row: glyph, two lines, an optional chip and a tick.
 *
 * The hairline is between rows rather than under every one of them, so the
 * last row does not have a line separating it from the footer's own.
 */
function Row({
  glyph,
  title,
  sub,
  chip,
  on,
  first,
  onPress,
}: {
  glyph: React.ReactNode;
  title: string;
  sub?: string;
  chip?: string;
  on: boolean;
  first?: boolean;
  onPress: () => void;
}) {
  const { color } = useTheme();
  return (
    <Pressable
      onPress={onPress}
      className={`min-h-[56px] flex-row items-center gap-3 px-5 py-2.5 ${
        first ? "" : "border-t border-line-soft"
      }`}
      android_ripple={{ color: color.overlay }}
    >
      <View className="w-[22px] items-center">{glyph}</View>
      <View className="min-w-0 flex-1">
        <Text numberOfLines={1} className="font-medium text-bone" style={{ fontSize: size.ui }}>
          {title}
        </Text>
        {sub ? (
          <Text numberOfLines={1} className="mt-0.5 font-sans text-meta text-mute">
            {sub}
          </Text>
        ) : null}
      </View>
      {/* **Never ember.** A capability is not a thing waiting on you, so the
          chip is a hairline and `dim` — which is what the desk draws too. */}
      {chip ? (
        <Text className="shrink-0 rounded-full border border-line px-2 font-sans text-micro text-dim">
          {chip}
        </Text>
      ) : null}
      {on ? <Check color={color.sage} size={17} /> : null}
    </Pressable>
  );
}

/**
 * Which group the rows under it belong to.
 *
 * Drawn only where that group has a surviving row, so searching moves a
 * heading rather than leaving it over a gap — the desk's `shown.some(…)`.
 * Narrow, uppercase and `mute`, which is the sheet's own title face: a
 * heading inside the list must not read as louder than the title above it.
 */
function Head({ text }: { text: string }) {
  return (
    <Text className="border-t border-line-soft bg-raise/40 px-5 py-1.5 font-narrow text-micro uppercase tracking-[0.18em] text-mute">
      {text}
    </Text>
  );
}

export function ProfileSheet({
  profiles,
  teams,
  profileId,
  teamId,
  onPick,
  onClose,
}: {
  profiles: Role[];
  teams: AgentTeam[];
  profileId: string | null;
  teamId: string | null;
  /**
   * What was picked, as the two ids the launch carries.
   *
   * Both, every time, and never one of them: a team row is `(null, teamId)`
   * and a profile row is `(profileId, null)`, so one pick cannot leave the
   * other half of the state standing from a previous one. `startedAs` is what
   * decides which reaches the server; this is only what was chosen.
   *
   * `(null, null)` is *Just an agent*, which is a value and not a dismissal.
   */
  onPick: (profile: string | null, team: string | null) => void;
  onClose: () => void;
}) {
  const { color } = useTheme();
  const [query, setQuery] = useState("");

  const all = useMemo(() => startables(profiles, teams), [profiles, teams]);
  const shown = useMemo(() => all.filter((x) => startableMatches(x, query)), [all, query]);
  const typed = query.trim().length > 0;
  const asTeams = shown.filter((x) => x.kind === "team");
  const asProfiles = shown.filter((x) => x.kind === "profile");
  const said = consequence(profiles, teams, profileId, teamId);

  return (
    <Sheet open onClose={onClose} maxHeight="86%">
      <Text className="px-5 pb-2 pt-1 font-narrow text-micro uppercase tracking-[0.18em] text-mute">
        Team or profile
      </Text>

      {searchable(all.length) ? (
        <View className="h-11 flex-row items-center gap-2.5 border-b border-line-soft px-5">
          <Search color={color.mute} size={15} />
          <TextInput
            testID="profile-search"
            value={query}
            onChangeText={setQuery}
            placeholder="Search teams and profiles"
            placeholderTextColor={color.mute}
            selectionColor={color.ember}
            autoCapitalize="none"
            autoCorrect={false}
            /* Deliberately not focused. See the note at the top. */
            className="min-w-0 flex-1 font-sans text-bone"
            style={{ fontSize: size.ui, paddingVertical: 0 }}
          />
        </View>
      ) : null}

      {/* No `flex-1`: this sheet has no definite height of its own — the
          surface is bounded by `maxHeight` and everything inside shrinks to
          fit — so a basis of zero would collapse the list to nothing. The
          rows contribute their height and the scroller gives it back. Same
          shape as `Picker`. */}
      <ScrollView keyboardShouldPersistTaps="handled">
        {!typed ? (
          <Row
            glyph={<UserRound color={color.dim} size={17} />}
            title="Just an agent"
            sub="No profile — a plain workspace"
            on={!profileId && !teamId}
            first
            onPress={() => onPick(null, null)}
          />
        ) : null}

        {asTeams.length > 0 ? <Head text="Teams" /> : null}
        {asTeams.map((x, at) => (
          <Row
            key={`team:${x.id}`}
            /* The lead's engine, because the lead is what starts. `Network`
               when it pins none — the glyph that means a shape of agents,
               which is the one thing a bare `UserRound` here could not say. */
            glyph={
              x.agent ? (
                <AgentMark agent={x.agent as Agent} size={17} tone={color.dim} />
              ) : (
                <Network color={color.dim} size={17} />
              )
            }
            title={x.name}
            sub={x.kind === "team" ? `Led by ${x.lead}` : undefined}
            chip={x.kind === "team" ? `${x.size} agent${x.size === 1 ? "" : "s"}` : undefined}
            on={x.id === teamId}
            /* The `Head` above carries the hairline, so only the row directly
               under it goes without one. */
            first={at === 0}
            onPress={() => onPick(null, x.id)}
          />
        ))}

        {asProfiles.length > 0 ? <Head text="Profiles" /> : null}
        {asProfiles.map((x, at) => (
          <Row
            key={`profile:${x.id}`}
            glyph={
              x.agent ? (
                <AgentMark agent={x.agent as Agent} size={17} tone={color.dim} />
              ) : (
                <UserRound color={color.dim} size={17} />
              )
            }
            title={x.name}
            sub={x.kind === "profile" ? x.does || undefined : undefined}
            /* **`1 agent`, not `can delegate`.** The chip is the other half of
               what the pick commits to, and it is the same question the team
               rows above answer — so it has to be the same unit. A profile
               cannot hand work to anybody whatever its `canDelegate` says: a
               team is what gives one somebody to hand to. The desk draws
               exactly this. */
            chip="1 agent"
            on={x.id === profileId && !teamId}
            first={at === 0}
            onPress={() => onPick(x.id, null)}
          />
        ))}

        {typed && shown.length === 0 ? (
          <Text className="px-5 py-7 text-center font-sans text-meta text-mute">
            Nothing matches “{query.trim()}”.
          </Text>
        ) : null}
      </ScrollView>

      {/* **What the pick will actually start**, above the paragraph about
          what these things are: one is about the choice just made and the
          other is about the feature, and the first is the one somebody is
          holding a thumb over the ↑ to read. Absent before a choice — see the
          note at the top. */}
      {said ? (
        <View className="border-t border-line-soft px-5 pb-1 pt-3">
          <Text className="font-sans text-meta text-bone" style={{ lineHeight: size.meta * 1.6 }}>
            {said}
          </Text>
        </View>
      ) : null}

      <View className={`px-5 pb-1 pt-3 ${said ? "" : "border-t border-line-soft"}`}>
        <Text className="font-sans text-meta text-dim" style={{ lineHeight: size.meta * 1.6 }}>
          You can create agent profiles to divide your work across a team of agents — a designer, an
          engineer, a security advisor, a QA.
          {all.length === 0 ? (
            <Text className="text-mute">
              {" "}
              You have none yet. They are made in the desktop app or the web console.
            </Text>
          ) : null}
        </Text>
      </View>
    </Sheet>
  );
}
