/**
 * The two verbs a rented machine has that an attached one does not.
 *
 * ## Resize is absent where it is impossible, never disabled
 *
 * Bare metal does not resize, so on a Mac and on the dedicated shape the
 * control is **not there**. A greyed-out *Resize* with "Mac minis cannot be
 * resized" under it is a sentence explaining a control that should not have
 * been drawn — the absence is the answer, and it is the same move the
 * address column makes on a machine that does not exist yet.
 *
 * ## Destroy and Remove are different words on purpose
 *
 * Removing an attached machine forgets a row and touches nothing on the
 * machine. Destroying one we made takes the disk. Two verbs that sound like
 * synonyms is the failure this avoids: *Destroy* pairs with *Create* and
 * shares no word and no colour with *Connect* / *Remove*.
 *
 * ## The money sentence on the dialog is one of two
 *
 * A prorated shape's charge simply ends — `$39/mo stops.` is already
 * true and already complete, and adding *you pay for the days it ran* would
 * explain a policy that works in the reader's favour and that no decision
 * turns on. A shape sold by the month runs to a **date**, and that date is
 * the most expensive surprise in this feature if it is not said. Same slot,
 * same length, one sentence of difference.
 *
 * Every string is `./machines-copy`, from the approved prototype. Prices are
 * rendered with the currency the catalogue sent.
 */
import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { X } from "lucide-react";
import { getListShapesQueryKey, useReleaseMachine, useResizeMachine } from "~/api/generated/machines/machines";
import { getListHostsQueryKey as hostsKey } from "~/api/generated/hosts/hosts";
import type { Host, Session, Shape } from "~/api/generated/model";
import { useSessions } from "~/data";
import { useConfirm, useConfirmByName } from "~/ui/Confirm";
import { money, perMonth, perHourAndMonth } from "~/api/money";
import * as copy from "~/ui/config/machines-copy";
import { disk, gb, kindOf } from "~/ui/config/CreateCloudMachine";

/**
 * Whether a shape can be moved to another size at all.
 *
 * A shared cloud instance can; Apple hardware and the dedicated shape cannot
 * — they are a different production line, so moving to one is a create
 * rather than a resize. Both facts come off the catalogue: `kind` says which
 * line, and `term` says which side of the hairline, so nothing here carries
 * a list of codes.
 */
export function resizable(shape: Shape | undefined): boolean {
  return shape != null && shape.term !== "monthly" && shape.kind !== "apple";
}

/** What this machine's lease costs a month, written in its own currency. */
export function priceOf(host: Host, shapes: Shape[]): string | null {
  const shape = shapeOf(host, shapes);
  return shape ? perMonth(shape.pricePerMonth) : null;
}

export function shapeOf(host: Host, shapes: Shape[]): Shape | undefined {
  if (!host.lease) return undefined;
  return shapes.find((s) => s.code === host.lease!.shape && s.region === host.lease!.region);
}

/**
 * The Destroy verb for a rented machine, for a caller to place.
 *
 * **A hook rather than a block, because placement was the defect.** This
 * rendered as its own row under the readiness checks and the agent list —
 * the fourth control at the end of a long scrolling panel — and the owner
 * could not find it at all. A destructive verb should be *quiet*; it must
 * not be *hidden*, and for a machine somebody is paying for by the hour,
 * not finding the off switch is the worst version of this.
 *
 * So the caller puts it beside `Connect`, where the verbs are.
 */
export function useDestroyMachine({
  host,
  shapes,
  onGone,
}: {
  host: Host;
  shapes: Shape[];
  onGone: () => void;
}) {
  const confirmByName = useConfirmByName();
  const cache = useQueryClient();
  const release = useReleaseMachine();
  const sessions = useSessions();

  const lease = host.lease;
  const mine = shapeOf(host, shapes);
  const onIt = sessions.data.filter((s) => s.hostId === host.id && s.status !== "Ended").length;

  const refresh = () => cache.invalidateQueries({ queryKey: hostsKey() });

  const destroy = async () => {
    if (!lease) return;
    /* **Typing the name, not pressing a button.** The prototype's dialog was
       right about what to say and too cheap about what to ask: this takes
       the disk and there is no snapshot, no console and no undo, so a yes
       that costs one pointer movement is the wrong price. GitHub and Stripe
       ask for the name before the same class of thing, and so does this. */
    const ok = await confirmByName({
      title: copy.destroyTitle(host.name),
      name: host.name,
      tone: "danger",
      action: copy.DESTROY,
      testId: "destroy-machine",
      placeholder: copy.typeItsName(host.name),
      body: (
        <>
          <p>{copy.everythingIsGone(onIt)}</p>
          {/* **The one money line that survives, and only on a term shape.**
              A charge that stops is good news and warning somebody about it
              teaches them to click through confirmations. A charge that runs
              on for six weeks against a machine that no longer exists is the
              most expensive surprise in this feature, and it is a date
              rather than a policy. */}
          {mine &&
            (lease.releasesAt || mine.term === "monthly") && (
              <p className="mt-1">
                {copy.priceRunsTo(
                  perMonth(mine.pricePerMonth),
                  on(lease.releasesAt ?? endOfMonth()),
                )}
              </p>
            )}
        </>
      ),
    });
    if (!ok) return;
    release.mutate(
      { reference: lease.reference },
      {
        onSuccess: () => {
          refresh();
          onGone();
        },
      },
    );
  };

  /* **No Resize anywhere.** The provider needs the server powered off to do
     one, so the only live supplier refuses every attempt — and the refusal
     reaches the screen as *Firetower Cloud did not answer*, which sends
     somebody to look at a network that is fine. Taken out rather than
     disabled, which is the rule this feature has followed throughout.
     Destroying and creating again is the supported way to change size, and
     it is two verbs that both work. `Resize` below still exists and nothing
     renders it. */
  return {
    /** Draw this beside `Connect`. Nothing for a machine nobody rented. */
    button: lease ? (
      <button
        onClick={destroy}
        disabled={release.isPending}
        data-testid="destroy"
        /* **`.danger`, not `.harm`.** The stylesheet draws the line and
           gives the reason: `.harm` is filled and belongs to the primary
           action of a dialog that exists to destroy something, and
           `.danger` is brick text among ordinary controls. A filled brick
           button beside Connect, Reinstall and Drain would make the loudest
           thing on the panel the one you almost never want — which is the
           mistake that comment records being fixed once already. Brick text
           is red enough to find and quiet enough to live there. */
        className="btn danger"
      >
        {copy.DESTROY}
      </button>
    ) : null,
    error: release.isError ? release.error.message : null,
  };
}

/**
 * Pick the new size — **and nothing renders this.**
 *
 * Kept, not deleted: the route, the supplier method and this sheet are all
 * correct and tested, and the only reason the verb is gone is that the
 * provider cannot resize a running server. It refuses every attempt, and the
 * refusal arrives on screen as *Firetower Cloud did not answer* — which
 * sends somebody to look at a network that is fine. Deleting and creating
 * again is the supported way to change size.
 *
 * When the provider can do it live, rendering this again is one line.
 *
 * The create body's shape step, reused.
 *
 * **Nothing is dimmed**, because nothing is forbidden: the ladder goes both
 * ways and the current size is marked rather than used as a floor. The two
 * facts the old dimming was carrying for free — that you can only go up, and
 * what happens to the disk — moved onto the confirmation, where they change
 * a decision rather than warning somebody in advance.
 *
 * No region picker and no name field: neither can change.
 */
function Resize({
  host,
  mine,
  shapes,
  onClose,
}: {
  host: Host;
  mine: Shape;
  shapes: Shape[];
  onClose: () => void;
}) {
  const confirm = useConfirm();
  const cache = useQueryClient();
  const resize = useResizeMachine();
  const sessions = useSessions();
  const [picked, setPicked] = useState<Shape | null>(null);

  /* The same production line, the same region. The dedicated shape is not
     here and that is not an omission — moving to it is a create. */
  const ladder = shapes.filter(
    (s) => resizable(s) && s.region === mine.region && kindOf(s) === kindOf(mine),
  );
  const onIt = sessions.data.filter((s) => s.hostId === host.id && s.status !== "Ended");

  const go = async () => {
    if (!picked || !host.lease) return;
    const up = picked.memoryMb > mine.memoryMb;
    const ok = await confirm({
      title: copy.resizeTo(host.name, gb(picked.memoryMb)),
      action: copy.RESIZE,
      testId: "resize-machine",
      /* **Bone, not brick, in both directions.** It interrupts work; it does
         not lose it. The worktrees and the conversations survive a reboot,
         and only Destroy takes the disk. */
      tone: "plain",
      body: (
        <>
          <p>{copy.restarts(onIt.length)}</p>
          {onIt.length > 0 && <Named sessions={onIt} />}
          {/* The only irreversible thing here, and nothing on screen could
              show it. A fact about their machine rather than a caution: the
              orphaned disk is absorbed, so a machine that went up and came
              back down keeps the bigger disk and pays the smaller price. */}
          <p className="mt-2">
            {up ? copy.diskGrows(disk(picked.diskGb)) : copy.diskStays(disk(mine.diskGb))}
          </p>
          <p className="mt-2">
            {copy.priceMoves(perMonth(picked.pricePerMonth), money(mine.pricePerMonth), up)}
          </p>
        </>
      ),
    });
    if (!ok) return;
    resize.mutate(
      { reference: host.lease.reference, data: { to: picked.code } },
      {
        onSuccess: () => {
          cache.invalidateQueries({ queryKey: hostsKey() });
          cache.invalidateQueries({ queryKey: getListShapesQueryKey() });
          onClose();
        },
      },
    );
  };

  return (
    <div
      className="fixed inset-0 z-(--z-sheet) flex items-start justify-center overflow-y-auto bg-scrim py-[8vh] backdrop-blur-[3px]"
      onMouseDown={onClose}
    >
      <div
        onMouseDown={(e) => e.stopPropagation()}
        data-testid="resize-sheet"
        className="w-[40rem] overflow-hidden rounded-2xl border border-line bg-panel shadow-(--shadow-float)"
      >
        <div className="flex items-center gap-3 border-b border-line px-5 py-3.5">
          <h2 className="text-title text-bone">{copy.resizeTitle(host.name)}</h2>
          <button
            onClick={onClose}
            className="ml-auto grid h-7 w-7 place-items-center rounded-md text-mute hover:bg-raise hover:text-bone"
          >
            <X className="h-4 w-4" strokeWidth={1.75} />
          </button>
        </div>

        <div className="space-y-1 px-5 py-4">
          {ladder.map((s) => {
            const current = s.code === mine.code;
            return (
              <button
                key={s.code}
                onClick={() => setPicked(current ? null : s)}
                aria-pressed={picked?.code === s.code}
                data-testid={`resize-to-${s.code}`}
                className={`grid w-full grid-cols-[4.5rem_4.5rem_auto_5.5rem_1fr_auto_auto] items-baseline gap-x-3 gap-y-1 rounded-lg px-3 py-2.5 text-left ${
                  picked?.code === s.code ? "bg-overlay" : "hover:bg-raise"
                }`}
              >
                {/* **The name, across the row and never truncated.** It was
                    in the fourth column behind a `truncate`, which is the
                    one thing it may not be: a class is called
                    `Linux ARM Large EU` now and `ARM` is the end of the
                    string, so ellipsising it is ellipsising the fact that
                    decides whether somebody's build runs. The chooser this
                    sheet shares a grid with made the same move, measured
                    the same way — `scripts/measure-shape-rows.mjs`. */}
                <span className="col-span-full min-w-0 text-ui text-bone">{s.displayName}</span>
                <span className="text-ui text-dim">{gb(s.memoryMb)}</span>
                <span className="text-ui text-dim">{s.cpus} vCPU</span>
                {/* The chooser's architecture column, on the sheet that
                    shares its grid. A ladder somebody is moving along is a
                    ladder they can move from x86 onto ARM, which is the one
                    resize that changes what the machine can run. */}
                <span className="text-ui text-dim">{copy.architectureOf(s.architecture)}</span>
                <span className="text-ui text-dim">{disk(s.diskGb)} disk</span>
                {/* **The `1fr` column, deliberately empty.** The chooser puts
                    the region here; this sheet cannot — a resize keeps the
                    region it has, which is why there is no region picker on
                    it either. The cell is held open rather than removed so
                    that the two rows share one grid and the figures on them
                    line up where somebody moves between the two screens. */}
                <span />
                {current && <span className="text-micro text-mute">{copy.CURRENT}</span>}
                <span className="whitespace-nowrap text-ui text-bone">
                  {perHourAndMonth(s.pricePerHour, s.pricePerMonth)}
                </span>
              </button>
            );
          })}
        </div>

        <div className="flex items-center gap-2 border-t border-line bg-ground/40 px-5 py-3">
          <button onClick={onClose} className="control ml-auto text-mute hover:bg-raise hover:text-bone">
            {copy.CANCEL}
          </button>
          <button
            disabled={!picked || resize.isPending}
            onClick={go}
            data-testid="resize-go"
            className="control flex items-center gap-2 bg-bone font-medium text-ground hover:opacity-90 disabled:bg-raise disabled:text-mute"
          >
            {copy.RESIZE}
            {picked && <span className="opacity-65">{perMonth(picked.pricePerMonth)}</span>}
          </button>
        </div>
      </div>
    </div>
  );
}

/** The live work, by name. A count is a number; a name is a decision. */
function Named({ sessions }: { sessions: Session[] }) {
  return (
    <div className="mt-1.5 space-y-1">
      {sessions.map((s) => (
        <div key={s.id} className="flex items-center gap-2 rounded-md bg-panel px-2.5 py-1.5">
          <span className="min-w-0 flex-1 truncate text-ui text-bone">{s.title}</span>
          {s.branch && <span className="min-w-0 truncate font-mono text-micro text-mute">{s.branch}</span>}
        </div>
      ))}
    </div>
  );
}

/** `17 January` — the date, in the words somebody reads it in. */
function on(when: string): string {
  return new Date(when).toLocaleDateString(undefined, { day: "numeric", month: "long" });
}

/**
 * When a month-term machine would go, before the server has said.
 *
 * **A estimate drawn only until the real answer arrives.** `releasesAt` is
 * what the server records once a release has been asked for; this is the
 * dialog's best guess *before* the button is pressed, because the sentence
 * has to be on the dialog that asks rather than on the one that confirms.
 */
function endOfMonth(): string {
  const now = new Date();
  return new Date(now.getFullYear(), now.getMonth() + 1, 1).toISOString();
}
