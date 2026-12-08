/**
 * Which provider a connection is to, as a shape rather than a word.
 *
 * The same arrangement as {@link AgentMark} and for the same reasons: drawn
 * rather than fetched, because this renders in a list that redraws as somebody
 * types and an interface meant to build offline cannot go to somebody's CDN
 * for a logo — and because hotlinking a third party's asset from the product
 * is not ours to do.
 *
 * **A provider's own mark where {@link DRAWN} holds its published path data,
 * and a monogram everywhere else. Deliberate rather than unfinished.**
 * Authentic path data for a brand is either copied from the owner's published
 * file or it is invented, and an invented one is a wrong mark for somebody
 * else's company. Where the published geometry was not to hand the mark is the
 * provider's initial, set in the product's own type: honest about being a
 * placeholder, and legible at 14px, which is all the row needs. Replacing one
 * is dropping its real `path` into `DRAWN` beside the others.
 *
 * *No count here.* This paragraph opened "Two of these are the providers' own
 * marks" over a table that has only ever held one, so the sentence was wrong
 * from the commit that wrote it rather than the table having lost an entry. A
 * number beside a list it is not derived from is a second thing to maintain,
 * and the one that rots silently — read `DRAWN` for how many there are.
 */

/**
 * Brand marks whose published path data is embedded here.
 *
 * `openai` is the same path `AgentMark` draws for Codex — one sixth of the
 * flower, repeated at sixty degrees — and it is here rather than imported
 * because the two components answer different questions and sharing a switch
 * would couple them.
 */
const DRAWN: Record<string, string> = {
  openai:
    "M22.2819 9.8211a5.9847 5.9847 0 0 0-.5157-4.9108 6.0462 6.0462 0 0 0-6.5098-2.9A6.0651 6.0651 0 0 0 4.9807 4.1818a5.9847 5.9847 0 0 0-3.9977 2.9 6.0462 6.0462 0 0 0 .7427 7.0966 5.98 5.98 0 0 0 .511 4.9107 6.051 6.051 0 0 0 6.5146 2.9001A5.9847 5.9847 0 0 0 13.2599 24a6.0557 6.0557 0 0 0 5.7718-4.2058 5.9894 5.9894 0 0 0 3.9977-2.9001 6.0557 6.0557 0 0 0-.7475-7.0729zm-9.022 12.6081a4.4755 4.4755 0 0 1-2.8764-1.0408l.1419-.0804 4.7783-2.7582a.7948.7948 0 0 0 .3927-.6813v-6.7369l2.02 1.1686a.071.071 0 0 1 .038.052v5.5826a4.504 4.504 0 0 1-4.4945 4.4944zm-9.6607-4.1254a4.4708 4.4708 0 0 1-.5346-3.0137l.142.0852 4.783 2.7582a.7712.7712 0 0 0 .7806 0l5.8428-3.3685v2.3324a.0804.0804 0 0 1-.0332.0615L9.74 19.9502a4.4992 4.4992 0 0 1-6.1408-1.6464zM2.3408 7.8956a4.485 4.485 0 0 1 2.3655-1.9728V11.6a.7664.7664 0 0 0 .3879.6765l5.8144 3.3543-2.0201 1.1685a.0757.0757 0 0 1-.071 0l-4.8303-2.7865A4.504 4.504 0 0 1 2.3408 7.872zm16.5963 3.8558L13.1038 8.364 15.1192 7.2a.0757.0757 0 0 1 .071 0l4.8303 2.7913a4.4944 4.4944 0 0 1-.6765 8.1042v-5.6772a.79.79 0 0 0-.407-.667zm2.0107-3.0231l-.142-.0852-4.7735-2.7818a.7759.7759 0 0 0-.7854 0L9.409 9.2297V6.8974a.0662.0662 0 0 1 .0284-.0615l4.8303-2.7866a4.4992 4.4992 0 0 1 6.6802 4.66zM8.3065 12.863l-2.02-1.1638a.0804.0804 0 0 1-.038-.0567V6.0742a4.4992 4.4992 0 0 1 7.3757-3.4537l-.142.0805L8.704 5.459a.7948.7948 0 0 0-.3927.6813zm1.0976-2.3654l2.602-1.4998 2.6067 1.4998v2.9994l-2.5973 1.4997-2.6067-1.4997Z",
};

export function ProviderMark({
  provider,
  size = 14,
  className = "",
}: {
  provider: string;
  size?: number;
  className?: string;
}) {
  const common = {
    width: size,
    height: size,
    "aria-hidden": true,
    /* **A brand mark, not a signal** — the attribute `assert-design.mjs`
       reads so a provider's own colours are not counted against the ember
       budget. The same reason `AgentMark` carries it. */
    "data-mark": "provider",
    className,
  } as const;

  const path = DRAWN[provider];
  if (path) {
    return (
      <svg {...common} viewBox="0 0 24 24" fill="currentColor">
        <path d={path} />
      </svg>
    );
  }

  /* The monogram. A ring and a letter, in the row's own colour, so it reads
     as Firetower's placeholder rather than as somebody's logo. */
  return (
    <svg {...common} viewBox="0 0 24 24" fill="none">
      <circle cx="12" cy="12" r="10" stroke="currentColor" strokeWidth="1.5" opacity="0.4" />
      <text
        x="12"
        y="16.5"
        textAnchor="middle"
        fill="currentColor"
        fontSize="12"
        fontWeight="500"
      >
        {(provider[0] ?? "?").toUpperCase()}
      </text>
    </svg>
  );
}
