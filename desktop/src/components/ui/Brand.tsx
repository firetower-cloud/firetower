import { GitBranch } from "lucide-react";

/**
 * Brand marks.
 *
 * The icon set does not carry logos — a brand mark is a fixed shape somebody
 * else owns, not a glyph that can be redrawn at a different stroke weight. So
 * these live apart from `Icon`, filled rather than stroked, and nothing else
 * in the app is allowed to look like them.
 *
 * **The rule is one filled path in `currentColor`**, tinted by a
 * `--color-host-*` token where a row wants it. GitHub, GitLab and Gitea all
 * fit: each is a solid silhouette that reads at 12px and takes the colour of
 * the text beside it.
 *
 * ## One documented exception: identity providers keep their own colours
 *
 * **Google and Microsoft do not fit, and are not made to.** Google's G is four
 * fixed hues and Microsoft's is four coloured squares; there is no silhouette
 * of either that anybody recognises, and a one-colour version of a sign-in
 * button's mark is the version people fail to find on a door. Both owners also
 * publish brand terms that a recolour would be outside.
 *
 * So `GoogleMark` and `MicrosoftMark` are multi-path and full-colour, and they
 * ignore `currentColor`. The exception is **confined to third-party identity
 * providers** and is not a precedent for first-party iconography: Firetower's
 * own mark spends its one fixed hue on the beacon and nothing else, which is
 * the rule `FiretowerMark` below states.
 */
export function GithubMark({ size = 14, className = "" }: { size?: number; className?: string }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="currentColor"
      aria-hidden
      className={`shrink-0 ${className}`}
    >
      <path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82a7.42 7.42 0 0 1 2-.27c.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.01 8.01 0 0 0 16 8c0-4.42-3.58-8-8-8Z" />
    </svg>
  );
}

/**
 * GitLab's mark: the tanuki, as the five-fold fox face.
 *
 * One path, because unlike Linear's the shape is a solid silhouette — the
 * notches between the tines are part of the outline rather than gaps between
 * subpaths, so it holds together at 12px where four pieces would not.
 */
export function GitLabMark({ size = 14, className = "" }: { size?: number; className?: string }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="currentColor"
      aria-hidden
      className={`shrink-0 ${className}`}
    >
      <path d="M23.955 13.587l-1.342-4.135-2.664-8.189a.455.455 0 0 0-.867 0L16.418 9.45H7.582L4.918 1.263a.455.455 0 0 0-.867 0L1.386 9.452.044 13.587a.924.924 0 0 0 .331 1.03L12 23.054l11.625-8.436a.92.92 0 0 0 .33-1.031" />
    </svg>
  );
}

/**
 * Gitea's mark: the teacup, reduced to the cup, the handle and the steam.
 *
 * Drawn rather than taken from the official asset, which is a full-colour
 * illustration — these are all one `currentColor` glyph so a row can tint them
 * together with the text beside it.
 */
export function GiteaMark({ size = 14, className = "" }: { size?: number; className?: string }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="currentColor"
      aria-hidden
      className={`shrink-0 ${className}`}
    >
      <path d="M3 9h12v5a5 5 0 0 1-5 5H8a5 5 0 0 1-5-5V9Zm13 1h1.5a3.5 3.5 0 0 1 0 7H16v-2h1.5a1.5 1.5 0 0 0 0-3H16v-2ZM4 20.5h11a.75.75 0 0 1 0 1.5H4a.75.75 0 0 1 0-1.5ZM7.4 2c.2 1 .05 1.76-.45 2.3-.6.64-.76 1.5-.45 2.45l-1.4.5c-.5-1.5-.22-2.85.7-3.84.3-.32.37-.72.2-1.26L7.4 2Zm4 0c.2 1 .05 1.76-.45 2.3-.6.64-.76 1.5-.45 2.45l-1.4.5c-.5-1.5-.22-2.85.7-3.84.3-.32.37-.72.2-1.26L11.4 2Z" />
    </svg>
  );
}

/**
 * The mark for a git host, by kind.
 *
 * One lookup rather than a `GithubMark` hard-coded into every row that draws a
 * repository — which is what there was, in thirteen places, and what made a
 * GitLab project appear under GitHub's logo. An unknown kind gets the generic
 * branch glyph: a host this build has never heard of is a row to draw, not a
 * row to guess the brand of.
 */
export function HostMark({
  kind,
  size = 14,
  className = "",
  brand = false,
}: {
  kind?: string | null;
  size?: number;
  className?: string;
  /**
   * Draw it in the host's own colour rather than inheriting the text's.
   *
   * For the few places a logo is doing the work of being *found* rather than
   * read — the empty state's host buttons, the host picker. Everywhere else a
   * mark sits in a dense row beside a slug and should be as quiet as the text
   * around it, which is why this is off by default.
   */
  brand?: boolean;
}) {
  const tint = brand ? BRAND[kind ?? ""] ?? "" : "";
  const look = `${tint} ${className}`.trim();

  if (kind === "gitlab") return <GitLabMark size={size} className={look} />;
  if (kind === "gitea") return <GiteaMark size={size} className={look} />;
  if (kind === "github") return <GithubMark size={size} className={look} />;
  return <GitBranch size={size} strokeWidth={1.75} className={`shrink-0 ${look}`} />;
}

/** Defined as tokens in `globals.css`, so the palette is in one place. */
const BRAND: Record<string, string> = {
  github: "text-host-github",
  gitlab: "text-host-gitlab",
  gitea: "text-host-gitea",
};

/**
 * Google's G.
 *
 * Four paths, four fixed hues, and the documented exception at the top of this
 * file — see there for why this one is not `currentColor`. Drawn from the
 * official four-colour mark at its own proportions, so it is the shape
 * somebody has already learnt to look for on a sign-in screen.
 */
export function GoogleMark({ size = 14, className = "" }: { size?: number; className?: string }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 48 48"
      aria-hidden
      className={`shrink-0 ${className}`}
    >
      <path
        fill="#4285F4"
        d="M45.12 24.5c0-1.56-.14-3.06-.4-4.5H24v8.51h11.84c-.51 2.75-2.06 5.08-4.39 6.64v5.52h7.11c4.16-3.83 6.56-9.47 6.56-16.17Z"
      />
      <path
        fill="#34A853"
        d="M24 46c5.94 0 10.92-1.97 14.56-5.33l-7.11-5.52c-1.97 1.32-4.49 2.1-7.45 2.1-5.73 0-10.58-3.87-12.3-9.07H4.34v5.73C7.96 41.14 15.4 46 24 46Z"
      />
      <path
        fill="#FBBC05"
        d="M11.7 28.18A13.5 13.5 0 0 1 11.7 19.82V14.1H4.34a21.98 21.98 0 0 0 0 19.81l7.36-5.73Z"
      />
      <path
        fill="#EA4335"
        d="M24 10.75c3.23 0 6.13 1.11 8.41 3.29l6.31-6.31C34.91 4.18 29.93 2 24 2 15.4 2 7.96 6.86 4.34 14.1l7.36 5.72c1.72-5.2 6.57-9.07 12.3-9.07Z"
      />
    </svg>
  );
}

/**
 * Microsoft's four squares.
 *
 * Drawn, and not a way in this build can be set to — see the `Sign-in` pane,
 * which lists it and says so. Here rather than in that pane because a brand
 * mark belongs with the other brand marks, and because the day Microsoft does
 * ship it is a row that already has its logo.
 */
export function MicrosoftMark({
  size = 14,
  className = "",
}: {
  size?: number;
  className?: string;
}) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      aria-hidden
      className={`shrink-0 ${className}`}
    >
      <path fill="#F25022" d="M2 2h9.3v9.3H2Z" />
      <path fill="#7FBA00" d="M12.7 2H22v9.3h-9.3Z" />
      <path fill="#00A4EF" d="M2 12.7h9.3V22H2Z" />
      <path fill="#FFB900" d="M12.7 12.7H22V22h-9.3Z" />
    </svg>
  );
}

/**
 * Linear's mark: a rounded square sliced into four diagonal bands.
 *
 * Four subpaths rather than one, because the shape *is* the gaps between them
 * — drawn as a single outline it fills in at small sizes and reads as a blob.
 */
export function LinearMark({ size = 14, className = "" }: { size?: number; className?: string }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="currentColor"
      aria-hidden
      className={`shrink-0 ${className}`}
    >
      <path d="M2.886 4.18A11.982 11.982 0 0 1 11.99 0C18.624 0 24 5.376 24 12.009c0 3.64-1.62 6.903-4.18 9.105L2.887 4.18Z" />
      <path d="M1.5 6.132a11.943 11.943 0 0 0-1.29 3.6l14.897 14.896a11.944 11.944 0 0 0 3.598-1.29L1.5 6.132Z" />
      <path d="M.007 12.998a11.962 11.962 0 0 0 .714 3.58l6.701 6.701a11.963 11.963 0 0 0 3.58.714L.007 12.998Z" />
      <path d="M3.37 23.679.32 20.63a12.014 12.014 0 0 0 3.05 3.049Z" />
    </svg>
  );
}

/**
 * Firetower's own mark: the watchtower, with the beacon lit.
 *
 * The tower is drawn in `currentColor`, so it takes the colour of wherever it
 * sits — bone on the dark app. The one fixed hue is the beacon in the cabin,
 * the brand orange: the single place that colour is spent on identity, apart
 * from the ember that means a session is waiting on you.
 *
 * Portrait (809 × 1335 in the source), so `size` is the mark's **height** and
 * the width follows, rather than squaring a tall shape into a box.
 */
export const FIRETOWER_ORANGE = "#FF5E00";

export function FiretowerMark({ size = 22, className = "" }: { size?: number; className?: string }) {
  const width = Math.round((size * 809) / 1335);
  return (
    <svg
      width={width}
      height={size}
      viewBox="0 0 809 1335"
      fill="none"
      aria-hidden
      className={`shrink-0 ${className}`}
    >
      <g stroke="currentColor" strokeWidth={65} strokeLinecap="round">
        <path d="M32.5 404.5 404.5 32.5" />
        <path d="M404.5 32.5 776.5 404.5" />
        <path d="M32.5 404.5h744" />
        <path d="M154.5 992.5h499" />
        <path d="M69.5 1302.5 218.5 683.5" />
        <path d="M739.5 1302.5 590.5 683.5" />
        <path d="M154.5 646.5h499" />
        <path d="M154.5 431.5v204" />
        <path d="M653.5 442.5v204" />
      </g>
      <circle cx="404.5" cy="519.5" r="115.5" fill={FIRETOWER_ORANGE} />
    </svg>
  );
}
