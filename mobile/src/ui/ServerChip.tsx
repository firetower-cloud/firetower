/**
 * Which organisation you are looking at, or — with one — which Firetower.
 *
 * A monogram, in `--color-dim` on `--color-raise`. **Never a colour:** with N
 * of anything the temptation to colour-code is constant, and on a phone
 * taking it would be a legend you can never read — only one is ever on screen,
 * so the colour has nothing to be compared against.
 *
 * **It is the switcher that already exists.** The chip has opened `Servers`
 * from the header since the app shipped; what changes is what it names and
 * what the sheet offers first. With one organisation nothing changes at all:
 * the Firetower's name, its single letter, and the Firetowers sheet.
 *
 * The organisation's mark is two letters (`markOf`), because one is not a
 * mark — *Acme* and *Apex* are both `A`. The Firetowers keep their single
 * letter: re-lettering them would be a change to what somebody with one
 * organisation sees.
 */
import { Pressable, Text, View } from "react-native";
import { markOf } from "~/api/orgs";
import { switchFiretowerFrom, switchOrganisationFrom, WHICH_ORGANISATION } from "~/ui/org-copy";

export function ServerChip({
  name,
  mark,
  reach,
  onPress,
}: {
  /** What it says. Null while `/auth/me` has not answered — see `chipFace`. */
  name: string | null;
  /** `monogram` is the organisation's two letters; `initial` is the
   *  Firetower's one, unchanged. */
  mark: "monogram" | "initial";
  reach: "live" | "unreachable";
  onPress?: () => void;
}) {
  const dark = reach === "unreachable";

  /* **Nothing is named before `/auth/me` answers**, and on a phone that
     window is every cold start. A block rather than a remembered name: the
     registry's organisation name is the installation's and is not where you
     are. */
  if (name === null) {
    return (
      <View
        testID="org-control"
        accessibilityLabel={WHICH_ORGANISATION}
        accessibilityState={{ busy: true }}
        className="flex-row items-center gap-2"
      >
        <View className="h-8 w-8 rounded-md bg-raise opacity-60" />
        <View className="h-3 w-[58px] rounded-sm bg-raise opacity-60" />
      </View>
    );
  }

  return (
    <Pressable
      testID="org-control"
      onPress={onPress}
      accessibilityRole="button"
      accessibilityLabel={(mark === "monogram" ? switchOrganisationFrom : switchFiretowerFrom)(name)}
      className="flex-row items-center gap-2"
      hitSlop={8}
    >
      <View
        className={`h-8 w-8 items-center justify-center rounded-md bg-raise ${dark ? "border border-dashed border-mute" : ""}`}
      >
        <Text className={`font-semibold text-ui ${dark ? "text-mute" : "text-bone"}`}>
          {mark === "monogram" ? markOf(name) : name.slice(0, 1).toUpperCase()}
        </Text>
      </View>
      <Text className={`font-medium text-ui ${dark ? "text-mute" : "text-text"}`}>{name}</Text>
    </Pressable>
  );
}
