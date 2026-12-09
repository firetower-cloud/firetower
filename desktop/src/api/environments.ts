import { listHosts } from "./generated/hosts/hosts";
import type { Host } from "./generated/model";
/* The three words a machine being made wears come from the copy module
   rather than being spelled again here — they were approved as a set and
   are compared against the prototype character by character. */
import * as copy from "~/ui/config/machines-copy";

/**
 * Which machine this environment is on.
 *
 * Identity comes from the compute and nothing else. It used to fold an SSH
 * connection flagged `sameMachine` into `local`, so the machine hosting
 * Firetower could hold two rows — and picking the one the control plane is
 * not in meant asking Firetower to ssh to the machine it is already sitting
 * on. That is not a mode of "this server"; it is another machine that happens
 * to be underneath us, and it is chosen like any other.
 *
 * Every machine is reached over ssh. A row of any other kind is a retired one
 * — the control plane's own container, which no longer runs agents — and
 * `listHosts` does not return those, so nothing here is ever drawn from one.
 * It still has to be keyed apart from the rest rather than grouped with them.
 */
export function machineKey(host: Host): string {
  const compute = host.compute;
  if (compute.type !== "Server") return `retired:${host.id}`;
  return `ssh:${compute.host}:${compute.port ?? 22}`;
}

/**
 * The word beside a machine's name.
 *
 * Four, not two: a machine ssh got into and found no worker on is not
 * unreachable — the key worked, the address is right — and saying it was sent
 * people to check the wrong thing. The diagnosis already knows which; this
 * only says it.
 *
 * **Lower case, and about the machine rather than about its record.** The
 * drawing says `ready`, `needs setup`, `not answering` — what you would say
 * out loud. `Online` is a field name, and a row that reads "this Mac · Online"
 * is the wire showing through.
 *
 * ## Three more, for a machine that is still being made
 *
 * `coming up`, `waiting for stock` and `could not be made`. **The existing
 * four are untouched**, and that is deliberate rather than incidental: a
 * machine somebody added themselves has no lease, so it cannot reach any of
 * the three, and every row on every self-hosted installation reads exactly
 * what it read before this existed.
 *
 * **`needs setup` is reused rather than duplicated.** A machine we made
 * whose worker did not take is in exactly the state an attached one is, with
 * the same words and the same button beside it. Giving it its own recovery
 * path is how one product becomes two.
 */
export function stateLabel(
  host: Host,
): "ready" | "draining" | "needs setup" | "not answering" | "coming up" | "waiting for stock" | "could not be made" {
  /* The lease first, and only while there is no machine behind it yet. From
     `installing` onwards there is an address and the four existing answers
     are the true ones — including `needs setup`, which is where a rented
     machine whose worker did not install belongs. */
  switch (host.lease?.state) {
    case "awaiting_stock":
      return copy.WAITING_FOR_STOCK;
    case "requested":
    case "provisioning":
      return copy.COMING_UP;
    case "failed":
      return copy.COULD_NOT_BE_MADE;
    default:
      break;
  }
  if (host.drained || host.state === "Draining") return "draining";
  if (host.state === "Online") return "ready";
  /* Still being installed on, and not yet answering: that is coming up
     rather than broken. A machine Firetower Cloud has handed over but that
     has never said hello has not failed at anything yet.

     **`isBeingMade` and deliberately not `isStillSettling`.** Once ssh
     answers this falls through to `needs setup`, and that is the resting
     place a machine whose worker never took has to reach: the install is
     bounded, and when it gives up the lease is left `installing` rather
     than moved to `failed` — see `provision.rs`. Reading the lease here
     would leave a permanently dead machine breathing *coming up* for ever,
     which is the one thing worse than a fault word fifteen seconds early. */
  if (isBeingMade(host)) return copy.COMING_UP;
  return reachedTheMachine(host) ? "needs setup" : "not answering";
}

/**
 * Whether this is a machine Firetower Cloud made, rather than one somebody
 * added themselves.
 *
 * **`false` on every machine in every self-hosted installation**, because
 * `lease` is null on every row that has ever existed and nothing but renting
 * writes it.
 */
export function isRented(host: Host): boolean {
  return host.lease != null;
}

/**
 * Whether there is no machine behind this row yet.
 *
 * **Not the same question as "is it online".** A machine being made is
 * `Unreachable` for most of a minute — measured at 55 seconds from create to
 * Online on a real `cx23` — and reading that as a failure is what put a
 * brick dot on a perfectly healthy provision.
 *
 * `installing` counts: Firetower Cloud has handed over an address and this
 * control plane is running `install/worker.sh` on it. Nothing has gone
 * wrong, and nothing will have until the worker fails to arrive.
 *
 * **`false` on every machine in a self-hosted installation**, because they
 * have no lease.
 */
export function isBeingMade(host: Host): boolean {
  switch (host.lease?.state) {
    case "requested":
    case "provisioning":
    case "awaiting_stock":
      return true;
    case "installing":
      return host.state !== "Online" && !reachedTheMachine(host);
    default:
      return false;
  }
}

/**
 * Whether this row is still settling and the list should keep asking.
 *
 * **Not the same question as [`isBeingMade`], and that is the bug this
 * exists for.** `isBeingMade` answers *is there a machine behind this row
 * yet*, which stops being true the moment ssh answers — and ssh answers
 * about fifteen seconds before the worker does. The list polled on
 * `isBeingMade`, so it went quiet in exactly that window: the row froze on
 * *needs setup* and *worker not installed*, and nothing asked again until
 * somebody reloaded the page. The machine was fine the whole time.
 *
 * So this asks the only question a poll should ask — **is anything still
 * expected to change** — and reads it off the lease, which is the thing
 * that knows. A lease leaves `installing` when the worker has said hello
 * (`ready`) or when it has given up (`failed`), and both are the end of the
 * story. Until then there is more coming, whether or not ssh is answering.
 *
 * **`false` on every machine in a self-hosted installation**, because they
 * have no lease — so nothing starts polling anywhere that did not before.
 */
export function isStillSettling(host: Host): boolean {
  switch (host.lease?.state) {
    case "requested":
    case "provisioning":
    case "awaiting_stock":
    case "installing":
      return true;
    default:
      return false;
  }
}

/**
 * Where the address Firetower Cloud handed over has not arrived yet.
 *
 * **A machine being made has a placeholder in `compute`** — TEST-NET-3,
 * which nothing dials — until `provision::point_at` writes the real one.
 * Drawing it would show somebody a documentation address for the machine
 * they just bought, which is worse than showing nothing: an absence reads
 * as *not yet*, and a wrong address reads as *this is where it is*.
 */
const NOWHERE_YET = "203.0.113.0";

export function hasNoAddressYet(host: Host): boolean {
  if (host.lease == null) return false;
  const compute = host.compute;
  return compute.type === "Server" && compute.host === NOWHERE_YET;
}

/**
 * Whether a machine still has something to settle, so its readiness is
 * worth asking about again.
 *
 * **The predicate that decides whether anything polls.** A machine that is
 * Online with every required check answered is finished, and asking again
 * is a request a minute for ever on a fleet nothing is happening to.
 *
 * `checks.length === 0` counts as unsettled on purpose: it is the state a
 * panel is in before its first answer arrives, and before this existed that
 * first answer was also the last one — `ssh` and `Worker` sat unanswered
 * long after the machine was genuinely up.
 */
export function stillSettling(
  host: Host,
  checks: { required: boolean; available: boolean }[],
): boolean {
  if (host.state !== "Online") return true;
  if (checks.length === 0) return true;
  return checks.some((c) => c.required && !c.available);
}

/**
 * Which mark the row wears: one of the four it always wore, or one of the
 * two a machine being made wears.
 *
 * `making` breathes and `queued` does not — see `.st` in `styles.css`.
 */
export function stateMark(host: Host): "ok" | "warn" | "bad" | "making" | "queued" {
  if (host.lease?.state === "awaiting_stock") return "queued";
  if (isBeingMade(host)) return "making";
  if (host.state === "Online") return "ok";
  if (host.state === "Draining" || reachedTheMachine(host)) return "warn";
  return "bad";
}

/** Whether the last attempt got onto the machine and failed only after that. */
export function reachedTheMachine(host: Host): boolean {
  return host.diagnosis?.cause === "WorkerMissing" || host.diagnosis?.cause === "ProtocolMismatch";
}

export function environmentLabel(host: Host): string {
  return host.name;
}

/** Where a machine is: `user@host:port`, as ssh takes it. */
export function connectionLabel(host: Host): string {
  const c = host.compute;
  if (c.type === "Server")
    return `${c.user ? `${c.user}@` : ""}${c.host}${c.port ? `:${c.port}` : ""}`;
  return host.name;
}

export type Machine = {
  key: string;
  /** What you call it. */
  label: string;
  /** Where it is, when that is a different thing from what you call it. */
  address?: string;
  hosts: Host[];
};

export function machines(hosts: Host[]): Machine[] {
  const result = new Map<string, Machine>();
  for (const host of hosts) {
    const key = machineKey(host);
    let machine = result.get(key);
    if (!machine) {
      machine = {
        key,
        // What you call it, never where it is: a list of addresses is a list
        // nobody can read. `create_host` fills the name in from the address
        // when the form left it blank, so there is always one.
        label: host.name,
        address: host.compute.type === "Server" ? connectionLabel(host) : undefined,
        hosts: [],
      };
      result.set(key, machine);
    }
    machine.hosts.push(host);
  }
  return [...result.values()];
}

/** How a machine is named in a list: what you call it, and where it is. */
export function machineLabel(machine: Machine): string {
  return machine.address && machine.address !== machine.label
    ? `${machine.label} · ${machine.address}`
    : machine.label;
}

/**
 * `user@host:port`, split the way the server splits it.
 *
 * Mirrors `ft_core::parse_destination`, and only so the form can say what the
 * machine will be called before it is added. The server parses it again and its
 * answer is the one that is stored — which is why the rules here are copied
 * rather than improved on.
 */
export function parseDestination(input: string): { user?: string; host: string; port?: number } {
  let text = input.trim();
  // The same thing written as a URL, which is how a provider's console tends to
  // offer it.
  if (text.startsWith("ssh://")) text = text.slice("ssh://".length);

  const at = text.indexOf("@");
  const user = at > 0 && at < text.length - 1 ? text.slice(0, at) : undefined;
  const rest = user === undefined ? text : text.slice(at + 1);

  // `[::1]:2222` is the one unambiguous way to write an address and a port
  // together, so it is the one place brackets mean anything.
  if (rest.startsWith("[")) {
    const close = rest.indexOf("]");
    if (close !== -1) {
      const port = Number(rest.slice(close + 2));
      return {
        user,
        host: rest.slice(1, close),
        port: rest[close + 1] === ":" && Number.isInteger(port) ? port : undefined,
      };
    }
  }

  // Elsewhere a colon is only a port when there is exactly one of them. An IPv6
  // address written bare has several, and splitting on the first would quietly
  // hand back a truncated address.
  const colon = rest.indexOf(":");
  if (colon !== -1 && !rest.slice(colon + 1).includes(":")) {
    const port = Number(rest.slice(colon + 1));
    if (Number.isInteger(port) && port > 0 && port < 65536) {
      return { user, host: rest.slice(0, colon), port };
    }
  }
  return { user, host: rest, port: undefined };
}

/**
 * Wait for a machine to come up after its worker was installed.
 *
 * Installing returns when the binary is in place; the supervisor then
 * reconnects on its own task, and the row says Online a few seconds later.
 * Refreshing the instant the install returned showed the old diagnosis and a
 * "check again" that somebody had to press — so this watches the list until
 * the machine answers, or gives up after a while and lets the panel say what
 * it sees.
 */
export async function waitForOnline(id: string, seconds = 45): Promise<Host | undefined> {
  for (let i = 0; i < seconds; i++) {
    const hosts = await listHosts().catch(() => [] as Host[]);
    const host = hosts.find((h) => h.id === id);
    if (host?.state === "Online") return host;
    await new Promise((r) => setTimeout(r, 1000));
  }
  return undefined;
}
