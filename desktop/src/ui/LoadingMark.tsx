/**
 * The tower with its light turning: the one thing the waiting surface draws.
 *
 * **The owner's artwork, transplanted rather than redrawn.** It is the
 * product's mark — the same legs, brace, cabin, roof and lamp as
 * `Mark.tsx` — with a beam swept out of the lamp and the lamp pulsing under
 * it. `TowerScene.tsx` records the same rule for the onboarding's scene and
 * the reason is the same: this is the drawing that was approved, and a
 * reinterpretation of it is a different drawing.
 *
 * It is its own file so that replacing the picture is one file and touches
 * nothing around it. [`Loading`] is the surface — where it sits, what is
 * behind it, how it is centred — and owns none of what is below.
 *
 * ## Three things are not the file that arrived
 *
 * **The colours are tokens.** The artwork carried `#ff5e1a` for the lamp and
 * the beam and `#161617` for the structure. Both are the **light** theme's
 * values — `--color-ember` is `#ff6b2c` in dark, and `#161617` is
 * `--color-bone` in light, which is a near-black drawn on a near-black
 * ground. So the structure is `currentColor` and the light is
 * `var(--color-ember)`, which is exactly what `Mark.tsx` does and for
 * exactly this reason. Checked in both themes rather than assumed: a
 * gradient stop taking a custom property is the part worth looking at, and
 * it resolves.
 *
 * **The gradient's id is namespaced.** `id="glow"` in a document that has
 * other ids is a collision, and `url(#…)` takes the first match in document
 * order. `TowerScene` avoids the question by having no ids at all; a beam
 * needs a gradient, so this one is named for what it belongs to instead.
 * Two copies of *this* component would share the id and resolve to the
 * first, which is this same gradient — identical definitions, so nothing
 * can disagree. That is a property of the id being fixed, and it is what
 * lets `index.html`'s boot copy be the same markup: `useId` would make the
 * two differ, and `loading-surface.test.tsx` compares them — geometry, box,
 * strokes and colours, with one documented exception for the literal the
 * boot copy names behind each token.
 *
 * **Nothing here moves it.** The beam and the lamp are animated by three
 * `@keyframes` in `styles.css`, under `.load`, with the
 * `prefers-reduced-motion` guard that stops both — the house pattern, which
 * is pure CSS, no JS, no library and no new dependency.
 * `styles-contract.test.ts` pins them, because nothing compiles a
 * stylesheet and an animation that quietly stops is a still picture that
 * looks deliberate.
 *
 * `aria-hidden`, because it is a picture of a tower. What it means — that
 * something is happening — is on the wrapper, as the one thing this surface
 * says out loud.
 */
/** The artwork's own proportions: a 36×21 viewBox, drawn 144 wide. */
const RATIO = 21 / 36;

export function LoadingMark({
  size = 144,
  className = "",
}: {
  /** Width in pixels. The height follows, so the drawing cannot be stretched. */
  size?: number;
  className?: string;
}) {
  return (
    <svg
      viewBox="-8 0 36 21"
      width={size}
      height={Math.round(size * RATIO)}
      fill="none"
      className={className}
      aria-hidden
    >
      <defs>
        <linearGradient
          id="ft-loading-glow"
          gradientUnits="userSpaceOnUse"
          x1="10"
          y1="0"
          x2="27"
          y2="0"
        >
          <stop stopColor="var(--color-ember)" stopOpacity=".55" />
          <stop offset="1" stopColor="var(--color-ember)" stopOpacity="0" />
        </linearGradient>
      </defs>
      <path className="beam" d="M10 7.9L27 3.4v9z" fill="url(#ft-loading-glow)" />
      <g stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round">
        <path d="M4.4 19L7 9.6M15.6 19L13 9.6M6.4 9.4h7.2v-3H6.4zM4.8 6.4L10 2.2l5.2 4.2" />
        <path d="M6.1 14.4h7.8" strokeWidth="1.1" opacity=".55" />
      </g>
      <circle className="lamp" cx="10" cy="7.9" r="1.15" fill="var(--color-ember)" />
    </svg>
  );
}
