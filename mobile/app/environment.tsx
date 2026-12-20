/**
 * What a project starts its sessions with. **A read, and only a read.**
 *
 * The approved prototype draws exactly this screen and titles the pose
 * *reads. no editor.*: a column of facts under the project's name, and then
 * the sentence that settles the scope — "No picker, no toggle, no add row, no
 * remove, and the environment's name links nowhere. The editor does not exist
 * on this surface." `docs/which-surface.md` arrives from the other direction
 * in one line: *"Mobile reads and starts work. It writes no access of any
 * kind."* So there is nothing on this screen to press, and that is the feature
 * rather than an unfinished half of one.
 *
 * ## Why it is sited here
 *
 * The prototype's pose is a project page — `← Ledger rounding` over the facts
 * — and **this client has no project page**. A project exists here in exactly
 * one place: the shelf chip on the home, which opens the picker that files a
 * new workspace into one. That is also the moment the question is live, since
 * what a project starts its sessions with is a thing you want to know *before*
 * you start one; everywhere else it is trivia. So the way in is that picker's
 * own `action` slot — "the way out, for what the list cannot hold", which
 * picks nothing and leaves for another screen, which is what this is.
 *
 * The alternative was a section on `Config`, beside Repositories, where the
 * desk keeps its own Environments list. It was not taken: on this surface the
 * environment's name links nowhere, so that section would be a list of rows
 * that open nothing — and `config.tsx`'s own rule is that *a hard-coded row
 * that opens nothing is a picture of a control*. A list you cannot open and
 * cannot edit is that picture.
 *
 * ## The poses
 *
 * The prototype draws 390 and 669 and says what the other two are: 466 is
 * 390's single column unchanged, because a column of facts has nothing to give
 * up, and 951 is 669's two-column sheet capped at `COLUMN` 640, so it gains
 * margin and nothing else. That split is `band()`'s already — `push` under a
 * 600 pt window is 390 and 466, and `float`/`dock` above it is 669 and 951 —
 * so the label goes beside the value exactly where the prototype puts it and
 * there is no second threshold to keep in step. Nothing docks and nothing
 * floats: there is no second pane here to put anywhere.
 */
import { Pressable, RefreshControl, ScrollView, Text, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { router, useLocalSearchParams } from "expo-router";
import { ChevronLeft } from "lucide-react-native";
import type { Environment, Project, Repo } from "~/api/generated/model";
import { BLEED, useEdges } from "~/ui/edges";
import { COLUMN } from "~/ui/measure";
import { usePose } from "~/ui/pose";
import { useProjects, useRepos } from "~/data";
import { Waiting } from "~/ui/Waiting";
import { useTheme } from "~/design/theme";
import { COPY } from "~/ui/environments/copy";
import { useEnvironments } from "~/ui/environments/feed";
import { landsIn, slugsOf, startsWith } from "~/ui/environments/starts";

export default function EnvironmentScreen() {
  const { color } = useTheme();
  const insets = useSafeAreaInsets();
  const edges = useEdges({ gutter: BLEED });
  const pose = usePose();
  /* **Addressed by the project**, because the project is the subject: an
     environment is shared between several, and which one this project starts
     with is the question the screen is named for. */
  const { project: id } = useLocalSearchParams<{ project: string }>();

  const projects = useProjects();
  const environments = useEnvironments();
  const repos = useRepos();

  const project = projects.data.find((p) => p.id === id) ?? null;
  const waiting = projects.loading || environments.loading;
  const trouble = environments.error ?? projects.error;

  /* The label goes beside the value from 669 up and above it below, which is
     the prototype's own two poses. `band` rather than a threshold of its own —
     see this module's head. */
  const beside = pose.band !== "push";

  return (
    <View className="flex-1 bg-ground" style={edges} onLayout={pose.onLayout}>
      {/* The prototype's `← Ledger rounding`, in this client's own header
          shape: a bare chevron and the subject's name, as
          `workspace/overview.tsx` draws the project a workspace is filed in. */}
      <View className="flex-row items-center gap-1 border-b border-line-soft pb-2 pl-1">
        <Pressable
          testID="back"
          accessibilityRole="button"
          onPress={() => router.back()}
          className="h-10 w-10 items-center justify-center"
          hitSlop={8}
        >
          <ChevronLeft color={color.bone} size={22} />
        </Pressable>
        <View className="min-w-0 flex-1">
          <Text numberOfLines={1} className="font-medium text-title text-bone">
            {project?.name ?? COPY.picker.title}
          </Text>
        </View>
      </View>

      <ScrollView
        contentContainerStyle={{ paddingBottom: insets.bottom + 24, ...COLUMN }}
        refreshControl={
          <RefreshControl
            refreshing={false}
            tintColor={color.mute}
            onRefresh={environments.refetch}
          />
        }
      >
        {/* Four states, and the order is the whole of getting them right.
            Waiting first, because nothing has come back yet and there is
            nothing true to say — *an empty state is a claim, and a claim needs
            something to have come back*. Then whatever went wrong, **before**
            the absence: a project is missing from a list that failed to arrive
            exactly as it is missing from one that arrived without it, and
            saying *That project is not here any more* over a refused request is
            the lie `STYLE.md` says costs the most trust. */}
        {waiting ? (
          <View className="items-center justify-center py-20">
            <Waiting say={COPY.screen.reading} />
          </View>
        ) : trouble ? (
          <Text className="px-5 py-4 font-sans text-ui text-brick">{trouble}</Text>
        ) : !project ? (
          <View className="items-center justify-center py-20">
            <Text className="font-sans text-ui text-mute">{COPY.screen.gone}</Text>
          </View>
        ) : (
          <Facts
            project={project}
            environments={environments.data}
            repos={repos.data}
            beside={beside}
          />
        )}
      </ScrollView>
    </View>
  );
}

/** The column the prototype draws, and nothing beside it. */
function Facts({
  project,
  environments,
  repos,
  beside,
}: {
  project: Project;
  environments: Environment[];
  repos: Repo[];
  beside: boolean;
}) {
  const starts = startsWith(project, environments);

  /* **Not `None`.** The server tells the two apart and refuses a launch rather
     than starting one quietly; see `COPY.picker.unreadable`. */
  if (starts.reads === "unreadable") {
    return (
      <View className="px-5 pt-4" testID="environment-unreadable">
        <Text className="font-sans text-read text-dim">
          {COPY.picker.unreadable}
        </Text>
      </View>
    );
  }

  if (starts.reads === "nothing") {
    return (
      <View className="px-5">
        <Fact label={COPY.picker.title} value={COPY.picker.none} beside={beside} />
      </View>
    );
  }

  const environment = starts.environment;
  const slugs = slugsOf(environment, repos);
  const file = environment.envFile;

  return (
    <View className="px-5" testID="environment-facts">
      <Fact label={COPY.picker.title} value={environment.name} beside={beside} />
      <Fact
        label={COPY.picker.factVariables}
        value={environment.variables.join(", ")}
        mono
        beside={beside}
      />
      {/* **No row when there is no file.** Absence is the state, and a row
          reading *File — none* is a sentence about nothing. The desk's `Sheet`
          leaves it out for the same reason. */}
      {file ? (
        <Fact
          label={COPY.picker.factFile}
          value={landsIn(slugs, file).join("\n")}
          mono
          beside={beside}
        />
      ) : null}
      <Fact
        label={COPY.picker.factRepositories}
        value={slugs.join(", ")}
        mono
        beside={beside}
      />
      <Fact
        label={COPY.picker.factSetup}
        value={environment.setup ?? ""}
        mono
        beside={beside}
      />
    </View>
  );
}

/**
 * One label and what it says.
 *
 * The prototype's `.mrow`, and its `.mrow.wide` from 669 up: a 172 pt label
 * column with the value beside it. Below that they stack, because at 390 a
 * label column leaves the value about fourteen characters.
 *
 * **Nothing here is pressable.** A `Text` and not a `Pressable`, which is the
 * whole of what makes this a read rather than an editor somebody has disabled.
 */
function Fact({
  label,
  value,
  mono,
  beside,
}: {
  label: string;
  value: string;
  mono?: boolean;
  beside: boolean;
}) {
  return (
    <View className={`border-b border-line-soft py-3 ${beside ? "flex-row gap-5" : ""}`}>
      <Text
        className={`font-sans text-meta text-dim ${beside ? "" : "mb-0.5"}`}
        style={beside ? { width: 172, flexShrink: 0 } : undefined}
      >
        {label}
      </Text>
      <Text
        className={`min-w-0 flex-1 ${
          mono ? "font-mono text-code text-text" : "font-sans text-read text-bone"
        }`}
      >
        {value}
      </Text>
    </View>
  );
}
