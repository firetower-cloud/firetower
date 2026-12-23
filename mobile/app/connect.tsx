/**
 * Connecting this phone to a Firetower.
 *
 * ## It opens on the cloud, and the address is one press away
 *
 * The owner's words: *by default assume we connect to Firetower Cloud, and
 * have a button "Using self hosted Firetower?" which lands to the old one.*
 * So there are two ways in and the common one is first — [`CloudDoor`] is
 * what this draws, and [`SelfHosted`] is the one press to [`Where`].
 *
 * **The old one is the old one.** Everything from [`Where`] onwards is
 * untouched: the same field, the same placeholder, the same probe, the same
 * password form on the other side. `e2e/connect.yaml` drives the whole of
 * it against a real server and differs from the flow that shipped by one
 * tap, which is the shape of the claim *no regression for self-hosters*
 * and the reason it is a flow rather than a sentence.
 *
 * This replaced a screen that could not be got past at all. The hosted
 * product stands `FIRETOWER_AUTH_METHODS=code,google` and holds no
 * passwords; the phone opened every door at the password form, so it drew a
 * username field over a server that issues no usernames. The line that did
 * it is named where it was fixed, in [`Who`].
 *
 * ## Two questions, where the address is the first of them
 *
 * **Where** it is, and **who you are there** — asked in order and never at
 * the same time, because only the first has an answer that is the same for
 * everybody at a company, and because knowing the answer to the first is
 * what lets the client tell you *whose* Firetower you are about to hand a
 * password to.
 *
 * One field takes the address. Not a code: a code carries no address, and a
 * fleet of self-hosted servers has nowhere to look one up that would not be a
 * hosted service holding every install's whereabouts — which is the thing this
 * architecture exists to avoid. **The cloud is not an exception to that**,
 * which is worth being exact about: it is the one address this app knows
 * because it *is* the hosted service, and it is reached through the same
 * `reach` as any other. See `api/probe.ts`'s `CLOUD`.
 *
 * ## What a phone adds
 *
 * **It says when an address is not encrypted.** A great many installs are
 * `http://192.168.1.40:4400` or a Tailscale name, and both platforms block
 * cleartext by default; the app allows it deliberately, so it owes you the
 * fact. Said in `--color-dim` and never as an error — an unencrypted address
 * on a mesh VPN is a normal way to run this, not a mistake.
 *
 * **The keyboard is part of the layout.** The field, the button and the notice
 * ride above it rather than being covered by it.
 */
import { useCallback, useEffect, useState } from "react";
import { ActivityIndicator, Platform, Pressable, Text, TextInput, View } from "react-native";
import { LEDE_GUTTER, useEdges } from "~/ui/edges";
import { KeyboardAwareScrollView } from "react-native-keyboard-controller";
import { router } from "expo-router";
import * as Linking from "expo-linking";
import { ArrowRight, CircleSlash2, Lock, MailCheck, ShieldOff } from "lucide-react-native";
import Svg, { Path } from "react-native-svg";
import { CLOUD, cleartext, firetowerId, reach, type Bootstrap } from "~/api/probe";
import { APP_LANDING, throughTheBrowser } from "~/api/google";
import {
  again,
  answer,
  answerACode,
  answerFirstCode,
  anotherCode,
  askForACode,
  askForAFirstCode,
  AT_THE_ADDRESS,
  AT_THE_DOOR,
  AT_THE_PASSWORD,
  atTheDoor,
  canSetUpAnAccount,
  chooseFirstPassword,
  claimGoogle,
  DIGITS,
  digits,
  knock,
  landedFromGoogle,
  minutes,
  onward,
  pastThePassword,
  settingUp,
  signsInWithACode,
  signsInWithGoogle,
  startGoogle,
  type Door,
} from "~/api/signin";
import {
  ANOTHER_CODE,
  ANOTHER_CODE_SENT,
  AT_LEAST,
  BACK_TO_PASSWORD,
  BACK_TO_SIGN_IN,
  BY_CONTINUING,
  CHECK_YOUR_EMAIL,
  CHOOSE_THIS_PASSWORD,
  CHOOSE_YOUR_PASSWORD,
  CODE_FIELD,
  CODE_SENT,
  codeMaybeSent,
  CONFIRM_THIS_ADDRESS,
  CONNECT_TO_IT,
  CONTINUE_WITH_GOOGLE,
  EMAIL_FIELD,
  EMAIL_PLACEHOLDER,
  FIRST_TIME_HERE,
  NO_ADDRESS_HERE,
  NO_CLOUD,
  NOTHING_SENT,
  OR,
  PASSWORD_AGAIN,
  PASSWORD_FIELD,
  PRIVACY_POLICY,
  RUN_ANY_CODING_AGENT,
  SEND_A_CODE,
  SENDING,
  SET_UP_YOUR_ACCOUNT,
  sentTo,
  SIGN_IN,
  SIGN_IN_TO_FIRETOWER,
  TERMS,
  THE_SAME_AGAIN,
  triesLeft,
  USE_A_DIFFERENT_ADDRESS,
  USING_SELF_HOSTED,
  weSentACodeTo,
} from "~/ui/signin-copy";
import { remember, servers } from "~/native/servers";
import { Mark } from "~/ui/Mark";
import { ReplacePassword } from "~/ui/ReplacePassword";
import { READING } from "~/ui/measure";
import { radius, size } from "~/design/tokens.generated";
import { useTheme } from "~/design/theme";

/** Where somebody with no Firetower yet goes to get one. */
const DOCS = "https://usefiretower.com/docs";

/* What *By continuing* is about. The desk's two anchors, as addresses: the
   same pages, opened in the phone's browser rather than navigated to. */
const TERMS_URL = "https://usefiretower.com/terms";
const PRIVACY_URL = "https://usefiretower.com/privacy";

type Stage =
  /** Asking Firetower Cloud what it offers, which is where this opens. */
  | { at: "finding-cloud" }
  /** It did not answer. The address field is still right there. */
  | { at: "no-cloud"; detail: string }
  | { at: "where" }
  | { at: "reaching" }
  | { at: "unreachable"; typed: string; detail: string }
  | { at: "wrong"; typed: string; detail: string }
  | { at: "who"; url: string; boot: Bootstrap; cloud?: boolean }
  // The password was right and is temporary. A third question, after where and
  // who: nothing is stored, because a server this phone cannot yet use is not
  // a server this phone has been connected to.
  | { at: "locked"; url: string; boot: Bootstrap; user: string };

export default function Connect() {
  const { color } = useTheme();
  const edges = useEdges({ gutter: LEDE_GUTTER, top: 24, bottom: 24 });
  const [typed, setTyped] = useState("");
  /**
   * **Firetower Cloud, not the address field.**
   *
   * The owner's words: *by default assume we connect to Firetower Cloud*. An
   * address is the right first question for somebody who runs their own
   * server and the wrong one for everybody else, and the balance of who is
   * holding a phone has moved. [`Where`] is one press away and is unchanged
   * — see the note on the link that reaches it.
   */
  const [stage, setStage] = useState<Stage>({ at: "finding-cloud" });

  const find = async (address: string) => {
    setStage({ at: "reaching" });
    const found = await reach(address);
    if (!found.ok) {
      setStage({
        at: found.why === "unreachable" ? "unreachable" : "wrong",
        typed: address,
        detail: found.detail,
      });
      return;
    }
    setStage({ at: "who", url: found.url, boot: found.at });
  };

  /**
   * Ask the cloud what it offers, the same way any other Firetower is asked.
   *
   * **Nothing about the door is assumed here**, which is what keeps this one
   * screen rather than two implementations. `/bootstrap` answers `authModes`
   * and `atTheDoor` reads them, so the day the hosted product offers
   * something else the phone draws it without being changed — and the
   * lockout this fixes was exactly a client that had decided in advance what
   * the far side would ask for.
   */
  const findCloud = useCallback(async () => {
    setStage({ at: "finding-cloud" });
    const found = await reach(CLOUD);
    if (!found.ok) return setStage({ at: "no-cloud", detail: found.detail });
    setStage({ at: "who", url: found.url, boot: found.at, cloud: true });
  }, []);

  useEffect(() => {
    void findCloud();
  }, [findCloud]);

  return (
    <KeyboardAwareScrollView
      /* Enough for the button *under* the field, not just the field. The
         library lifts whatever has focus; the primary action is below it, and
         a Connect button hidden behind the keyboard is a dead end on a screen
         whose entire job is one action.
         
         iOS needed more than Android did: the same 104 left the button sitting
         exactly on the keyboard's top edge, which is reachable and looks like
         a mistake. Sized to clear the button and leave a gap under it. */
      bottomOffset={132}
      style={{ flex: 1, backgroundColor: color.ground }}
      contentContainerStyle={{
        flexGrow: 1,
        justifyContent: "center",
        ...edges,
        ...READING,
      }}
      keyboardShouldPersistTaps="handled"
    >
      {stage.at === "finding-cloud" ? (
        <View className="items-center">
          <ActivityIndicator color={color.mute} />
          {/* **The self-hosted way out is drawn here too**, because this is
              the screen somebody on a mesh VPN with no internet is looking
              at while a request they do not care about times out. A six
              second wait with nothing to press is a dead end for exactly
              the person this release must not regress. */}
          <SelfHosted onPress={() => setStage({ at: "where" })} />
        </View>
      ) : stage.at === "no-cloud" ? (
        <View>
          <View className="items-center">
            <CircleSlash2 color={color.mute} size={26} />
            <Text className="mt-4 text-center font-medium text-title text-bone">{NO_CLOUD}</Text>
            <Text className="mt-3 text-center font-mono text-micro text-mute">
              {stage.detail}
            </Text>
          </View>
          <Primary label="Try again" onPress={() => void findCloud()} />
          <SelfHosted onPress={() => setStage({ at: "where" })} />
        </View>
      ) : stage.at === "where" ? (
        <Where typed={typed} onTyped={setTyped} onGo={() => find(typed)} />
      ) : stage.at === "reaching" ? (
        <View className="items-center">
          <ActivityIndicator color={color.mute} />
          <Text className="mt-4 text-center font-sans text-read text-dim">
            Looking for a Firetower at {typed}…
          </Text>
        </View>
      ) : stage.at === "unreachable" ? (
        <NoRoute
          typed={stage.typed}
          detail={stage.detail}
          onRetry={() => find(stage.typed)}
          onBack={() => setStage({ at: "where" })}
        />
      ) : stage.at === "wrong" ? (
        <NotOne
          typed={stage.typed}
          detail={stage.detail}
          onBack={() => setStage({ at: "where" })}
        />
      ) : stage.at === "locked" ? (
        <ReplacePassword
          url={stage.url}
          username={stage.user}
          retryLabel="Sign in again"
          onRetry={() => setStage({ at: "who", url: stage.url, boot: stage.boot })}
          onBack={() => setStage({ at: "where" })}
          backLabel="Use a different address"
        />
      ) : (
        <Who
          url={stage.url}
          boot={stage.boot}
          cloud={!!stage.cloud}
          /* **Two ways out of one screen, and never both.** From the cloud
             the alternative is the server you run yourself; from an address
             you typed it is a different address. `Not this server` on the
             cloud would be a control that goes back to the screen it came
             from, which is this one. */
          onBack={stage.cloud ? undefined : () => setStage({ at: "where" })}
          onSelfHosted={stage.cloud ? () => setStage({ at: "where" }) : undefined}
          onLocked={(user) => setStage({ at: "locked", url: stage.url, boot: stage.boot, user })}
          onIn={(token, user) => {
            /* **Which Firetower this is, and it is no longer an organisation
               id.** See `api/probe.ts`'s `firetowerId`. The registry field
               keeps its name because the rows already on this phone do. */
            const serverId = firetowerId(stage.boot, stage.url, servers());
            remember(
              {
                url: stage.url,
                serverId,
                org: stage.boot.organization ?? stage.url.replace(/^https?:\/\//, ""),
                user,
                addedAt: new Date().toISOString(),
              },
              token,
            );
            router.replace("/");
          }}
        />
      )}
    </KeyboardAwareScrollView>
  );
}

function Field(props: React.ComponentProps<typeof TextInput>) {
  const { color } = useTheme();
  const [on, setOn] = useState(false);
  return (
    <TextInput
      {...props}
      onFocus={() => setOn(true)}
      onBlur={() => setOn(false)}
      placeholderTextColor={color.mute}
      selectionColor={color.ember}
      autoCapitalize="none"
      autoCorrect={false}
      style={[
        {
          borderWidth: 1,
          borderColor: on ? color["slate-deep"] : color.line,
          backgroundColor: color.panel,
          borderRadius: 12,
          paddingHorizontal: 16,
          paddingVertical: 14,
          color: color.bone,
          fontSize: size.read,
        },
        props.style,
      ]}
    />
  );
}

function Primary({
  label,
  onPress,
  disabled,
  busy,
}: {
  label: string;
  onPress: () => void;
  disabled?: boolean;
  busy?: boolean;
}) {
  const { color } = useTheme();
  return (
    <Pressable
      onPress={onPress}
      disabled={disabled || busy}
      className={`mt-3 h-13 flex-row items-center justify-center gap-2 rounded-action ${
        disabled ? "bg-raise" : "bg-bone"
      }`}
      style={{ height: 52 }}
    >
      {busy ? (
        <ActivityIndicator color={color.ground} />
      ) : (
        <>
          <Text className={`font-semibold text-title ${disabled ? "text-mute" : "text-ground"}`}>
            {label}
          </Text>
          <ArrowRight color={disabled ? color.mute : color.ground} size={17} />
        </>
      )}
    </Pressable>
  );
}

/**
 * The way to the address screen, from anywhere the cloud is the question.
 *
 * **The mirror of *You don't have a Firetower yet? Self host one***, which
 * is still under the address field this leads to. The two are one control
 * pointing opposite ways, so everything about them is the same: a muted
 * question, the action in `--color-slate` with a rule under it, and the
 * whole line as the target rather than the two words — `STYLE.md` puts the
 * floor for anything tappable at 44pt and there is nothing else on the line
 * to hit by accident.
 *
 * **It is drawn on all four cloud screens**, which is deliberate rather than
 * thorough: the self-hoster must never be more than one press from the
 * address field, including while the cloud is being asked and including
 * when it did not answer. A phone on a mesh VPN with no route to the
 * internet is a supported way to run this.
 */
function SelfHosted({ onPress }: { onPress: () => void }) {
  return (
    <Pressable
      testID="self-hosted"
      onPress={onPress}
      className="mt-4 min-h-[44px] items-center justify-center"
    >
      <Text className="text-center font-sans text-meta text-mute">
        {USING_SELF_HOSTED}{" "}
        <Text className="font-medium text-slate underline">{CONNECT_TO_IT}</Text>
      </Text>
    </Pressable>
  );
}

/**
 * Google's mark, as their brand guidelines require it: the four-colour G,
 * unmodified, beside the words *Continue with Google*.
 *
 * Drawn rather than taken from `lucide-react-native`, which has no brand
 * marks and should not — a lucide glyph recoloured to look like this would
 * be a trademark we drew ourselves. The same four paths as the desk's
 * `ui/CloudSignIn.tsx`, through `react-native-svg` instead of the DOM.
 */
function GoogleMark() {
  return (
    <Svg width={16} height={16} viewBox="0 0 48 48">
      <Path
        fill="#4285F4"
        d="M45.1 24.5c0-1.6-.1-3.1-.4-4.5H24v8.5h11.8c-.5 2.7-2 5-4.4 6.6v5.5h7.1c4.1-3.8 6.6-9.4 6.6-16.1z"
      />
      <Path
        fill="#34A853"
        d="M24 46c6 0 11-2 14.6-5.4l-7.1-5.5c-2 1.3-4.5 2.1-7.5 2.1-5.8 0-10.6-3.9-12.4-9.1H4.3v5.7C7.9 41 15.4 46 24 46z"
      />
      <Path
        fill="#FBBC05"
        d="M11.6 28.1c-.4-1.3-.7-2.7-.7-4.1s.3-2.8.7-4.1v-5.7H4.3C2.8 17.1 2 20.4 2 24s.8 6.9 2.3 9.8l7.3-5.7z"
      />
      <Path
        fill="#EA4335"
        d="M24 10.8c3.3 0 6.2 1.1 8.5 3.3l6.3-6.3C35 4.3 30 2 24 2 15.4 2 7.9 7 4.3 14.2l7.3 5.7c1.8-5.2 6.6-9.1 12.4-9.1z"
      />
    </Svg>
  );
}

/**
 * Two questions, asked in order and never at the same time.
 *
 * **Where it is**, then **who you are there** — and only the first has an
 * answer that is the same for everybody at a company. Knowing it is what lets
 * the app name *whose* Firetower you are about to hand a password to, because
 * `/bootstrap` is unauthenticated and answers with the organisation before
 * anybody types.
 *
 * Said once at the top rather than numbered on every screen: the content
 * already says which one you are on, and a step counter repeated six times is
 * chrome pretending to be progress.
 */
function Steps({ on }: { on: 0 | 1 }) {
  const { color } = useTheme();
  return (
    <View className="mb-7 flex-row items-center gap-1.5">
      {[0, 1].map((n) => (
        <View
          key={n}
          className="h-[3px] w-[22px] rounded-sm"
          style={{ backgroundColor: n <= on ? color.settling : color.line }}
        />
      ))}
      <Text className="ml-1 font-sans text-meta text-mute">
        {on ? "Who you are" : "Where it is"}
      </Text>
    </View>
  );
}

function Where({
  typed,
  onTyped,
  onGo,
}: {
  typed: string;
  onTyped: (v: string) => void;
  onGo: () => void;
}) {
  const { color } = useTheme();
  const plain = typed.trim().length > 0 && cleartext(`http://${typed}`) && !/^https:/i.test(typed);

  return (
    <View>
      <Steps on={0} />
      <View className="mb-8 items-center">
        <View className="h-14 w-14 items-center justify-center rounded-plate border border-line bg-raise">
          <Mark size={30} />
        </View>
        <Text className="mt-5 font-semibold text-display text-bone">Connect to a Firetower</Text>
        {/* **The paragraph that sat here is gone, and nothing replaces it.**
            It argued the architecture — why there is no join code, and where
            one would have to be looked up. That is a good argument and it is
            still written down, at the top of this file; it is not what
            somebody holding a phone in front of an empty field needs read to
            them. The field’s own placeholder shows the shape of an address,
            which is the whole of the instruction. */}
      </View>

      <Field
        testID="address"
        autoFocus
        value={typed}
        onChangeText={onTyped}
        onSubmitEditing={() => typed.trim() && onGo()}
        returnKeyType="go"
        keyboardType="url"
        placeholder="ft-e1.tail9c2b.ts.net"
        style={{ textAlign: "center", fontFamily: "JetBrainsMono_400Regular" }}
      />

      <Primary label="Connect" onPress={onGo} disabled={!typed.trim()} />

      {/* **Somewhere to go when the answer to “where is it” is “nowhere
          yet”.** The line this replaces — *nothing is sent until this reaches
          a server you named* — reassured somebody who had already decided to
          type an address, which is not who is stuck on this screen. The
          `http` notice below still says the security half, and says it on the
          one input where it is actually true.

          The whole line is the target rather than the two words: `STYLE.md`
          puts the floor for anything tappable at 44pt, the words are about 20
          of it, and there is nothing else on this line to hit by accident.
          The words still carry the link’s own colour and rule, because a
          target you cannot see is not an affordance. */}
      <Pressable
        testID="self-host"
        onPress={() => void Linking.openURL(DOCS).catch(() => {})}
        className="mt-4 min-h-[44px] items-center justify-center"
      >
        <Text className="text-center font-sans text-meta text-mute">
          You don’t have a Firetower yet?{" "}
          <Text className="font-medium text-slate underline">Self host one</Text>
        </Text>
      </Pressable>

      {plain ? (
        <View className="mt-4 flex-row items-start gap-2 rounded-xl border border-line bg-panel px-4 py-3">
          <View className="pt-0.5">
            <ShieldOff color={color.dim} size={14} />
          </View>
          <Text className="flex-1 font-sans text-meta text-dim">
            If this answers over <Text className="font-mono text-meta text-text">http</Text>, the
            connection is not encrypted. That is normal on a mesh VPN and on your own network,
            and the app allows it — it is worth knowing rather than being stopped for.
          </Text>
        </View>
      ) : null}
    </View>
  );
}

/** The state the design predicts is the common one, written as what to do
    rather than what went wrong. */
function NoRoute({
  typed,
  detail,
  onRetry,
  onBack,
}: {
  typed: string;
  detail: string;
  onRetry: () => void;
  onBack: () => void;
}) {
  const { color } = useTheme();
  return (
    <View>
      <View className="items-center">
        <CircleSlash2 color={color.mute} size={26} />
        <Text className="mt-4 text-center font-medium text-title text-bone">
          No route to {typed}
        </Text>
        <Text className="mt-2 text-center font-sans text-read text-dim">
          A Firetower is never on the public internet, so this phone reaches one over your mesh
          VPN.
        </Text>
      </View>

      <View className="mt-5 gap-2 rounded-xl border border-line bg-panel px-4 py-4">
        <Text className="font-sans text-meta text-dim">Is Tailscale on, and signed in?</Text>
        <Text className="font-sans text-meta text-dim">Has this phone been shared the node?</Text>
        <Text className="font-sans text-meta text-dim">
          Is the address right — a name, not an IP behind a firewall?
        </Text>
      </View>

      <Text className="mt-3 text-center font-mono text-micro text-mute">{detail}</Text>

      <View className="mt-5 flex-row gap-2">
        <Pressable
          onPress={onBack}
          style={{ height: 52 }}
          className="flex-1 items-center justify-center rounded-xl border border-line bg-raise"
        >
          <Text className="font-medium text-ui text-text">Change it</Text>
        </Pressable>
        <Pressable
          onPress={onRetry}
          style={{ height: 52 }}
          className="flex-1 items-center justify-center rounded-xl bg-bone"
        >
          <Text className="font-semibold text-ui text-ground">Try again</Text>
        </Pressable>
      </View>
    </View>
  );
}

function NotOne({ typed, detail, onBack }: { typed: string; detail: string; onBack: () => void }) {
  const { color } = useTheme();
  return (
    <View className="items-center">
      <CircleSlash2 color={color.mute} size={26} />
      <Text className="mt-4 text-center font-medium text-title text-bone">
        {typed} is not a Firetower
      </Text>
      <Text className="mt-2 text-center font-sans text-read text-dim">
        Something answered at that address, but it is not a control plane this app can talk to.
      </Text>
      <Text className="mt-3 text-center font-mono text-micro text-mute">{detail}</Text>
      <Pressable
        onPress={onBack}
        style={{ height: 52 }}
        className="mt-6 w-full items-center justify-center rounded-xl border border-line bg-raise"
      >
        <Text className="font-medium text-ui text-text">Change the address</Text>
      </Pressable>
    </View>
  );
}

/**
 * Who you are, and it is the server that decides how.
 *
 * `authModes` comes from `/bootstrap`, so the client never guesses: a password
 * form shown to an SSO deployment is a dead end, and asking a one-person laptop
 * install for a browser round trip is rude.
 */
function Who({
  url,
  boot,
  cloud,
  onIn,
  onLocked,
  onBack,
  onSelfHosted,
}: {
  url: string;
  boot: Bootstrap;
  /**
   * Whether this is the cloud the app went to on its own.
   *
   * **About the address, not about the door.** What the door asks for is
   * `authModes` and nothing else — a self-hosted Firetower standing `code`
   * draws the same one page this does. What this decides is only what sits
   * *above* it: an address somebody typed has to be named back to them, and
   * one the app chose has already been named by the heading.
   */
  cloud: boolean;
  onIn: (token: string, user: string) => void;
  /** The password was correct and has to be replaced before anything else. */
  onLocked: (user: string) => void;
  /** A different address. Absent on the cloud, where there is not one. */
  onBack?: () => void;
  /** The server you run yourself. Only on the cloud, for the same reason. */
  onSelfHosted?: () => void;
}) {
  const { color } = useTheme();
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [sending, setSending] = useState(false);
  /**
   * Where the door opens, which is the deployment's and not this screen's.
   *
   * **The one line that was the lockout.** This was `AT_THE_PASSWORD`, flat,
   * so a deployment holding no password at all got a username field and a
   * dead end. `atTheDoor` is the desk's own question, asked the same way:
   * a Firetower offering `code` or `google` draws the one page, and every
   * other Firetower — which is every self-hosted one standing `password` or
   * `password+code` — gets exactly what it got before.
   */
  const [door, setDoor] = useState<Door>(atTheDoor(boot) ? AT_THE_DOOR : AT_THE_PASSWORD);
  /* Whether another code has just been asked for, so the resend control can
     say so. Not on the `Door`: nothing about it survives a request. */
  const [sentAgain, setSentAgain] = useState(false);
  /* The first sign-in's own three fields, kept apart from the two above for
     the desk's reason: it is a different form, and an address left in the
     username box after going back is a confusing start. */
  const [email, setEmail] = useState("");
  const [chosen, setChosen] = useState("");
  const [chosenAgain, setChosenAgain] = useState("");

  const open = boot.authModes.includes("open");
  const proxyOnly = !boot.authModes.includes("password") && boot.authModes.includes("proxy");
  const past = pastThePassword(door);

  useEffect(() => {
    // Nothing stands in front of this one; there is nobody to be.
    if (open) onIn("", "everyone");
  }, [open, onIn]);

  /**
   * What an answer does to the screen, and to the stage above it.
   *
   * The one place a door is acted on. A session leaves this screen;
   * everything else stays on it, including the three refusals that send the
   * door back to the password.
   */
  const apply = (next: Door) => {
    if (next.at !== "in") return setDoor(next);
    // Not a refusal: the password was right. Saying so under the field they
    // just filled in would send them looking for a typo that is not there.
    if (next.mustChangePassword) return onLocked(next.user);
    onIn(next.token, next.user);
  };

  const go = async () => {
    setBusy(true);
    const next = await knock(url, boot, username.trim(), password);
    setBusy(false);
    apply(next);
  };

  /**
   * The code, answered. A wrong one clears the field for the next eight.
   *
   * **The code is a parameter with the state as its default.** The eighth
   * digit sends the request itself, and at the moment it does, `setCode` has
   * been called and `code` is still the seven that were there before — so a
   * field that filled itself would answer with seven digits. The button below
   * calls this with nothing and gets what the field is holding.
   */
  const send = async (typed: string = code) => {
    if (door.at !== "code") return;
    setBusy(true);
    const next = await answer(url, door, typed);
    setBusy(false);
    if (next.at === "code") setCode("");
    apply(next);
  };

  /** Another code, or another attempt at the send that failed. */
  const resend = async () => {
    setSending(true);
    const next =
      door.at === "code"
        ? await again(url, door, username.trim(), password)
        : await knock(url, boot, username.trim(), password);
    setSending(false);
    apply(next);
  };

  /** The password alone, which is what `no-address` promises. */
  const anyway = async () => {
    setBusy(true);
    const next = await onward(url, username.trim(), password);
    setBusy(false);
    apply(next);
  };

  const toThePassword = () => {
    setCode("");
    setDoor(AT_THE_PASSWORD);
  };

  /* ── Setting up an account that has never had a password ──────────── */

  /** Into the first sign-in, from the link under the password form. */
  const toTheAddress = () => {
    setCode("");
    setChosen("");
    setChosenAgain("");
    setDoor(AT_THE_ADDRESS);
  };

  /** Ask for a code, and ask again. One handler, because it is one request. */
  const sendAFirstCode = async () => {
    const asking = door.at === "first-code";
    const typed = door.at === "first-code" ? door.email : email;
    if (asking) setSending(true);
    else setBusy(true);
    const next = await askForAFirstCode(url, typed);
    setSending(false);
    setBusy(false);
    if (next.at === "first-code") setCode("");
    apply(next);
  };

  /** The code, answered. The parameter defaults to the field, as `send`. */
  const confirmTheAddress = async (typed: string = code) => {
    if (door.at !== "first-code") return;
    setBusy(true);
    const next = await answerFirstCode(url, door, typed);
    setBusy(false);
    if (next.at === "first-code") setCode("");
    apply(next);
  };

  /** The password, chosen. The two fields are compared in the sequencer. */
  const choosePassword = async () => {
    if (door.at !== "first-password") return;
    setBusy(true);
    const next = await chooseFirstPassword(url, door, chosen, chosenAgain);
    setBusy(false);
    if (next.at !== "in") {
      setChosen("");
      setChosenAgain("");
    }
    apply(next);
  };

  /* ── The one page: Google, or an address and a code ───────────────── */

  /**
   * Ask for a code, and ask again.
   *
   * One handler for both controls, because they are one request —
   * `sendAFirstCode`'s shape one door along, and `sending` rather than
   * `busy` once there is a code form, so asking again does not grey out the
   * field somebody is typing in.
   */
  const sendACode = async () => {
    const asking = door.at === "sent";
    if (asking) setSending(true);
    else setBusy(true);
    const next = asking && door.at === "sent" ? await anotherCode(url, door) : await askForACode(url, email);
    setSending(false);
    setBusy(false);
    if (next.at === "sent") {
      setCode("");
      setSentAgain(asking);
    }
    apply(next);
  };

  /** The code, answered. The parameter defaults to the field, as `send`. */
  const answerTheCode = async (typed: string = code) => {
    if (door.at !== "sent") return;
    setBusy(true);
    const next = await answerACode(url, door, typed);
    setBusy(false);
    if (next.at === "sent") setCode("");
    apply(next);
  };

  /** Back to the address, from the code. */
  const toTheDoor = () => {
    setCode("");
    setSentAgain(false);
    setDoor(AT_THE_DOOR);
  };

  /**
   * Google: out to the system browser, and back with a handle.
   *
   * **Four steps and only one of them is this file's**, which is the split
   * the desk's `Connect.tsx` makes and the reason every other line here is
   * a call into something testable. `startGoogle` decides where to go or
   * why not; `throughTheBrowser` is the one act a test cannot perform;
   * `landedFromGoogle` reads what came back; `claimGoogle` spends it. The
   * doors are all built in the sequencer.
   *
   * **The desk strips the handle out of the address bar before spending
   * it, and there is nothing to strip here.** It arrives as the return
   * value of a browser session that has already closed, so it is in no
   * history and no referrer — the hazard that rule exists for does not
   * exist on this surface. It is still spent on first use, so pressing the
   * button again is a fresh round trip rather than a replay.
   */
  const goToGoogle = async () => {
    setBusy(true);
    const leaving = await startGoogle(url, APP_LANDING);
    if (!leaving.go) {
      setBusy(false);
      return apply(leaving.door);
    }

    const came = await throughTheBrowser(leaving.to);
    // Cancelled or dismissed. Somebody has just decided not to, and a
    // refusal drawn under the door would be the app arguing with them.
    if (!came.back) return setBusy(false);

    const landed = landedFromGoogle(came.search);
    if (landed.what !== "claim") {
      setBusy(false);
      // `cameBackWith` guarantees one of the two parameters, so `nothing`
      // is unreachable — and it is handled rather than asserted, because
      // the alternative is a button that silently stops working.
      return setDoor(landed.what === "problem" ? landed.door : AT_THE_DOOR);
    }

    const next = await claimGoogle(url, landed.handle);
    setBusy(false);
    apply(next);
  };

  /**
   * Whether to draw the Google button.
   *
   * **Two conditions, and only the first is the server's.** `/bootstrap`
   * says whether the deployment offers Google; whether *this* build can
   * receive the redirect that ends it is a fact about the shell. The native
   * app registers `firetower://` and can; this bundle also runs under
   * `expo start --web`, where that scheme means nothing and the button
   * would be a dead end.
   */
  const withGoogle = signsInWithGoogle(boot) && Platform.OS !== "web";

  const ready = username.trim().length > 0 && password.length > 0;

  return (
    <View>
      {/* **Neither of these belongs to the cloud door.** `Steps` counts two
          questions and the cloud was never asked the first of them; the
          block under it names a server back to somebody who typed its
          address, and nobody typed this one. `CloudDoor` carries its own
          heading, which is the approved design's. */}
      {cloud ? null : (
        <>
          <Steps on={1} />
          <View className="mb-7 items-center">
            {/* The step, as a mark: a lock while the question is the password,
                a sent message once it is a code. */}
            <View className="h-12 w-12 items-center justify-center rounded-2xl border border-sage-deep bg-sage-tint">
              {past ? (
                <MailCheck color={color.sage} size={21} />
              ) : (
                <Lock color={color.sage} size={21} />
              )}
            </View>
            {/* The organisation, named before anybody types a password. This is the
                whole reason `/bootstrap` is asked first. */}
            <Text className="mt-5 font-semibold text-display text-bone">
              {boot.organization ?? "A Firetower"}
            </Text>
            <View className="mt-1.5 flex-row items-center gap-2">
              <Text className="font-mono text-meta text-mute">
                {url.replace(/^https?:\/\//, "")}
              </Text>
              <Text className="font-sans text-meta text-mute">·</Text>
              <Text className="font-sans text-meta text-mute">Firetower {boot.version}</Text>
            </View>
            {cleartext(url) ? (
              <View className="mt-3 flex-row items-center gap-1.5">
                <ShieldOff color={color.mute} size={12} />
                <Text className="font-sans text-meta text-mute">Not encrypted</Text>
              </View>
            ) : null}

            {/* **v54's copy.** The one thing people get wrong here is thinking
                this is an account with us. It is not: a Firetower is somebody
                else's server and the credential is theirs to issue and reset.
                Only while the password is the question: past it, the account has
                been identified and this is answering a question nobody has.

                **And not where the door is the passwordless one**, where it
                is false twice over: there is no password to be told whose it
                is, and on the hosted product it *is* an account with us. */}
            {past || atTheDoor(boot) ? null : (
              <Text className="mt-3 text-center font-sans text-read text-dim">
                An account on this Firetower. It exists on this server only — it is not an
                account with us.
              </Text>
            )}
          </View>
        </>
      )}

      {door.at === "door" || door.at === "sent" ? (
        <CloudDoor
          door={door}
          email={email}
          onEmail={setEmail}
          code={code}
          onCode={setCode}
          withGoogle={withGoogle}
          withACode={signsInWithACode(boot)}
          onGoogle={goToGoogle}
          onSend={sendACode}
          onAnswer={answerTheCode}
          onBack={toTheDoor}
          busy={busy}
          sending={sending}
          sent={sentAgain}
        />
      ) : settingUp(door) ? (
        <FirstStep
          door={door}
          email={email}
          onEmail={setEmail}
          code={code}
          onCode={setCode}
          password={chosen}
          onPassword={setChosen}
          again={chosenAgain}
          onAgainTyped={setChosenAgain}
          onSend={sendAFirstCode}
          onAnswer={confirmTheAddress}
          onChoose={choosePassword}
          onBack={toThePassword}
          busy={busy}
          sending={sending}
        />
      ) : past ? (
        <SecondStep
          door={door}
          code={code}
          onCode={setCode}
          onAnswer={send}
          onAgain={resend}
          onOnward={anyway}
          onPassword={toThePassword}
          busy={busy}
          sending={sending}
        />
      ) : proxyOnly ? (
        <View className="rounded-xl border border-line bg-panel px-4 py-4">
          <Text className="text-center font-sans text-read text-dim">
            This server signs people in through something in front of it. That needs a browser,
            and the app cannot do it yet.
          </Text>
          <Text className="mt-2 text-center font-sans text-meta text-mute">
            The device flow is the next thing to build.
          </Text>
        </View>
      ) : (
        <>
          <Field
            testID="username"
            autoFocus
            value={username}
            onChangeText={setUsername}
            placeholder="Username"
            textContentType="username"
            returnKeyType="next"
          />
          <View className="h-2" />
          <Field
            testID="password"
            value={password}
            onChangeText={setPassword}
            placeholder="Password"
            secureTextEntry
            textContentType="password"
            returnKeyType="go"
            onSubmitEditing={() => ready && go()}
          />

          {/* Everything the server said about the password, including the
              three refusals that sent the door back here from the code form.
              The sentences are the server's; see `ui/signin-copy.ts`. */}
          {door.at === "password" && door.said ? (
            <Text className="mt-3 text-center font-sans text-meta text-brick">{door.said}</Text>
          ) : null}

          <Primary label="Sign in" onPress={go} disabled={!ready} busy={busy} />

          {/* **v54's copy.** It said only "ask an administrator". The
              revision names the command too, because on a self-hosted install
              the person holding the phone is very often the administrator,
              and telling them to ask themselves is the kind of dead end that
              ends a first run. */}
          <Text className="mt-4 text-center font-sans text-micro text-mute">
            Forgotten it? An administrator resets it, or{" "}
            <Text className="font-mono text-micro text-dim">firetower passwd</Text> on the server.
          </Text>

          {/* **Only where the deployment offers it.** `code+password` needs a
              relay that has been proved, so on a Firetower that cannot send
              email this is not drawn at all rather than drawn and dead. */}
          {canSetUpAnAccount(boot) ? (
            <Pressable
              testID="set-up-account"
              onPress={toTheAddress}
              className="mt-2 min-h-[44px] items-center justify-center"
            >
              {/* **Quiet, as the desk draws it.** It was `text-slate` and
                  underlined, which made the same four words the brightest
                  thing under the password field — and most people who read
                  that line have a password and should read past it. The desk
                  says it in `--color-dim` with no rule under it; a line that
                  claims two different degrees of importance on two surfaces
                  is one of them being wrong, and it was this one. */}
              <Text className="font-sans text-meta text-dim">{FIRST_TIME_HERE}</Text>
            </Pressable>
          ) : null}
        </>
      )}

      {/* **One way out, and which one is the address's.** From a typed
          address it is a different address; from the cloud it is the server
          you run yourself. Neither is drawn where the other is. */}
      {onBack ? (
        <Pressable onPress={onBack} className="mt-6 items-center py-2">
          <Text className="font-sans text-meta text-mute">Not this server</Text>
        </Pressable>
      ) : null}
      {onSelfHosted ? <SelfHosted onPress={onSelfHosted} /> : null}
    </View>
  );
}

/**
 * The second step of `password+code`, and the two states where it could not
 * start.
 *
 * Drawn by `Who` in place of the password fields. A function of the [`Door`]
 * and nothing else — no state, no requests — the same shape as the desk's
 * `ui/SignInCode.tsx`, which is the one it is a port of.
 *
 * **The code field is the one part that is not a port**, and [`CodeBoxes`] at
 * the bottom of this file says why: the desk moves focus between eight real
 * inputs, and a phone cannot usefully do that. The screen is the same and the
 * mechanism underneath it is not.
 *
 * **The words are mostly not this file's.** Every refusal here is the
 * server's, shown as it arrived; see `ui/signin-copy.ts` for why.
 */
function SecondStep({
  door,
  code,
  onCode,
  onAnswer,
  onAgain,
  onOnward,
  onPassword,
  busy,
  sending,
}: {
  door: Door;
  code: string;
  onCode: (v: string) => void;
  /**
   * Answer the code.
   *
   * **Takes the code rather than reading it off `code` above**, because the
   * eighth digit sends the request itself and the state holding it has not
   * been written yet at the moment that happens. `Who` defaults the argument
   * to what it is holding, so the button below can still call it with
   * nothing.
   */
  onAnswer: (code?: string) => void;
  onAgain: () => void;
  /** Sign in on the password alone, which is what `no-address` promises. */
  onOnward: () => void;
  /** Back to the password field. */
  onPassword: () => void;
  busy: boolean;
  sending: boolean;
}) {
  if (door.at === "no-address") {
    return (
      <View>
        <Text className="text-center font-medium text-title text-bone">{NO_ADDRESS_HERE}</Text>
        <Text className="mt-2 text-center font-sans text-read text-dim">{door.said}</Text>
        <Primary label="Sign in" onPress={onOnward} busy={busy} />
      </View>
    );
  }

  if (door.at === "cannot-send") {
    return (
      <View>
        <Text className="text-center font-medium text-title text-bone">{NOTHING_SENT}</Text>
        <Text className="mt-2 text-center font-sans text-read text-dim">{door.said}</Text>
        <Primary label="Try again" onPress={onAgain} busy={sending} />
        <Pressable onPress={onPassword} className="mt-4 min-h-[44px] items-center justify-center">
          <Text className="font-sans text-meta text-mute">{BACK_TO_PASSWORD}</Text>
        </Pressable>
      </View>
    );
  }

  if (door.at !== "code") return null;

  /* The one thing on this screen that is not a refusal. A new code is good
     news and is drawn as such; everything else here went wrong. */
  const good = door.said === ANOTHER_CODE_SENT;

  return (
    <View>
      <Text className="text-center font-medium text-title text-bone">{CHECK_YOUR_EMAIL}</Text>
      <Text className="mb-5 mt-2 text-center font-sans text-read text-dim">
        {sentTo(door.sentTo, minutes(door.expiresInSeconds))}
      </Text>

      {/* **Remounted when the attempt moves on, which is what puts the
          keyboard back at the first box.** `autoFocus` is honoured once, at
          mount, so a field that stayed mounted through a wrong code would
          clear itself and leave the caret at the end. The key changes when
          the challenge is replaced or a guess is spent — both of which empty
          the field. */}
      <CodeBoxes
        key={`${door.challenge}:${door.left ?? ""}`}
        code={code}
        onCode={onCode}
        onFull={onAnswer}
        busy={busy}
      />

      {door.said || door.left !== undefined ? (
        <Text
          className={`mt-3 text-center font-sans text-meta ${good ? "text-dim" : "text-brick"}`}
        >
          {door.said}
          {door.left !== undefined ? (
            <Text className="font-sans text-meta text-mute"> {triesLeft(door.left)}</Text>
          ) : null}
        </Text>
      ) : null}

      {/* **Still here, with the code sending itself.** A form with no visible
          way to submit it is a screen you have to have been told about, and
          the eighth digit landing while the last request was in flight has to
          leave somebody something to press. */}
      <Primary
        label="Sign in"
        onPress={() => onAnswer()}
        disabled={digits(code).length !== DIGITS}
        busy={busy}
      />

      <Pressable
        onPress={onAgain}
        disabled={sending || busy}
        className="mt-4 min-h-[44px] items-center justify-center"
      >
        <Text className="font-sans text-meta text-slate underline">
          {sending ? SENDING : ANOTHER_CODE}
        </Text>
      </Pressable>

      <Pressable onPress={onPassword} className="min-h-[44px] items-center justify-center">
        <Text className="font-sans text-meta text-mute">{BACK_TO_PASSWORD}</Text>
      </Pressable>
    </View>
  );
}

/**
 * Setting up an account that has never had a password: an address, a code,
 * and a password of your own.
 *
 * `code+password`, drawn by [`Who`] in place of the password fields. A port
 * of the desk's `ui/FirstSignIn.tsx`, with the same three states and the
 * same words; what differs is the same thing that differs for [`SecondStep`]
 * — the controls are React Native's, and the code field is the phone's
 * single input under eight boxes rather than the desk's eight inputs.
 *
 * **[`CodeBoxes`] is the one below, not a second one.** Everything that
 * field decided — paste, the keyboard, the eighth digit sending itself — was
 * decided once and is reused as it is.
 *
 * **No *tries left* counter and no masked address.** The server answers
 * every refusal on this path with one sentence, so there is no count to
 * draw; and the address on screen is the one they typed, so there is nothing
 * to tell them about it.
 */
function FirstStep({
  door,
  email,
  onEmail,
  code,
  onCode,
  password,
  onPassword,
  again: againTyped,
  onAgainTyped,
  onSend,
  onAnswer,
  onChoose,
  onBack,
  busy,
  sending,
}: {
  door: Door;
  email: string;
  onEmail: (v: string) => void;
  code: string;
  onCode: (v: string) => void;
  password: string;
  onPassword: (v: string) => void;
  /** The second password field, which the server never sees. */
  again: string;
  onAgainTyped: (v: string) => void;
  /** Ask for a code, and ask again from the code screen. */
  onSend: () => void;
  /** Answer the code. Takes it as a parameter, for [`SecondStep`]'s reason. */
  onAnswer: (code?: string) => void;
  onChoose: () => void;
  /** Back to the password form, which is where this was entered from. */
  onBack: () => void;
  busy: boolean;
  sending: boolean;
}) {
  if (door.at === "first-address") {
    return (
      <View>
        {/* The heading names the act and the field below names the thing.
            The sentence that used to sit between them said *the address you
            were invited at*, which this screen cannot claim: it is one
            screen for an invited colleague and for somebody with no account
            at all. See `signin-copy.ts`. */}
        <Text className="mb-5 text-center font-medium text-title text-bone">
          {SET_UP_YOUR_ACCOUNT}
        </Text>

        <Field
          testID="setup-email"
          autoFocus
          value={email}
          onChangeText={onEmail}
          placeholder={EMAIL_FIELD}
          textContentType="emailAddress"
          returnKeyType="go"
          onSubmitEditing={() => email.trim() && onSend()}
        />

        {door.said ? (
          <Text className="mt-3 text-center font-sans text-meta text-brick">{door.said}</Text>
        ) : null}

        <Primary
          label={SEND_A_CODE}
          onPress={onSend}
          disabled={email.trim().length === 0}
          busy={busy}
        />

        <Pressable onPress={onBack} className="mt-4 min-h-[44px] items-center justify-center">
          <Text className="font-sans text-meta text-mute">{BACK_TO_SIGN_IN}</Text>
        </Pressable>
      </View>
    );
  }

  if (door.at === "first-code") {
    return (
      <View>
        <Text className="text-center font-medium text-title text-bone">{CHECK_YOUR_EMAIL}</Text>
        <Text className="mb-5 mt-2 text-center font-sans text-read text-dim">
          {codeMaybeSent(door.email, minutes(door.expiresInSeconds))}
        </Text>

        {/* Remounted when the attempt moves on, which is what empties the
            field and puts the keyboard back. `SecondStep` keys on the
            challenge and the guesses spent; there is neither here, so it is
            the sentence under the field that changes when a code is
            refused. */}
        <CodeBoxes
          key={`${door.email}:${door.said ?? ""}`}
          code={code}
          onCode={onCode}
          onFull={onAnswer}
          busy={busy}
        />

        {door.said ? (
          <Text className="mt-3 text-center font-sans text-meta text-brick">{door.said}</Text>
        ) : null}

        <Primary
          label={CONFIRM_THIS_ADDRESS}
          onPress={() => onAnswer()}
          disabled={digits(code).length !== DIGITS}
          busy={busy}
        />

        <Pressable
          onPress={onSend}
          disabled={sending || busy}
          className="mt-4 min-h-[44px] items-center justify-center"
        >
          <Text className="font-sans text-meta text-slate underline">
            {sending ? SENDING : ANOTHER_CODE}
          </Text>
        </Pressable>

        <Pressable onPress={onBack} className="min-h-[44px] items-center justify-center">
          <Text className="font-sans text-meta text-mute">{BACK_TO_SIGN_IN}</Text>
        </Pressable>
      </View>
    );
  }

  if (door.at !== "first-password") return null;

  const ready = password.length > 0 && againTyped.length > 0;
  return (
    <View>
      <Text className="mb-5 text-center font-medium text-title text-bone">
        {CHOOSE_YOUR_PASSWORD}
      </Text>

      <Field
        testID="first-password"
        autoFocus
        value={password}
        onChangeText={onPassword}
        placeholder={AT_LEAST}
        accessibilityLabel={PASSWORD_FIELD}
        secureTextEntry
        textContentType="newPassword"
        returnKeyType="next"
      />
      <View className="h-2" />
      <Field
        testID="first-password-again"
        value={againTyped}
        onChangeText={onAgainTyped}
        placeholder={THE_SAME_AGAIN}
        accessibilityLabel={PASSWORD_AGAIN}
        secureTextEntry
        textContentType="newPassword"
        returnKeyType="go"
        onSubmitEditing={() => ready && onChoose()}
      />

      {door.said ? (
        <Text className="mt-3 text-center font-sans text-meta text-brick">{door.said}</Text>
      ) : null}

      <Primary
        label={CHOOSE_THIS_PASSWORD}
        onPress={onChoose}
        disabled={!ready}
        busy={busy}
      />
    </View>
  );
}

/**
 * The one page: Google, or an address and a code.
 *
 * A port of the desk's `ui/CloudSignIn.tsx`, drawn by [`Who`] in place of
 * the password fields on a deployment whose `/bootstrap` offers `code` or
 * `google`. A function of the [`Door`] and nothing else — no state, no
 * requests — which is the arrangement every screen in this file keeps.
 *
 * ## Two screens and one card, which is the approved design
 *
 * The prototype is two states of one page: the address and the code. There
 * is no third. `code+password`'s *Choose your password* is the whole of
 * what this way does not have, and [`FirstStep`] above is still where it
 * lives for the deployments that do. **Nothing routes to it from here**,
 * and it is not deleted: it is the invitation screen a self-hosted
 * installation draws for `code+password`, and taking it away would end the
 * only way an invited colleague completes an account on every installation
 * that is not the cloud.
 *
 * ## What is the phone's and not the desk's
 *
 * [`CodeBoxes`] below, for the reason written there: the desk moves focus
 * between eight real inputs and a phone cannot usefully do that. It is the
 * same field `SecondStep` and `FirstStep` draw — decided once, reused as it
 * is.
 *
 * And the terms line is two lines of text rather than a sentence with links
 * in it. The desk's `<p>` flows around two anchors; here they are presses,
 * and a 44pt target inside a wrapped paragraph is not a thing a phone can
 * draw honestly.
 *
 * ## The words are the prototype's
 *
 * Every string is a constant in `ui/signin-copy.ts` and every one of them
 * was settled before this was built, on the desk, where they already ship.
 */
function CloudDoor({
  door,
  email,
  onEmail,
  code,
  onCode,
  withGoogle,
  withACode,
  onGoogle,
  onSend,
  onAnswer,
  onBack,
  busy,
  sending,
  sent,
}: {
  door: Door;
  email: string;
  onEmail: (v: string) => void;
  code: string;
  onCode: (v: string) => void;
  /** Whether to draw the Google button. Two conditions; see [`Who`]. */
  withGoogle: boolean;
  /** Whether to draw the address field at all. */
  withACode: boolean;
  onGoogle: () => void;
  onSend: () => void;
  /** Answer the code. Takes it as a parameter, for [`SecondStep`]'s reason. */
  onAnswer: (code?: string) => void;
  /** Back to the address. Clears the code with it. */
  onBack: () => void;
  busy: boolean;
  sending: boolean;
  /** Whether another code has just been asked for, for the resend control. */
  sent: boolean;
}) {
  if (door.at === "sent") {
    return (
      <View>
        <Text className="text-center font-medium text-title text-bone">{CHECK_YOUR_EMAIL}</Text>
        <Text className="mb-5 mt-2 text-center font-sans text-read text-dim">
          {weSentACodeTo(door.email, minutes(door.expiresInSeconds))}
        </Text>

        {/* Remounted when the attempt moves on, which is what empties the
            field and puts the keyboard back. The key is the address and
            whatever was last said, because those are the two things that
            change when the field is emptied — the desk keys on exactly the
            same pair. */}
        <CodeBoxes
          key={`${door.email}:${door.said ?? ""}`}
          code={code}
          onCode={onCode}
          onFull={onAnswer}
          busy={busy}
        />

        {door.said ? (
          <Text testID="code-said" className="mt-3 text-center font-sans text-meta text-brick">
            {door.said}
          </Text>
        ) : null}

        {/* Still here with the code sending itself, for `SecondStep`'s
            reason: a form with no visible way to submit it is a screen you
            have to have been told about. */}
        <Primary
          label={SIGN_IN}
          onPress={() => onAnswer()}
          disabled={digits(code).length !== DIGITS}
          busy={busy}
        />

        <Pressable
          testID="another-code"
          onPress={onSend}
          disabled={sending || busy}
          className="mt-4 min-h-[44px] items-center justify-center"
        >
          <Text className="font-sans text-meta text-slate underline">
            {sending ? SENDING : sent ? CODE_SENT : ANOTHER_CODE}
          </Text>
        </Pressable>

        <Pressable
          testID="different-address"
          onPress={onBack}
          className="min-h-[44px] items-center justify-center"
        >
          <Text className="font-sans text-meta text-mute">{USE_A_DIFFERENT_ADDRESS}</Text>
        </Pressable>
      </View>
    );
  }

  return (
    <View>
      <View className="mb-7 items-center">
        <View className="h-14 w-14 items-center justify-center rounded-plate border border-line bg-raise">
          <Mark size={30} />
        </View>
        <Text className="mt-5 text-center font-semibold text-display text-bone">
          {SIGN_IN_TO_FIRETOWER}
        </Text>
        <Text className="mt-1.5 text-center font-sans text-meta text-dim">
          {RUN_ANY_CODING_AGENT}
        </Text>
      </View>

      {withGoogle ? (
        <Pressable
          testID="continue-with-google"
          onPress={onGoogle}
          disabled={busy}
          style={{ height: 52 }}
          className="flex-row items-center justify-center gap-2 rounded-action border border-line bg-raise"
        >
          <GoogleMark />
          <Text className="font-medium text-title text-text">{CONTINUE_WITH_GOOGLE}</Text>
        </Pressable>
      ) : null}

      {/* **Only between two things.** A deployment standing one of the two
          ways draws one control, and a rule saying OR over nothing is the
          screen describing a choice it is not offering. */}
      {withGoogle && withACode ? (
        <View className="my-4 flex-row items-center gap-3">
          <View className="h-px flex-1 bg-line" />
          <Text className="font-sans text-meta text-mute">{OR}</Text>
          <View className="h-px flex-1 bg-line" />
        </View>
      ) : null}

      {withACode ? (
        <>
          {/* **No `autoFocus`, which is where this parts from the desk and
              agrees with the prototype.** A keyboard costs a Mac nothing and
              costs a phone half the screen: raised on arrival it covers the
              terms, the way to the address field, and — on a short phone —
              *Continue with Google*, which is the control above this one and
              the one most people want. The desk autofocuses because its card
              does not move. This field is one tap away. */}
          <Field
            testID="email"
            value={email}
            onChangeText={onEmail}
            onSubmitEditing={() => email.trim() && onSend()}
            returnKeyType="go"
            keyboardType="email-address"
            placeholder={EMAIL_PLACEHOLDER}
            accessibilityLabel={EMAIL_FIELD}
            textContentType="emailAddress"
          />
          <Primary
            label={SEND_A_CODE}
            onPress={onSend}
            disabled={email.trim().length === 0}
            busy={busy || sending}
          />
        </>
      ) : null}

      {/* Everything the server said about the address, including a refusal
          carried back from a Google round trip that did not finish. */}
      {door.at === "door" && door.said ? (
        <Text testID="door-said" className="mt-3 text-center font-sans text-meta text-brick">
          {door.said}
        </Text>
      ) : null}

      {/* **Under the controls, not the code field**, because *continuing* is
          pressing one of the two above it and a notice on the second screen
          is after the fact. */}
      <View testID="terms" className="mt-4 flex-row flex-wrap items-center justify-center gap-1">
        <Text className="font-sans text-micro text-mute">{BY_CONTINUING}</Text>
        <Pressable onPress={() => void Linking.openURL(TERMS_URL).catch(() => {})}>
          <Text className="font-sans text-micro text-dim underline">{TERMS}</Text>
        </Pressable>
        <Text className="font-sans text-micro text-mute">and</Text>
        <Pressable onPress={() => void Linking.openURL(PRIVACY_URL).catch(() => {})}>
          <Text className="font-sans text-micro text-dim underline">{PRIVACY_POLICY}.</Text>
        </Pressable>
      </View>
    </View>
  );
}

/**
 * Eight boxes, one per digit, holding one value between them.
 *
 * ## One field under eight boxes, which is not how the desk draws it
 *
 * `desktop/src/ui/SignInCode.tsx` uses eight real inputs and moves focus
 * between them, because a browser lets it find them from the event that
 * arrived, because that is what gives *backspace steps back a box* and *the
 * arrows move*, and because WebKit fills a **run** of `one-time-code` fields
 * a character each. None of those is true here. A phone has no arrow keys and
 * no pointer, the number pad has one key that deletes, and `oneTimeCode` is a
 * `UITextContentType` that fills **one** field — there is no split-field
 * support to reach for, and eight `TextInput`s juggling focus across two
 * platforms is the part of this that would actually break. So the phone draws
 * the boxes and puts a single field over them: the keyboard, the paste and
 * the autofill are the platform's, and what is drawn is the same eight boxes.
 *
 * The boxes take no touches; the field above them does, so a tap anywhere on
 * the row opens the keyboard.
 *
 * **The full field sends it.** Eight digits is the whole of the answer and
 * there is nothing left to decide. It fires on the change that completes the
 * code and on no other.
 */
function CodeBoxes({
  code,
  onCode,
  onFull,
  busy,
}: {
  code: string;
  onCode: (v: string) => void;
  /** The eighth digit has landed, and here is the whole of it. */
  onFull: (code: string) => void;
  busy: boolean;
}) {
  const { color } = useTheme();
  const [on, setOn] = useState(false);
  const held = digits(code);
  /* Which box the next digit goes in, which is the one drawn as the cursor
     while the keyboard is up. */
  const at = Math.min(held.length, DIGITS - 1);

  return (
    <View>
      <View className="flex-row gap-1.5" pointerEvents="none">
        {Array.from({ length: DIGITS }, (_, i) => (
          <View
            key={i}
            style={{
              flex: 1,
              height: 54,
              alignItems: "center",
              justifyContent: "center",
              borderWidth: 1,
              borderRadius: radius.lg,
              borderColor: on && i === at ? color.bone : color.line,
              backgroundColor: color.panel,
            }}
          >
            <Text
              style={{
                fontFamily: "JetBrainsMono_400Regular",
                fontSize: size.display,
                color: color.bone,
              }}
            >
              {held[i] ?? ""}
            </Text>
          </View>
        ))}
      </View>

      {/* Invisible rather than absent: it is the thing the keyboard is
          attached to, the thing a paste lands in, and the thing iOS offers
          the code out of the message to. */}
      <TextInput
        testID="code"
        autoFocus
        value={held}
        onChangeText={(raw) => {
          const next = digits(raw);
          onCode(next);
          if (next.length === DIGITS) onFull(next);
        }}
        onFocus={() => setOn(true)}
        onBlur={() => setOn(false)}
        editable={!busy}
        keyboardType="number-pad"
        /* So the keyboard offers the code out of the message rather than
           making somebody leave the app to read it. */
        textContentType="oneTimeCode"
        autoComplete="one-time-code"
        accessibilityLabel={CODE_FIELD}
        caretHidden
        style={{
          position: "absolute",
          top: 0,
          left: 0,
          right: 0,
          bottom: 0,
          opacity: 0,
          fontSize: size.display,
        }}
      />
    </View>
  );
}
