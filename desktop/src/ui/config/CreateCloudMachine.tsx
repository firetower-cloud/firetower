/**
 * Creating a cloud machine: kind, then shape, then press the price.
 *
 * The approved prototype's section 4, built. Two steps, because the cheapest
 * Mac is about 8.5× the cheapest Linux box and a single list would climb,
 * fall off a cliff and climb again — the order of magnitude is settled at
 * the top, between two categories, before any shape is on screen.
 *
 * ## The friction is the button, not a dialog
 *
 * Nothing is selected when the sheet opens, so the primary reads *Create*
 * and is dead. Pick a shape and it grows the price. There is deliberately no
 * confirmation after it: the shape and the price are already on screen and
 * were just chosen, and a dialog repeating them teaches people that dialogs
 * repeat things, which is how a dialog stops being read.
 *
 * The real safety net is the undo, and it is where the mistake is noticed —
 * a machine being made carries Cancel for as long as it is being made.
 *
 * ## Which kind a shape is comes off the catalogue
 *
 * `Shape.kind` is `general` or `apple`, and the two lists are drawn from it.
 * It was read out of the processor in the client for one release and that is
 * gone: an inference in a client is the wrong home for something the server
 * knows, and this one decides the first step of the flow, so a wrong guess
 * puts Apple hardware in the list of cloud instances at a tenth of the
 * price.
 *
 * The headings stay *Linux* and *Mac*, which is what somebody is choosing
 * between. `general`/`apple` is what the catalogue is asserting — which
 * production line — and the operating system is the consequence people
 * shop by.
 *
 * Prices come from the catalogue with their own currency. There is no
 * currency symbol in this file; see `~/api/money` for why that is load
 * bearing rather than tidy.
 */
import { useMemo, useState } from "react";
import { X } from "lucide-react";
import { useListShapes, useRentMachine } from "~/api/generated/machines/machines";
import type { Shape, ShapeKind } from "~/api/generated/model";
import { perMonth, perHourAndMonth, cheapest, cheapestRate } from "~/api/money";
import * as copy from "~/ui/config/machines-copy";

/** Which of the two lists a shape belongs in. The catalogue says. */
type Kind = ShapeKind;

export const kindOf = (shape: Shape): Kind => shape.kind;

const WHAT_IT_IS_FOR: Record<Kind, string> = {
  general: copy.LINUX_FOR,
  apple: copy.MAC_FOR,
};
/** What somebody is choosing between, which is not what the wire calls it. */
const CALLED: Record<Kind, string> = { general: copy.LINUX, apple: copy.MAC };

/** `16 GB`, from the catalogue's megabytes. */
export const gb = (mb: number) => `${Math.round(mb / 1024)} GB`;
/** `2 TB` once a disk is big enough that gigabytes stop reading as a size. */
export const disk = (gigabytes: number) =>
  gigabytes >= 1000 ? `${Math.round(gigabytes / 1000)} TB` : `${gigabytes} GB`;

export function CreateCloudMachine({ onClose, onMade }: { onClose: () => void; onMade: () => void }) {
  const catalogue = useListShapes();
  const rent = useRentMachine();
  const [kind, setKind] = useState<Kind | null>(null);
  const [picked, setPicked] = useState<Shape | null>(null);

  const shapes = useMemo(() => catalogue.data ?? [], [catalogue.data]);
  const here = useMemo(
    () => (kind ? shapes.filter((s) => kindOf(s) === kind) : []),
    [shapes, kind],
  );

  // **Both figures, each the cheapest of its own column.** Not the hourly
  // rate belonging to whichever shape is cheapest by the month: a *From*
  // line is a floor, and the floor of two columns is the floor of each. The
  // supplier prices the two independently, so on a ladder where they ever
  // disagree about which shape is cheapest, taking one shape's pair would
  // publish a number somebody cannot actually buy.
  const kinds = useMemo(() => {
    const out: {
      kind: Kind;
      from: ReturnType<typeof cheapest>;
      fromHour: ReturnType<typeof cheapestRate>;
    }[] = [];
    for (const k of ["general", "apple"] as const) {
      const of = shapes.filter((s) => kindOf(s) === k);
      if (of.length > 0) {
        out.push({
          kind: k,
          from: cheapest(of.map((s) => s.pricePerMonth)),
          fromHour: cheapestRate(of.map((s) => s.pricePerHour)),
        });
      }
    }
    return out;
  }, [shapes]);

  const create = () => {
    if (!picked) return;
    rent.mutate({ data: { shape: picked.code } }, { onSuccess: onMade });
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center overflow-y-auto bg-scrim py-[8vh] backdrop-blur-[3px]"
      onMouseDown={onClose}
    >
      <div
        onMouseDown={(e) => e.stopPropagation()}
        data-testid="create-cloud-machine"
        className="w-[40rem] overflow-hidden rounded-2xl border border-line bg-panel shadow-(--shadow-float)"
      >
        <div className="flex items-center gap-3 border-b border-line px-5 py-3.5">
          <h2 className="text-title text-bone">{copy.CREATE_A_CLOUD_MACHINE}</h2>
          <button
            onClick={onClose}
            className="ml-auto grid h-7 w-7 place-items-center rounded-md text-mute hover:bg-raise hover:text-bone"
          >
            <X className="h-4 w-4" strokeWidth={1.75} />
          </button>
        </div>

        <div className="space-y-4 px-5 py-4">
          {/* **An empty catalogue is a state, not a failure.** Row 5 of the
              no-regression gate: Firetower Cloud may have nothing published,
              which is its state while stock is arranged, and the honest
              drawing of that is a list with nothing in it. */}
          {!catalogue.isPending && kinds.length === 0 && (
            <p className="py-6 text-center text-ui text-dim">{copy.NOTHING_TO_RENT}</p>
          )}

          {kind === null
            ? kinds.map(({ kind: k, from, fromHour }) => (
                <button
                  key={k}
                  onClick={() => setKind(k)}
                  data-testid={`kind-${k}`}
                  className="flex w-full flex-col gap-1 rounded-xl border border-line bg-ground px-4 py-3.5 text-left hover:bg-raise"
                >
                  <span className="text-title text-bone">{CALLED[k]}</span>
                  <span className="text-meta text-dim">{WHAT_IT_IS_FOR[k]}</span>
                  {from && (
                    <span className="text-meta text-mute">
                      {copy.from(perHourAndMonth(fromHour, from))}
                    </span>
                  )}
                </button>
              ))
            : (
              <>
                <button
                  onClick={() => {
                    setKind(null);
                    setPicked(null);
                  }}
                  className="control text-dim hover:text-bone"
                >
                  ‹ {CALLED[kind]}
                </button>
                {/* **What is on the machine, under the sizes it can be.**
                    Here rather than on the kind step, because at step one
                    nothing has been chosen and the image belongs to the
                    thing being chosen. Once per list: every shape of a kind
                    comes off the same snapshot, so repeating it per row
                    would be the same eleven words five times. */}
                <ComesWith shapes={here} />

                <div className="space-y-1">
                  {here.map((s, i) => (
                    <div key={`${s.code}:${s.region}`}>
                      {/* **A hairline, and no heading.** The top of the ladder
                          stops being a bigger version of the rest: shared
                          silicon becomes dedicated, seconds become hours,
                          resizable becomes not, and prorated becomes a monthly
                          term. Four behaviours change at one line, and the
                          rule says *what is below is a different kind of
                          thing* before the reader gets to a processor count
                          that goes down while the price goes up.

                          Mark the exception, not the rule — so there is no
                          label over the four above it, which would be naming
                          the ordinary case. */}
                      {i > 0 && s.term === "monthly" && here[i - 1].term !== "monthly" && (
                        <div className="my-2 border-t border-line" />
                      )}
                      <ShapeRow
                        shape={s}
                        on={picked?.code === s.code && picked?.region === s.region}
                        onPick={() => setPicked(s)}
                      />
                    </div>
                  ))}
                </div>
              </>
            )}

          {rent.isError && <p className="text-meta text-brick">{rent.error.message}</p>}
        </div>

        <div className="flex items-center gap-2 border-t border-line bg-ground/40 px-5 py-3">
          {/* The two money facts, when they apply. Both are kept against the
              instinct to cut: one is the billing rule said in the place the
              fear occurs, the other is the difference between a price you can
              stop and a price you have committed to. */}
          {picked && (
            <span className="flex flex-col gap-0.5 text-meta text-mute">
              {(!picked.inStock || picked.term === "monthly") && <span>{copy.CHARGED_ONCE_READY}</span>}
              {picked.term === "monthly" && <span>{copy.A_FULL_MONTH}</span>}
            </span>
          )}
          <button onClick={onClose} className="control ml-auto text-mute hover:bg-raise hover:text-bone">
            {copy.CANCEL}
          </button>
          {/* **The number is in the verb you press**, which is the one place
              it cannot be skimmed past. Two spans rather than a middle dot:
              `desktop/STYLE.md` names those as a tell and prescribes real
              layout as the fix. */}
          <button
            disabled={!picked || rent.isPending}
            onClick={create}
            data-testid="create-go"
            className="control flex items-center gap-2 bg-bone font-medium text-ground hover:opacity-90 disabled:bg-raise disabled:text-mute"
          >
            {copy.CREATE}
            {/* **The number is in the verb**, as a second span rather than
                after a middle dot: `desktop/STYLE.md` names dot-joined meta
                strings as one of three habits that make an interface look
                generated, and prescribes real layout as the fix. Quieter than
                the verb, on the same ground, inside the same control. */}
            {picked && <span className="opacity-65">{perMonth(picked.pricePerMonth)}</span>}
          </button>
        </div>
      </div>
    </div>
  );
}

/**
 * What comes on the machine, as the catalogue publishes it.
 *
 * **Shown, not described.** The chooser carried a sentence somebody wrote
 * before the snapshot existed and parts of it were untrue. This is the shape
 * every other provider's image picker uses — the base named, and what is on
 * it beside — and it cannot drift from the machine, because it is the
 * machine's own list.
 *
 * Draws **nothing at all** when the catalogue sends no image. An absent
 * block is the honest state; a placeholder would be the sentence again.
 */
export function ComesWith({ shapes }: { shapes: Shape[] }) {
  /* Every shape of a kind comes off one snapshot, so the first that has an
     image speaks for the list. */
  const image = shapes.find((s) => s.image)?.image;
  /* `tools` is optional on the wire, so an image with an empty or absent
     list draws nothing rather than an empty box with a heading on it. */
  const tools = image?.tools ?? [];
  if (!image || tools.length === 0) return null;

  return (
    <div className="rounded-lg border border-line bg-ground px-3.5 py-3">
      <div className="flex items-baseline gap-2">
        <span className="text-meta text-dim">{copy.COMES_WITH}</span>
        {/* The base is optional, and an image that does not name one draws
            no name — not a guess, and not the word "unknown". */}
        {image.base ? (
          <span className="text-ui text-bone">{image.base}</span>
        ) : null}
      </div>
      {/* Chips rather than a comma list: a reader scanning for one tool
          finds it by shape, and a list that grows by three does not turn
          into a paragraph.

          The name is the image's own spelling — `node`, not "Node.js" —
          because the manifest is read off the machine by probing it, and a
          map from one to the other would be the hand-maintained list this
          whole arrangement exists to abolish. The version rides with it
          when the image said one: "which Docker" is the question a chip
          reading `docker` leaves open. */}
      <div className="mt-2 flex flex-wrap gap-1.5">
        {tools.map((tool) => (
          <span
            key={tool.name}
            className="rounded-md bg-panel px-2 py-0.5 text-meta text-dim"
          >
            {tool.name}
            {tool.version ? (
              <span className="text-mute"> {tool.version}</span>
            ) : null}
          </span>
        ))}
      </div>
    </div>
  );
}

/**
 * One size, as tabular columns rather than a sentence.
 *
 * Three columns — memory, processor, disk — so `4 / 8 / 16 / 32` reads as
 * one quantity doubling in a glance, which a sentence cannot do. Memory
 * leads, not disk: the measured binding constraint is repository-dependent
 * and memory is the one somebody can reason about.
 *
 * The slot after the clause answers one question — *what stands between me
 * and this machine* — and stock and build time are two answers to it.
 * Out of stock is **marked, not hidden and not disabled**: a row that
 * vanishes says the shape does not exist, and a row that refuses the press
 * says nothing about when it might not. You can take one anyway, and it
 * lands in *waiting for stock*.
 */
export function ShapeRow({
  shape,
  on,
  onPick,
}: {
  shape: Shape;
  on: boolean;
  onPick: () => void;
}) {
  return (
    <button
      onClick={onPick}
      aria-pressed={on}
      data-testid={`shape-${shape.code}`}
      className={`grid w-full grid-cols-[4.5rem_4.5rem_5.5rem_1fr_auto_auto] items-baseline gap-3 rounded-lg px-3 py-2.5 text-left ${
        on ? "bg-overlay" : "hover:bg-raise"
      }`}
    >
      <span className="text-ui text-bone">{gb(shape.memoryMb)}</span>
      <span className="text-ui text-dim">{processor(shape)}</span>
      <span className="text-ui text-dim">{disk(shape.diskGb)} disk</span>
      {/* **Where it is, and never whose hardware it is.** This drew
          `displayName`, which the catalogue filled with the provider's own
          SKU — the supplier's name and its part number — so the chooser
          was naming a company we do not name and a code that means nothing
          to a reader. The
          region is the fact somebody actually chooses on. `code` is a
          provider SKU too and is a key and a test id here, never text.

          **And a region code is a provider address, not a place.** `hel1`
          is how the supplier is told which building to use; it tells
          somebody choosing where their machine goes nothing at all, and it
          is the same leak in a smaller font. `regionLabel` is the half a
          person reads and the catalogue fills it — the code stays only as
          the fallback for a catalogue that does not, which draws what it
          always drew rather than nothing. */}
      <span className="min-w-0 truncate text-meta text-mute">
        {shape.regionLabel || shape.region}
      </span>
      {!shape.inStock && <span className="text-micro text-mute">{copy.NONE_RIGHT_NOW}</span>}
      {/* **Both figures, and no sentence between them.** The hourly rate is
          what a prorated shape accrues at and the monthly figure is what it
          comes to; a row that needed a paragraph to say so would be a row
          drawn wrongly. A catalogue that publishes no hourly rate draws the
          monthly one alone — see `perHourAndMonth`. */}
      <span className="whitespace-nowrap text-ui text-bone">
        {perHourAndMonth(shape.pricePerHour, shape.pricePerMonth)}
      </span>
    </button>
  );
}

/**
 * What the processor column says.
 *
 * `cores` above the hairline and `vCPU` below it — the ladder's best fact
 * rather than a mistake in it: the memory doubles, the disk doubles, and
 * then the count goes *down*, because that shape stops sharing silicon.
 *
 * **It used to read the chip name out of `displayName` with a regex.** That
 * was parsing a display string for a specification, and `displayName` turned
 * out to hold the provider's own SKU — so it was one catalogue change away
 * from printing nothing or printing `cx23`. Apple silicon really does name
 * itself, and the chip name is worth showing; it needs a field rather than a
 * match against a string nobody promised.
 */
function processor(shape: Shape): string {
  return `${shape.cpus} ${shape.term === "monthly" ? "cores" : "vCPU"}`;
}
