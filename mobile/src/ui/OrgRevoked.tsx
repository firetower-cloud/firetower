/**
 * What replaces the app when the membership behind it ends.
 *
 * The heading names the organisation that went, and under it the ones you are
 * still in, pressable. With none left there is one control.
 *
 * **It takes the whole screen, tab bar and all, where the prototype draws it
 * inside the tabs.** That is a deliberate difference and it is the phone's
 * shape rather than the design's: every destination behind those five tabs
 * reads from the organisation that has gone and every one of those reads is
 * refused now, so a tab bar here would be five ways to a refusal. The desk
 * keeps its rail for the opposite reason — the control at the top of it is
 * what this surface is explaining, and a phone has no equivalent to keep.
 */
import { useMutation } from "@tanstack/react-query";
import { Pressable, Text, View } from "react-native";
import { useLogout } from "~/api/generated/auth/auth";
import { markOf, useOrgs, type Org } from "~/api/orgs";
import { currentServer } from "~/native/current";
import { forget } from "~/native/servers";
import { useEdges } from "~/ui/edges";
import { READING } from "~/ui/measure";
import * as copy from "~/ui/org-copy";
import { useTheme } from "~/design/theme";
import { size } from "~/design/tokens.generated";

/** Your role there, in words. Both are shown; neither goes unsaid. */
const roleWord = (role: string) => (role === "admin" ? copy.ROLE.admin : copy.ROLE.member);

export function OrgRevoked({ lost, others }: { lost: Org; others: Org[] }) {
  const { color } = useTheme();
  const edges = useEdges();
  const { pending, switchTo } = useOrgs();
  const logout = useLogout();

  /**
   * Signing out, which this client has not had before.
   *
   * The *You* tab's long press on a server row calls `forget` alone — the
   * token is dropped here and the server is never told. That is forgetting
   * rather than signing out, and the one control left on this surface says
   * *Sign out*, so it means what it says on the desk: the session is revoked
   * first, then this phone forgets the connection. A refusal on the way out
   * is swallowed, because a token the server has already stopped accepting
   * is one of the cases this is used in.
   *
   * Nothing navigates afterwards. `forget` empties the registry, `Fleet`
   * drops the provider under it, and `(tabs)/_layout` is what sends somebody
   * with no Firetower to `/connect` — one answer to that question rather than
   * two that could disagree.
   */
  const leave = useMutation({
    mutationFn: async () => {
      await logout.mutateAsync(undefined as never).catch(() => {});
      const here = currentServer();
      if (here) forget(here.serverId);
    },
  });

  return (
    <View className="flex-1 bg-ground" style={edges}>
      {/* `READING`, which is the prototype's 560 by another name: this is
          prose and one control, not a panel. */}
      <View className="pt-11" style={READING}>
        <Text
          className="font-medium text-bone"
          style={{ fontSize: size.display, lineHeight: size.display * 1.2 }}
        >
          {copy.noLongerAMember(lost.name)}
        </Text>

        {others.length === 0 ? (
          <View testID="org-none">
            <Text
              className="mt-2.5 font-sans text-dim"
              style={{ fontSize: size.body, lineHeight: size.body * 1.6 }}
            >
              {copy.NO_OTHER_ORGANISATION}
            </Text>
            <Pressable
              testID="org-revoked-signout"
              onPress={() => leave.mutate()}
              disabled={leave.isPending}
              style={{ height: 52 }}
              className="mt-6 items-center justify-center rounded-xl bg-bone"
            >
              <Text className="font-semibold text-ui text-ground">{copy.SIGN_OUT}</Text>
            </Pressable>
          </View>
        ) : (
          <View testID="org-revoked">
            <Text className="mb-1 mt-[26px] font-sans text-meta text-mute">
              {copy.YOUR_OTHER_ORGANISATIONS}
            </Text>
            <View testID="org-revoked-others" className="-mx-3">
              {others.map((o) => {
                const busy = pending === o.id;
                const dim = !!pending && !busy;
                return (
                  <Pressable
                    key={o.id}
                    testID={`org-menu-row-${o.id}`}
                    disabled={dim}
                    onPress={() => switchTo(o)}
                    className={`min-h-[56px] flex-row items-start gap-3.5 px-3 py-2.5 active:bg-raise ${dim ? "opacity-50" : ""}`}
                    android_ripple={{ color: color.raise }}
                  >
                    <View className="mt-px h-8 w-8 items-center justify-center rounded-md bg-raise">
                      <Text className="font-semibold text-meta text-dim">{markOf(o.name)}</Text>
                    </View>
                    <View className="min-w-0 flex-1">
                      <Text numberOfLines={1} className="font-sans text-text" style={{ fontSize: size.title }}>
                        {o.name}
                      </Text>
                      <Text numberOfLines={1} className="font-sans text-meta text-mute">
                        {busy ? copy.SWITCHING : roleWord(o.role)}
                      </Text>
                    </View>
                  </Pressable>
                );
              })}
            </View>
          </View>
        )}
      </View>
    </View>
  );
}
