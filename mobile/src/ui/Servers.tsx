/**
 * Switching, from the monogram in the header.
 *
 * Two questions, one sheet, and which one it opens on depends on whether
 * there is a choice to make. With one organisation — every installation
 * today — this is unchanged: *Firetowers*, the servers this phone knows, and
 * a row to connect another. With more than one it opens on **Organisations**,
 * and the Firetowers are a row under the rule.
 *
 * **The phone keeps the Firetowers row and the desk does not.** It has no
 * title bar, so this sheet is the only place that question has; in a window
 * the title bar asks it and in a browser there is nothing to ask. The row is
 * where it already is — the chip opens it today — and the *You* tab still
 * holds the full list.
 *
 * The monogram is **never a colour**. With N servers the temptation to
 * colour-code them is constant, and on a phone taking it would be a legend
 * you can never read — only one is ever on screen.
 *
 * **Neither list carries a count, for two different reasons.**
 * `docs/mobile.md` specifies the Firetower rows with a waiting count and this
 * file's own header has claimed one since it was written; the rows have never
 * drawn one, and that gap is older than this change and is not touched by it.
 * The organisation rows have no count because nothing in the API can answer
 * *what is waiting for me where I am not* **within** one Firetower — which is
 * why the line under them says what switching does not do instead.
 */
import { useState } from "react";
import { Pressable, Text, View } from "react-native";
import { router } from "expo-router";
import { Check, ChevronRight, Plus, Server } from "lucide-react-native";
import { markOf, useOrgs, type Org } from "~/api/orgs";
import { choose, useServer } from "~/native/current";
import { servers } from "~/native/servers";
import { Sheet } from "~/ui/Sheet";
import * as copy from "~/ui/org-copy";
import { useTheme } from "~/design/theme";
import { size } from "~/design/tokens.generated";

export function Servers({ onClose }: { onClose: () => void }) {
  const { chrome } = useOrgs();
  /* The organisations page is the one with the choice on it, so it is the
     one that opens — unless there is no choice, which is every installation
     with one organisation and is also the state this sheet shipped in. */
  const [page, setPage] = useState<"orgs" | "firetowers">(chrome.at === "here" ? "orgs" : "firetowers");

  return (
    <Sheet open onClose={onClose}>
      {page === "orgs" && chrome.at === "here" ? (
        <Organisations here={chrome.here} orgs={chrome.orgs} onFiretowers={() => setPage("firetowers")} />
      ) : (
        <Firetowers onClose={onClose} />
      )}
    </Sheet>
  );
}

/** Your role there, in words. Both are shown; neither goes unsaid. */
const roleWord = (role: string) => (role === "admin" ? copy.ROLE.admin : copy.ROLE.member);

function Organisations({ here, orgs, onFiretowers }: { here: Org; orgs: Org[]; onFiretowers: () => void }) {
  const { color } = useTheme();
  const { pending, trouble, stale, switchTo } = useOrgs();
  const known = servers();

  /* A membership the server has just refused leaves the list. The row going
     is the showing; the line under it is the saying. */
  const offered = orgs.filter((o) => !(trouble?.kind === "gone" && trouble.org === o.name));

  return (
    <View testID="org-menu">
      <View className="px-5 pb-3.5 pt-3">
        <Text className="font-medium text-title text-bone">{copy.ORGANISATIONS}</Text>
      </View>

      {offered.map((o) => {
        const current = o.id === here.id;
        const busy = pending === o.id;
        const dim = (!!pending && !busy) || stale;
        return (
          <Pressable
            key={o.id}
            testID={`org-menu-row-${o.id}`}
            disabled={dim}
            onPress={() => !current && switchTo(o)}
            className={`min-h-[56px] flex-row items-start gap-3.5 px-5 py-2.5 active:bg-raise ${dim ? "opacity-50" : ""}`}
            android_ripple={{ color: color.raise }}
          >
            <View className="mt-px h-8 w-8 items-center justify-center rounded-md bg-raise">
              <Text className="font-semibold text-meta text-dim">{markOf(o.name)}</Text>
            </View>
            <View className="min-w-0 flex-1">
              <Text numberOfLines={1} className="font-sans text-text" style={{ fontSize: size.title }}>
                {o.name}
                {current ? <Text className="text-mute">{copy.YOU_ARE_HERE}</Text> : null}
              </Text>
              <Text numberOfLines={1} className="font-sans text-meta text-mute">
                {busy ? copy.SWITCHING : roleWord(o.role)}
              </Text>
            </View>
            {current ? <Check color={color.mute} size={18} /> : null}
          </Pressable>
        );
      })}

      <Foot trouble={trouble} stale={stale} />

      <View className="my-2 h-px bg-line-soft" />

      {/* **The phone keeps this row.** It has no title bar, so the sheet is
          the only place "which Firetower" has. */}
      <Pressable
        testID="org-menu-firetowers"
        onPress={onFiretowers}
        className="min-h-[56px] flex-row items-start gap-3.5 px-5 py-2.5 active:bg-raise"
        android_ripple={{ color: color.raise }}
      >
        <View className="h-8 w-8 items-center justify-center">
          <Server color={color.mute} size={20} />
        </View>
        <View className="min-w-0 flex-1">
          <Text numberOfLines={1} className="font-sans text-text" style={{ fontSize: size.title }}>
            {copy.FIRETOWERS}
          </Text>
          <Text className="font-sans text-meta text-mute">{copy.connected(known.length)}</Text>
        </View>
        <ChevronRight color={color.mute} size={18} />
      </Pressable>
    </View>
  );
}

/**
 * The one line under the list.
 *
 * A refusal, a Firetower that is not answering, or the fact that the activity
 * counts were going to show instead of say. Never two at once.
 */
function Foot({ trouble, stale }: { trouble: ReturnType<typeof useOrgs>["trouble"]; stale: boolean }) {
  if (trouble?.kind === "gone") {
    return (
      <Text testID="org-menu-error" className="px-5 pt-1 pb-1 font-sans text-meta text-text">
        {copy.noLongerAMember(trouble.org)}
      </Text>
    );
  }
  /* `stale` as well as the refusal: the rows are last known either way, and
     a note about what switching does not do, over rows that cannot be
     switched to, answers a question nobody can ask. */
  if (stale || trouble?.kind === "unreachable") {
    return (
      <Text testID="org-menu-error" className="px-5 pt-1 pb-1 font-sans text-meta text-mute">
        {copy.UNREACHABLE}
      </Text>
    );
  }
  return (
    <Text testID="org-menu-note" className="px-5 pt-1 pb-1 font-sans text-meta text-mute">
      {copy.RUNNING_CARRIES_ON}
    </Text>
  );
}

/** The Firetowers this phone knows, exactly as the sheet has always drawn
 *  them. */
function Firetowers({ onClose }: { onClose: () => void }) {
  const { color } = useTheme();
  const here = useServer();
  const all = servers();

  return (
    <>
      <View className="px-5 pb-3.5 pt-3">
        <Text className="font-medium text-title text-bone">{copy.FIRETOWERS}</Text>
        <Text className="mt-0.5 font-sans text-meta text-dim">Only the current one holds a socket.</Text>
      </View>

      {all.map((s) => {
        const current = s.serverId === here?.serverId;
        return (
          <Pressable
            key={s.serverId}
            testID={`server-${s.serverId}`}
            onPress={() => {
              if (!current) choose(s.serverId);
              onClose();
            }}
            className="min-h-[54px] flex-row items-center gap-3.5 px-5 active:bg-raise"
            android_ripple={{ color: color.raise }}
          >
            <View className="h-[26px] w-[26px] items-center justify-center rounded-md bg-raise">
              <Text className="font-semibold text-meta text-dim">{s.org.slice(0, 1).toUpperCase()}</Text>
            </View>
            <Text numberOfLines={1} className="min-w-0 flex-1 font-sans text-text" style={{ fontSize: size.title }}>
              {s.org}
            </Text>
            {current ? <Check color={color.mute} size={18} /> : null}
          </Pressable>
        );
      })}

      <View className="my-2 h-px bg-line-soft" />

      <Pressable
        testID="connect-another"
        onPress={() => {
          onClose();
          router.push("/connect");
        }}
        className="min-h-[54px] flex-row items-center gap-3.5 px-5 active:bg-raise"
        android_ripple={{ color: color.raise }}
      >
        <Plus color={color.text} size={20} />
        <Text className="font-sans text-text" style={{ fontSize: size.title }}>
          Connect a Firetower
        </Text>
      </Pressable>
    </>
  );
}
