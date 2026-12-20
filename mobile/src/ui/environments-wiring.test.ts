/**
 * The Environment screen is reachable, and **nothing in this client writes
 * one**.
 *
 * **A rule rather than a test, because no test can enter this region.**
 * `vitest.config.ts` stubs `react-native` out and collects `src/**` and
 * `*.test.ts` only, so there is no renderer to ask and nothing under `app/` is
 * collected at all. `AGENTS.md` names this case: *a test checks what runs; a
 * rule checks what exists* — and `home-start-wiring.test.ts` is the same
 * arrangement for the same screen's other half.
 *
 * ## The half that matters
 *
 * `docs/which-surface.md`: *"Mobile reads and starts work. It writes no access
 * of any kind."* The approved prototype draws the same conclusion from the
 * other end — its mobile pose is titled *reads. no editor.* and spells it out:
 * "No picker, no toggle, no add row, no remove, and the environment's name
 * links nowhere."
 *
 * Both of those are **knowledge in a place where it does not act**, which
 * `AGENTS.md` opens on: *"a comment that records a hazard and prevents
 * nothing… Put the knowledge where it acts, not where it reads."* The whole
 * write half of the generated client is sitting in `src/api/generated/`,
 * already typed, one import from any screen — and every one of those writes is
 * a plausible, well-meant addition. An *Add a variable* row would be twenty
 * minutes' work and would breach a product rule whose only other enforcement
 * is a sentence in a document nobody is obliged to read.
 *
 * So the import is what is checked.
 */
import { readFileSync, readdirSync, statSync } from "node:fs";
import { describe, expect, it } from "vitest";

const read = (at: URL) => readFileSync(at, "utf8").replace(/\r\n/g, "\n");

const HOME = read(new URL("../../app/(tabs)/index.tsx", import.meta.url));
const SCREEN = read(new URL("../../app/environment.tsx", import.meta.url));

/**
 * Every write the generated environments client offers.
 *
 * Read **out of the generated module** rather than written down here, which is
 * `AGENTS.md`'s rule about a guard sharing a premise with the thing it guards:
 * a hand-kept list would go stale the moment the contract grows a tenth route,
 * and the new one would be the one nothing watches. The names are matched with
 * or without the `use` prefix, because the hook and the bare function are two
 * ways to make the same request.
 */
function writes(): string[] {
  const source = readFileSync(
    new URL("../api/generated/environments/environments.ts", import.meta.url),
    "utf8",
  );
  const found = new Set<string>();
  for (const m of source.matchAll(
    /^export const (create|change|delete|deselect|remove|select|set)(\w+)/gm,
  )) {
    found.add(`${m[1]}${m[2]}`);
  }
  return [...found];
}

/** Every hand-written source in this client. The generated ones are the subject. */
function sources(): URL[] {
  const out: URL[] = [];
  const walk = (at: URL) => {
    for (const entry of readdirSync(at)) {
      const next = new URL(`${entry}${statSync(new URL(entry, at)).isDirectory() ? "/" : ""}`, at);
      if (statSync(next).isDirectory()) {
        /* The generated client is where the writes are *declared*. The
           question is who calls them. */
        if (entry === "generated" || entry === "node_modules") continue;
        walk(next);
      } else if (/\.tsx?$/.test(entry) && !entry.endsWith(".test.ts")) {
        out.push(next);
      }
    }
  };
  walk(new URL("../../app/", import.meta.url));
  walk(new URL("../", import.meta.url));
  return out;
}

/** Which of `names` this text calls, as a call or as a hook. */
function calling(text: string, names: string[]): string[] {
  return names.filter((name) => {
    const hook = `use${name[0].toUpperCase()}${name.slice(1)}`;
    return new RegExp(`\\b(${name}|${hook})\\b`).test(text);
  });
}

describe("the generated writes are all still there to be found", () => {
  /**
   * The control, and the reason this is not a check that cannot fail.
   *
   * A reader that found nothing would make every assertion below pass over a
   * client that writes freely. Nine routes today; the floor is what matters.
   */
  it("finds the writes it is about", () => {
    const found = writes();
    expect(found.length).toBeGreaterThanOrEqual(9);
    expect(found).toContain("setEnvironmentVariables");
    expect(found).toContain("selectEnvironment");
    expect(found).toContain("deleteEnvironment");
  });

  /**
   * **A standing known-positive.** `AGENTS.md`: *"a healthy tree and a broken
   * detector both report nothing."* The desk implements every one of these
   * writes, so its own editor is the case this detector must still flag — and
   * it is checked on every run rather than once, by hand, when the detector
   * was written.
   */
  it("still finds the writes it was written for, where they are made", () => {
    const desk = read(
      new URL("../../../desktop/src/ui/config/environments/Environments.tsx", import.meta.url),
    );
    const found = calling(desk, writes());
    expect(found.length).toBeGreaterThan(4);
    expect(found).toContain("setEnvironmentVariables");
  });
});

describe("and this client makes none of them", () => {
  it("nowhere, in any hand-written source", () => {
    const names = writes();
    const offending = sources()
      .map((at) => ({ at: at.pathname.split("/mobile/")[1], made: calling(read(at), names) }))
      .filter((f) => f.made.length > 0);
    expect(
      offending.map((f) => `${f.at} calls ${f.made.join(", ")}`),
      "mobile reads and starts work; it writes no access of any kind — docs/which-surface.md",
    ).toEqual([]);
  });

  /* And the read it *does* make is still made, so the rule above is not
     satisfied by a client that stopped talking to the feature at all. */
  it("but it still reads them", () => {
    const feed = read(new URL("./environments/feed.ts", import.meta.url));
    expect(feed).toContain("useListEnvironments");
  });
});

describe("the screen is reachable", () => {
  it("is pushed from the project picker, which is where a project exists here", () => {
    expect(HOME).toContain('sheet === "project"');
    expect(HOME).toMatch(/pathname: "\/environment"/);
    /* Addressed by the project, because the project is the subject. */
    expect(HOME).toMatch(/params: \{ project: projectId \}/);
  });

  /**
   * Only when there is something to open.
   *
   * This client's rule for a pushed route — *a pushed route is entered
   * deliberately, from a control that only exists when there is something to
   * open* — and the prototype's *off states draw nothing*. A row that opened a
   * screen reading `Environment  None` would be both of those broken at once.
   */
  it("and the way in is absent when the project points at nothing", () => {
    expect(HOME).toContain('starting.reads === "nothing"');
    expect(HOME).toContain("startsWith(");
  });

  /** The three-way answer, not a `find`. See `starts.ts`. */
  it("asks for the server's three-way answer rather than looking one up", () => {
    expect(SCREEN).toContain("startsWith(");
    expect(SCREEN).toContain('starts.reads === "unreadable"');
    expect(SCREEN).not.toMatch(/environments\.data\.find/);
  });
});

describe("the four states are in the order that cannot lie", () => {
  /**
   * Waiting, then trouble, then absence, then the facts.
   *
   * **Trouble before absence is the one that has to be held.** A project is
   * missing from a list that failed to arrive exactly as it is missing from a
   * list that arrived without it, so a screen that asks *is the project here*
   * first says *That project is not here any more* over a refused request —
   * `STYLE.md` calls that the lie that costs the most trust, and this screen
   * shipped it for an hour.
   */
  it("asks what went wrong before it concludes the project is gone", () => {
    const at = (needle: string) => SCREEN.indexOf(needle);
    expect(at("{waiting ?")).toBeGreaterThan(0);
    expect(at("trouble ?")).toBeGreaterThan(at("{waiting ?"));
    expect(at("!project ?")).toBeGreaterThan(at("trouble ?"));
  });

  /** And the wait is a sentence rather than a spinner. */
  it("says what it is reading rather than spinning", () => {
    expect(SCREEN).toContain("<Waiting say={COPY.screen.reading} />");
    expect(SCREEN).not.toContain("ActivityIndicator");
  });
});

describe("and it draws nothing that could be pressed", () => {
  /**
   * The facts are `Text`, and that is the whole of what makes this a read.
   *
   * One `Pressable` on this screen, and it is the back chevron. A second one
   * is how a read grows an editor by increments — and it is exactly what the
   * prototype's "no picker, no toggle, no add row, no remove" forbids.
   */
  it("has one pressable, and it goes back", () => {
    const pressables = SCREEN.match(/<Pressable\b/g) ?? [];
    expect(pressables).toHaveLength(1);
    expect(SCREEN).toMatch(/onPress=\{\(\) => router\.back\(\)\}/);
  });

  it("has no field, no switch and no picker", () => {
    for (const forbidden of ["TextInput", "Switch", "<Picker", "useConfirm", "Alert.alert"]) {
      expect(SCREEN, `the read surface grew a ${forbidden}`).not.toContain(forbidden);
    }
  });
});
