/**
 * Signed in, and in no organisation.
 *
 * **The phone's half of the desk's door, and it is the smaller half on
 * purpose.** Signing up and paying for an organisation are web-only for now,
 * so there is nothing to press here: the only way into an organisation from
 * this surface is somebody inviting you. `NO_ORGANISATION` and
 * `askForAnInvitation` are the two sentences for exactly that state, and the
 * desk draws them too — on any deployment that sells nothing, which is every
 * self-hosted one.
 *
 * `OrgRevoked`'s shape, and its reasoning carries unchanged: it takes the
 * whole screen, tab bar and all, because every destination behind those tabs
 * reads from an organisation and every one of those reads is refused.
 *
 * **It is not `OrgRevoked`.** That surface names the organisation that went,
 * and there is nothing here to name — nobody was removed from anything.
 * `orgChrome` keeps the two apart, and asks `gone` first.
 */
import { useMutation } from "@tanstack/react-query";
import { Pressable, Text, View } from "react-native";
import { useLogout } from "~/api/generated/auth/auth";
import { currentServer } from "~/native/current";
import { forget } from "~/native/servers";
import { useEdges } from "~/ui/edges";
import { READING } from "~/ui/measure";
import * as copy from "~/ui/org-copy";
import { size } from "~/design/tokens.generated";

export function NoOrganisation({ email }: { email: string }) {
  const edges = useEdges();
  const logout = useLogout();

  /* `OrgRevoked`'s own act, and the same order: the session is revoked on
     the server first, then this phone forgets the connection. A refusal on
     the way out is swallowed. Nothing navigates afterwards — `forget` empties
     the registry and `(tabs)/_layout` is what sends somebody with no
     Firetower to `/connect`. */
  const leave = useMutation({
    mutationFn: async () => {
      await logout.mutateAsync(undefined as never).catch(() => {});
      const here = currentServer();
      if (here) forget(here.serverId);
    },
  });

  return (
    <View className="flex-1 bg-ground" style={edges}>
      <View className="pt-11" style={READING}>
        <Text
          testID="org-unplaced"
          className="font-medium text-bone"
          style={{ fontSize: size.display, lineHeight: size.display * 1.2 }}
        >
          {copy.NO_ORGANISATION}
        </Text>
        <Text
          testID="org-unplaced-wait"
          className="mt-2.5 font-sans text-dim"
          style={{ fontSize: size.body, lineHeight: size.body * 1.6 }}
        >
          {copy.askForAnInvitation(email)}
        </Text>
        <Pressable
          testID="org-unplaced-signout"
          onPress={() => leave.mutate()}
          disabled={leave.isPending}
          style={{ height: 52 }}
          className="mt-6 items-center justify-center rounded-xl bg-bone"
        >
          <Text className="font-semibold text-ui text-ground">{copy.SIGN_OUT}</Text>
        </Pressable>
      </View>
    </View>
  );
}
