/**
 * The Usage pane's rules, asserted where they live.
 *
 * Everything in `usage-rules.ts` is a function of its arguments, so none of
 * this needs a DOM — and the things worth protecting are the ones a reader of
 * the screen would otherwise have to take on trust: that a part which exists
 * never rounds to nothing, that a window nobody has seen before still reads as
 * English, that a quota is coloured by its number rather than by the word
 * beside it, and that the series hues are declared to live in exactly three
 * places.
 *
 * The rendered half — *are they actually only in those three places* — is in
 * `usage.test.tsx`, because that one can only be answered off markup.
 */
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import type { Directory, Group, Limit, Totals } from "~/api/generated/model";
import {
  BREADTH,
  GROUPS,
  METER_FILL,
  OFFERED,
  RANGES,
  SEARCHABLE,
  SERIES_FRAMES,
  SORTS,
  GROUPS_MANY,
  ceiling,
  columnFull,
  consumptionAsk,
  dayKey,
  columnLabel,
  detail,
  folder,
  fuller,
  fullness,
  LEVELS_START,
  levelsAfter,
  liveModels,
  maySwap,
  offerable,
  meterWidth,
  modelsByWeight,
  peak,
  perConversation,
  percent,
  periodOf,
  plural,
  resets,
  rowKey,
  scopeIsFixed,
  scopeMatches,
  scopeName,
  seriesIn,
  share,
  sortSay,
  splitSort,
  thenOptions,
  tokensText,
  tone,
  unnamed,
  untilText,
  usedSaid,
  whenSaid,
  windowSaid,
  type GroupKey,
  type Levels,
  type SortKey,
} from "./usage-rules";

/**
 * The clock this file was handed, read before anything touches it.
 *
 * Both halves matter: the variable, because restoring it wrongly is the bug;
 * and the *offset*, because a restore that puts the variable back and leaves
 * V8 on another zone would be the same failure wearing a tidier face.
 *
 * `zone` is the third, and it is here because that sentence came true on
 * Windows — see the restore below. It is the name of the zone this file
 * started in, which is the only way to ask for that zone back by name.
 */
const WHENEVER = Date.UTC(2026, 5, 15, 12);
const BEFORE = {
  had: "TZ" in process.env,
  tz: process.env.TZ,
  zone: Intl.DateTimeFormat().resolvedOptions().timeZone,
  offset: new Date(WHENEVER).getTimezoneOffset(),
  hours: new Date(WHENEVER).getHours(),
};

/** What the clock was *inside* the suite that moves it. See below. */
const DURING: { offset: number | null } = { offset: null };

/* ── the containment rule, as it is declared ────────────────────────── */

describe("where a series hue may appear", () => {
  /**
   * **The list is the decision, so it is written down twice on purpose.**
   *
   * `usage.test.tsx` reads the rendered pane and asserts every
   * `--color-series-` sits inside one of these. That check is only as strong
   * as this list: adding `usage-row-meter` here would make a drifted screen
   * pass. So the list itself is pinned, and widening it fails here first —
   * which is the point at which somebody has to say out loud that they are
   * changing what `STYLE.md` promises.
   */
  it("is exactly the chart, the key and the layer that reads either", () => {
    expect([...SERIES_FRAMES]).toEqual(["usage-chart", "usage-key", "usage-tip"]);
  });

  /** A hue cannot be had without naming the frame it is painted in. */
  it("hands back the frame's id with the hue", () => {
    const chart = seriesIn("usage-chart", ["a", "b"]);
    expect(chart.testId).toBe("usage-chart");
    expect(chart.hue("a")).toBe("var(--color-series-1)");
    expect(chart.hue("b")).toBe("var(--color-series-2)");
  });

  /**
   * Past four the tail folds into the ground ramp rather than taking a fifth
   * hue, because a fold is a shape decision and a fifth hue would be a new
   * hue — one that would have to clear the same gate the four did.
   */
  it("folds past the fourth model rather than inventing a fifth hue", () => {
    const key = seriesIn("usage-key", ["a", "b", "c", "d", "e", "f"]);
    expect(key.hue("d")).toBe("var(--color-series-4)");
    expect(key.hue("e")).toBe("var(--color-mute)");
    expect(key.hue("f")).toBe("var(--color-mute)");
    expect(key.hue("nothing-on-this-page")).toBe("var(--color-mute)");
  });

  /** And a ledger row's meter is not a hue at all. */
  it("fills the ledger meter with the ground ramp", () => {
    expect(METER_FILL).toBe("var(--color-dim)");
    expect(METER_FILL).not.toContain("series");
  });
});

/* ── numbers people read ────────────────────────────────────────────── */

describe("the figures", () => {
  it("abbreviates a token count the way the headline reads it", () => {
    expect(tokensText(0)).toBe("0");
    expect(tokensText(999)).toBe("999");
    expect(tokensText(112_000)).toBe("112K");
    expect(tokensText(215_500)).toBe("215.5K");
    expect(tokensText(3_300_000)).toBe("3.3M");
    expect(tokensText(2_000_000_000)).toBe("2B");
  });

  /**
   * **Rounding is kept away from both ends.** A part that is there at all
   * must not read as nothing, and one that is short of everything must not
   * read as all of it — either would deny what the breakdown is for.
   */
  it("never rounds a part to none or to all of it", () => {
    expect(share(1, 1000)).toBe("<1%");
    expect(share(999, 1000)).toBe(">99%");
    expect(share(1000, 1000)).toBe("100%");
    expect(share(0, 1000)).toBe("");
    expect(share(5, 0)).toBe("");
    expect(share(440, 1000)).toBe("44%");
  });

  /** A decimal that is always zero is a decimal nobody reads. */
  it("gives a quota a tenth only where there is one", () => {
    expect(percent(68)).toBe("68%");
    expect(percent(77.5)).toBe("77.5%");
    expect(percent(91.04)).toBe("91%");
  });

  it("counts things in words, singular where it should be", () => {
    expect(plural(1, "turn")).toBe("1 turn");
    expect(plural(1284, "turn")).toBe("1,284 turns");
    expect(plural(1, "person", "people")).toBe("1 person");
    expect(plural(9, "person", "people")).toBe("9 people");
  });

  /**
   * 1.4 and 2.3 are different kinds of session, and "2 each" would be the
   * same sentence for both.
   */
  it("says how many turns a conversation took, to a tenth below ten", () => {
    const t = (turns: number, conversations: number) => ({ turns, conversations }) as Totals;
    expect(perConversation(t(1284, 173))).toBe("1,284 turns, about 7.4 each.");
    expect(perConversation(t(400, 20))).toBe("400 turns, about 20 each.");
    expect(perConversation(t(5, 0))).toBe("5 turns.");
    expect(perConversation(t(1, 1))).toBe("1 turn, about 1 each.");
  });

  /** A nice round ceiling that halves cleanly, so the two gridlines read. */
  it("picks a ceiling a gridline can halve", () => {
    expect(ceiling(0)).toBe(1);
    expect(ceiling(214_000)).toBe(240_000);
    expect(ceiling(1)).toBe(1);
    expect(ceiling(9_500)).toBe(10_000);
  });
});

describe("a column of the chart", () => {
  const nov18 = "2026-11-18T00:00:00.000Z";
  const nov1 = "2026-11-01T00:00:00.000Z";

  /* **Exact, not `/^Nov \d\d$/`.** The loose pattern is what let the
     timezone bug through: "Nov 17" matched it as happily as "Nov 18", so the
     assertion passed in every timezone while the label was wrong in half of
     them. A test that cannot tell the right answer from the neighbouring one
     is not checking the thing it is named for. */
  it("says what the axis has room for", () => {
    expect(columnLabel(nov18, "day")).toBe("Nov 18");
    expect(columnLabel(nov18, "month")).toBe("Nov");
    expect(columnLabel(nov1, "month")).toBe("Nov");
  });

  /** And the hover says what the axis could not: the year, and which week. */
  it("says what the axis could not", () => {
    expect(columnFull(nov18, "day")).toBe("Nov 18");
    expect(columnFull(nov18, "week")).toBe("Week of Nov 18");
    expect(columnFull(nov18, "month")).toBe("Nov 2026");
    expect(columnFull(nov1, "month")).toBe("Nov 2026");
  });

  /**
   * **The timezone, which is the whole of this bug.**
   *
   * A column's `start` is where the database cut the bucket, handed over as
   * an instant. Read with `getDate()` it answers *what wall clock did this
   * reader have at that moment*, and west of UTC that is the day before — so
   * every column on a Los Angeles screen was labelled with yesterday, and a
   * month bucket with last month. Nothing about the data moved; only the
   * question did.
   *
   * Run under a real negative offset rather than by faking one, because the
   * bug is in a platform API and the fake would have to reimplement it.
   * `process.env.TZ` is honoured by V8 at assignment, so the whole block runs
   * in Los Angeles and hands the clock back afterwards.
   */
  describe("read eight hours west of UTC", () => {
    beforeAll(() => {
      process.env.TZ = "America/Los_Angeles";
      DURING.offset = new Date(WHENEVER).getTimezoneOffset();
    });
    /**
     * **`process.env.TZ = undefined` writes the string `"undefined"`**, which
     * is not a zone V8 knows, so it silently falls back to **UTC** — and
     * every test after this block then runs at the one offset where a
     * timezone bug is invisible, on any machine that does not export `TZ`.
     * That is what CI is.
     *
     * The key is deleted where it was absent, and `the clock is handed back`
     * below asserts it rather than trusting it. Third time something in this
     * area has been kinder than the server: the loose assertion, the
     * local-midnight mock, and this.
     *
     * **Deleting is not enough on Windows, and the assertion below is what
     * found that.** On `depot-windows-2022`, Node 22: setting `TZ` moved the
     * clock, deleting it removed the variable — `restores the variable
     * exactly` passed — and the clock stayed in Los Angeles. Exactly the
     * failure the comment on `BEFORE` describes, arriving from the other
     * direction: the variable back, V8 left in another zone. Everything
     * after this block would have run on Los Angeles time.
     *
     * So the zone is asked for **by name** before the variable goes, which
     * works on every platform for the same reason moving the clock worked in
     * the first place: an assignment is honoured. The delete then takes the
     * variable away, which on POSIX re-detects the same zone from the host
     * and on Windows was measured to leave the clock alone — and leaving it
     * alone is now the right answer, because it has just been put back.
     *
     * That reasoning is from a CI log rather than from a Windows machine. If
     * it is ever wrong, the two assertions below say so loudly rather than
     * stranding the rest of this file, which is the whole point of them.
     */
    afterAll(() => {
      if (BEFORE.had) process.env.TZ = BEFORE.tz as string;
      else {
        process.env.TZ = BEFORE.zone;
        delete process.env.TZ;
      }
    });

    /** The harness itself, or the three below pass by not having moved. */
    it("is actually in another timezone", () => {
      expect(new Date(nov18).getDate()).toBe(17);
      expect(new Date(nov1).getMonth()).toBe(9);
    });

    it("still names the day the bucket started", () => {
      expect(columnLabel(nov18, "day")).toBe("Nov 18");
      expect(columnFull(nov18, "day")).toBe("Nov 18");
      expect(columnFull(nov18, "week")).toBe("Week of Nov 18");
    });

    /** The month bucket is the louder half: it names the wrong *month*. */
    it("still names the month the bucket started", () => {
      expect(columnLabel(nov1, "month")).toBe("Nov");
      expect(columnFull(nov1, "month")).toBe("Nov 2026");
    });

    /** And a bucket that crosses a year boundary does not lose the year. */
    it("does not walk back over a new year", () => {
      expect(columnFull("2027-01-01T00:00:00.000Z", "month")).toBe("Jan 2027");
    });
  });

  /**
   * Rounded to the day, so the query key is stable across renders —
   * otherwise every tick of the clock is a new request for the same answer.
   */
  it("asks for whole days, so the same answer is asked for once", () => {
    const morning = periodOf("d14", new Date(2026, 10, 26, 9, 14, 3));
    const evening = periodOf("d14", new Date(2026, 10, 26, 21, 55, 41));
    expect(morning).toEqual(evening);
    expect(new Date(morning.from).getDate()).toBe(13);
  });

  it("covers the period the segment names", () => {
    const { from, to } = periodOf("m12", new Date(2026, 10, 26, 12));
    const days = (new Date(to).getTime() - new Date(from).getTime()) / 86_400_000;
    expect(Math.round(days)).toBe(RANGES.m12.days);
  });
});

/**
 * The clock is handed back, and that is asserted rather than trusted.
 *
 * Declared after the suite that moves it, because Vitest runs suites in the
 * order they are written — so this is the first thing that runs once the
 * `afterAll` above has had its say, and everything below it is covered by
 * the same restore.
 *
 * **Two assertions, because one of them is blind on the machine the bug
 * matters most on.** The bug only exists where `TZ` is *absent* — exporting
 * it makes the broken restore write back a real string — and absent is what
 * a CI runner is.
 *
 * On such a machine at any offset but zero, the offset check fails outright:
 * that is the *would fail at UTC and pass at the real offset* test, and it is
 * the one that fails here, at +3. On such a machine already at UTC the
 * offset is zero either way and that check goes quiet — so the environment
 * check is what catches it there, because the broken restore leaves `TZ`
 * **present**, holding the five letters `undefined`, where it was absent
 * before. Verified both ways by reverting the restore.
 */
describe("the clock is handed back", () => {
  it("restores the variable exactly, including its absence", () => {
    expect("TZ" in process.env).toBe(BEFORE.had);
    expect(process.env.TZ).toBe(BEFORE.tz);
    /* The specific wrong value: `process.env.TZ = undefined` stringifies. */
    expect(process.env.TZ).not.toBe("undefined");
  });

  /**
   * **This is the one that fires on Windows, and it has already fired once.**
   * The variable came back and the clock did not, which is the failure the
   * header of this file names and the reason the restore now asks for the
   * zone by name. Deleting alone satisfies the test above and not this one.
   */
  it("restores the offset, not merely the variable", () => {
    expect(new Date(WHENEVER).getTimezoneOffset()).toBe(BEFORE.offset);
    expect(new Date(WHENEVER).getHours()).toBe(BEFORE.hours);
  });

  /**
   * **And the clock really was moved**, or the two above pass by nothing
   * having happened at all.
   *
   * Asserted against Los Angeles' own June offset rather than against "it
   * differs from this machine's", which would itself only pass outside Los
   * Angeles — the same shape of defect one level up.
   */
  it("ran after a suite that really moved the clock", () => {
    expect(DURING.offset).toBe(420);
  });
});

/* ── the ledger ─────────────────────────────────────────────────────── */

const row = (g: Partial<Group>): Group =>
  ({
    conversations: 0,
    models: [],
    people: 0,
    pricedRows: 0,
    rows: 0,
    tasks: 0,
    tokens: 0,
    turns: 0,
    workspaces: 0,
    ...g,
  }) as Group;

describe("a ledger row", () => {
  /**
   * **The task pair has gone from here because it has gone from `unnamed`.**
   * It said *Title unavailable* for a task whose title did not come back and
   * *No task assigned* for work filed against none — two facts worth telling
   * apart, and neither reachable now that `task` is not a grouping the
   * pickers offer. Asserting them against a `by` nothing can produce would be
   * a test holding the only remaining copy of a removed string.
   *
   * **Subscription is the surviving case and carries the point.** The
   * assertion that matters is that a dimension can still say *why* rather
   * than falling to `Unknown`, so the shape is checked by the one dimension
   * that still does it rather than by the one that used to do it twice.
   */
  it("says why it has no name, rather than saying nothing", () => {
    expect(unnamed(row({}), "subscription")).toBe("No subscription");
    expect(unnamed(row({}), "model")).toBe("Unknown");
    expect(unnamed(row({ key: "gpt-5.1-codex" }), "model")).toBe("gpt-5.1-codex");
    /* And no grouping anybody can ask for says anything about a task. */
    for (const by of OFFERED) {
      expect(unnamed(row({}), by)).not.toContain("task");
      expect(unnamed(row({ key: "FIRE-377" }), by)).not.toContain("task");
    }
  });

  /** A row filed against nothing is a real row and is named `none`. */
  it("is named by its own key, or by `none`", () => {
    expect(rowKey(row({ key: "FIRE-412" }))).toBe("FIRE-412");
    expect(rowKey(row({}))).toBe("none");
    expect(rowKey(row({ key: null }))).toBe("none");
  });

  /**
   * **Person and the default arm read `workspaces` where they read `tasks`.**
   * Both counts come back on every row from the one detail query, so this is
   * a choice of which true number to say rather than a relabelling — and the
   * one chosen is the one that is never zero, where the task count was zero
   * on every row of an installation that never connected a tracker.
   *
   * The rows are given both counts deliberately. Reading `workspaces` while
   * `tasks` is set to something different is what makes the substitution
   * provable: a revert to `g.tasks` fails here rather than passing on two
   * numbers that happened to agree.
   */
  it("describes itself in the terms its dimension is about", () => {
    expect(detail(row({ workspaces: 9, tasks: 4, conversations: 31 }), "person")).toBe(
      "9 workspaces, 31 conversations",
    );
    expect(detail(row({ people: 1, turns: 7 }), "model")).toBe("1 person, 7 turns");
    expect(detail(row({ turns: 2 }), "workspace")).toBe("2 turns");
    expect(detail(row({ workspaces: 3, tasks: 8, people: 2 }), "repository")).toBe("3 workspaces, 2 people");
    /* And no grouping anybody can ask for counts in tasks. */
    for (const by of OFFERED) {
      expect(detail(row({ workspaces: 2, tasks: 5, conversations: 3, people: 4, turns: 6 }), by)).not.toContain("task");
    }
  });

  /**
   * **A child never reaches its parent's length**, or it reads as equal to
   * it; and nothing is shorter than 4%, or a row that did something reads as
   * a row that did nothing.
   */
  it("is as long as its share, with both ends held off", () => {
    expect(meterWidth(100, 100, false)).toBe(100);
    expect(meterWidth(50, 100, false)).toBe(50);
    expect(meterWidth(1, 100_000, false)).toBe(4);
    expect(meterWidth(100, 100, true)).toBe(68);
    expect(meterWidth(0, 100, true)).toBe(4);
  });
});

describe("the models on a page", () => {
  const series = [
    { models: [{ model: "a", tokens: 10 }, { model: "b", tokens: 40 }] },
    { models: [{ model: "a", tokens: 10 }, { model: "c", tokens: 5 }] },
  ];

  /**
   * One order for the whole page. The server orders each bucket by what it
   * did *in that bucket*, which is right for a list and wrong for a stack —
   * the segments would reshuffle column to column and the chart would read as
   * noise.
   */
  it("ranks by the whole period, not by one bucket", () => {
    expect(modelsByWeight(series)).toEqual(["b", "a", "c"]);
  });

  it("drops the zeroes and keeps the page's order", () => {
    const order = modelsByWeight(series);
    expect(
      liveModels(
        [
          { model: "c", tokens: 5 },
          { model: "a", tokens: 0 },
          { model: "b", tokens: 1 },
        ],
        order,
      ).map((m) => m.model),
    ).toEqual(["b", "c"]);
  });
});

/* ── the controls ───────────────────────────────────────────────────── */

describe("the sort, as one sentence", () => {
  /** Eight sentences, and no ALL-CAPS anywhere in any of them. */
  it("offers eight, and none of them shouts", () => {
    expect(SORTS).toHaveLength(8);
    /* Asked of every grouping a control can reach rather than of one, which
       is what it was: `__` is filled from the grouping, so one grouping only
       proves one substitution. */
    for (const by of OFFERED) {
      for (const s of SORTS) {
        const said = sortSay(s.key, by);
        expect(said).not.toMatch(/\b[A-Z]{2,}\b/);
        expect(said).not.toContain("__");
      }
    }
  });

  /**
   * The breadth pair is the one that changes with the grouping: a workspace's
   * turns and a model reaching people are both breadth, and neither is the
   * other's column.
   *
   * **Person still says *tasks*, and that is checked rather than tolerated.**
   * The server orders this sort by `COUNT(DISTINCT c.task_key)`, so the noun
   * is what is actually being counted; renaming it to *workspaces* while the
   * control plane sorts by the task key would be a label standing in for a
   * question it no longer agrees with. The word survives the tracker leaving
   * the product because the column it names has not left the ledger — see
   * `BREADTH` in `usage-rules.ts`. It is asserted here so that the day the
   * server's half lands, this fails and is changed deliberately rather than
   * drifting into a sort control that names a column nobody orders by.
   *
   * **And the nouns differ from each other**, which is the assertion a single
   * grouping cannot make: one `BREADTH` map returning one constant for
   * everything would pass every per-grouping check taken alone.
   */
  it("names what breadth counts, per grouping", () => {
    expect(sortSay("breadth:desc", "workspace")).toBe("most turns first");
    expect(sortSay("breadth:asc", "person")).toBe("fewest tasks first");
    expect(sortSay("breadth:desc", "model")).toBe("most people first");
    expect(sortSay("tokens:desc", "workspace")).toBe("most tokens first");
    expect(sortSay("name:asc", "workspace")).toBe("A to Z");
    expect(new Set(OFFERED.map((by) => sortSay("breadth:desc", by))).size).toBeGreaterThan(1);
  });

  /**
   * Every grouping has a word for it, or the sentence comes out broken.
   *
   * **Over `GROUPS` rather than over `OFFERED`, deliberately.** `GROUPS` is
   * the vocabulary and is wider than the menu since the tracker left: `task`
   * is still a dimension the server groups by, and a `by` arriving from
   * anywhere this screen does not control must still compose a sentence
   * rather than *most undefined first*.
   */
  it("has a breadth noun for every way of grouping", () => {
    for (const k of Object.keys(GROUPS)) expect(BREADTH[k as keyof typeof BREADTH]).toBeTruthy();
    expect(Object.keys(GROUPS).length).toBeGreaterThan(OFFERED.length);
  });

  it("is two query parameters wearing one label", () => {
    expect(splitSort("tokens:desc")).toEqual({ sort: "tokens", direction: "desc" });
    expect(splitSort("name:asc")).toEqual({ sort: "name", direction: "asc" });
  });

  /** Every sentence the menu offers is one the query can be asked. */
  it("only offers sorts the wire knows", () => {
    for (const s of SORTS) {
      const { sort, direction } = splitSort(s.key as SortKey);
      expect(["tokens", "recent", "breadth", "name"]).toContain(sort);
      expect(["asc", "desc"]).toContain(direction);
    }
  });
});

describe("saying more than one of a thing", () => {
  /**
   * **`repository` + `s` is `repositorys`.** The remainder row was the only
   * place on the pane that pluralised a dimension, and it did it by adding a
   * letter — so *12 more repositorys*, *7 more persons*, *4 more directorys*
   * — one line away from `detail()`, which says *people* correctly.
   */
  it("has a real plural for every way of grouping", () => {
    expect(GROUPS_MANY.repository).toBe("repositories");
    expect(GROUPS_MANY.person).toBe("people");
    expect(GROUPS_MANY.directory).toBe("directories");
    for (const k of Object.keys(GROUPS) as (keyof typeof GROUPS)[]) {
      expect(GROUPS_MANY[k]).toBeTruthy();
      /* And none of them is the singular with a letter stuck on, which is
         what the bug was: a map that agreed with `+ "s"` everywhere would
         pass a weaker version of this while fixing nothing. */
      expect(GROUPS_MANY[k]).not.toBe(`${GROUPS[k]}`);
    }
    expect(plural(12, `more ${GROUPS.repository}`, `more ${GROUPS_MANY.repository}`)).toBe(
      "12 more repositories",
    );
    expect(plural(1, `more ${GROUPS.repository}`, `more ${GROUPS_MANY.repository}`)).toBe(
      "1 more repository",
    );
  });
});

/** Every pair, legal or not, as a starting point. */
const ALL_GROUPS = Object.keys(GROUPS) as GroupKey[];
const EVERY_PAIR: Levels[] = ALL_GROUPS.flatMap((group) =>
  (["", ...ALL_GROUPS] as (GroupKey | "")[]).map((then) => ({ group, then })),
);

/**
 * **Every control that can move the two levels, named.**
 *
 * The defect this exists for: `maySwap` gated the swap so it could not make
 * a pair the Then-by menu refuses to offer, and the *scope picker* made the
 * same kind of pair one control along. Three of these were protected only by
 * their own menu's option list; the fourth had nothing at all.
 *
 * So each is written as *what it asks for*, and asserted to land offerable
 * from every pair the product can actually hold. That is every *offerable*
 * pair, and no more, because `LEVELS_START` is offerable and `levelsAfter`
 * keeps every write offerable — so an illegal pair is a state nothing can
 * reach, and starting from one would be testing a precondition rather than
 * the rule. Both halves of that induction are asserted below.
 *
 * What binds the controls in the product is `useLevels`, which owns the only
 * setter; `the levels have one writer` is what stops a fifth slipping past.
 */
const MOVERS: Record<string, (at: Levels) => Levels> = {
  /* The Group-by menu, asked for anything — not only the values it offers,
     because what protects the pair must not be the menu's own list. */
  "group-by menu": (at) => levelsAfter({ group: "model", then: at.then }),
  "then-by menu": (at) => levelsAfter({ group: at.group, then: "model" }),
  /* Only drawn where the swapped pair is offerable, and clamped even so. */
  swap: (at) => (maySwap(at.group, at.then) ? levelsAfter({ group: at.then as GroupKey, then: at.group }) : at),
  /* Narrowing the scope to one person forces the grouping off person. It
     forced it to `task` until the tracker was taken out of view; `Usage.tsx`
     is the one copy of that decision and this mirrors it. */
  "scope picker": (at) => (at.group === "person" ? levelsAfter({ group: "workspace", then: at.then }) : at),
};

describe("every control leaves the two levels offerable", () => {
  it.each(Object.keys(MOVERS))("%s", (name) => {
    for (const from of EVERY_PAIR.filter(offerable)) {
      const next = MOVERS[name](from);
      expect({ from, next, offerable: offerable(next) }).toMatchObject({ offerable: true });
    }
  });

  /**
   * **The one that broke, spelled out**, because a property over every pair
   * is easy to read past: *by person, then by workspace*, narrowed to one
   * person, becomes *by workspace, then by workspace* — which the menu does
   * not offer, and which the server drops, so the heading promised a
   * breakdown every row then opened on nothing.
   *
   * It was written with `task` on both sides, because `task` was what the
   * scope picker forced. The bug is the picker's forced grouping colliding
   * with whatever the second level already was, so it moved to the dimension
   * the picker forces now rather than being deleted with the old one.
   */
  it("drops a second level that names what the first has just become", () => {
    expect(MOVERS["scope picker"]({ group: "person", then: "workspace" })).toEqual({
      group: "workspace",
      then: "",
    });
  });

  /** And a second level the new grouping *can* be cut by survives. */
  it("keeps a second level the new grouping can still be cut by", () => {
    expect(MOVERS["scope picker"]({ group: "person", then: "model" })).toEqual({
      group: "workspace",
      then: "model",
    });
  });
});

describe("the two levels", () => {
  /**
   * **Total.** Whatever it is handed — including a pair no control should
   * ever have held — what comes back is one the controls would offer. That
   * is what lets `useLevels` be the only guard rather than one per control.
   */
  it("hands back an offerable pair for every pair there is", () => {
    for (const want of EVERY_PAIR) expect(offerable(levelsAfter(want))).toBe(true);
    /* And the paired half: there really are illegal pairs in that set, or
       this passes by having nothing to clamp. */
    expect(EVERY_PAIR.filter((p) => !offerable(p)).length).toBeGreaterThan(0);
  });

  /** The base of the induction the controls are asserted under: the pane
   *  opens on a pair it would offer, so no control ever starts from one it
   *  would not. */
  /* **And on a grouping the pickers actually offer**, which the first half
     cannot say: `offerable` is about the *pair*, and a grouping absent from
     the Group-by menu makes an offerable pair all the same. Opening on one
     would leave the heading and the find box naming a dimension with no
     control on the page able to get you off it — which is what would have
     happened here if `LEVELS_START` had been left on `task`. */
  it("opens on a pair it would offer", () => {
    expect(offerable(LEVELS_START)).toBe(true);
    expect(LEVELS_START).toEqual({ group: "workspace", then: "" });
    expect(OFFERED).toContain(LEVELS_START.group);
  });

  /** A legal pair is passed through untouched — clamping is not rewriting. */
  it("leaves a pair it would offer exactly as it is", () => {
    for (const want of EVERY_PAIR.filter(offerable)) expect(levelsAfter(want)).toEqual(want);
  });

  /** Only the second level is ever given up: the grouping is what the
   *  reader just asked for and must not move under them. */
  it("never changes the grouping somebody asked for", () => {
    for (const want of EVERY_PAIR) expect(levelsAfter(want).group).toBe(want.group);
  });

  /** Directory is a place, not a thing that happens inside another row. */
  it("never offers directory as a second level, or a level under itself", () => {
    for (const k of Object.keys(GROUPS) as (keyof typeof GROUPS)[]) {
      expect(thenOptions(k)).not.toContain("directory");
      expect(thenOptions(k)).not.toContain(k);
      expect(thenOptions(k).length).toBeGreaterThan(0);
    }
    expect(thenOptions("person")).toContain("model");
    /* **And never task, under anything.** The Then-by menu is built from the
       same list as the Group-by menu, so a dimension taken out of one is out
       of the other — a second level nobody can reach from a first is the
       half of this that is easy to forget. */
    for (const k of Object.keys(GROUPS) as (keyof typeof GROUPS)[]) {
      expect(thenOptions(k)).not.toContain("task");
    }
  });

  /**
   * **The swap could reach a pair the menu refuses to build.** Group by
   * directory, then by person, press swap: `then` became `directory`, the
   * control drew the bare wire value, and there was no legal way back.
   */
  it("is not swappable into a pair the menu would not offer", () => {
    expect(maySwap("directory", "person")).toBe(false);
    expect(maySwap("directory", "workspace")).toBe(false);
  });

  it("is swappable wherever the swapped pair is one somebody could build", () => {
    expect(maySwap("workspace", "model")).toBe(true);
    expect(maySwap("person", "repository")).toBe(true);
  });

  /** And there is nothing to swap without a second level. */
  it("is not swappable with one level", () => {
    expect(maySwap("workspace", "")).toBe(false);
  });

  /**
   * The pair the swap makes is always one `thenOptions` would offer — asked
   * over every combination rather than over the one that broke, because the
   * next one to break will be a different pair.
   */
  it("agrees with the menu over every combination", () => {
    for (const group of Object.keys(GROUPS) as (keyof typeof GROUPS)[]) {
      for (const then of thenOptions(group)) {
        const legal = thenOptions(then).includes(group);
        expect(maySwap(group, then)).toBe(legal);
      }
    }
  });
});

describe("which day it is", () => {
  it("changes when the reader's day does, and not when the hour does", () => {
    expect(dayKey(new Date(2026, 10, 26, 0, 0))).toBe(dayKey(new Date(2026, 10, 26, 23, 59)));
    expect(dayKey(new Date(2026, 10, 26, 23, 59))).not.toBe(dayKey(new Date(2026, 10, 27, 0, 1)));
    expect(dayKey(new Date(2026, 11, 26))).not.toBe(dayKey(new Date(2026, 10, 26)));
    expect(dayKey(new Date(2027, 10, 26))).not.toBe(dayKey(new Date(2026, 10, 26)));
  });
});

describe("the scope", () => {
  const dir = (level?: string | null): Directory =>
    ({ id: "d_1", name: "Shared", slug: "shared", level }) as Directory;

  it("says what it is showing, and does not promise more", () => {
    expect(scopeName({ kind: "all" })).toBe("Everyone I can see");
    expect(scopeName({ kind: "me" })).toBe("Just me");
    expect(scopeName({ kind: "team", id: "t_1", name: "Platform" })).toBe("Platform");
  });

  /**
   * **Fixed is about reach, not about role.**
   *
   * Every read under this pane is narrowed to the paths somebody can see —
   * their own root plus any directory they hold a grant in — and there is no
   * administrator bypass in that predicate. So somebody holding no grant can
   * only ever see their own work, and every row of the scope menu would name
   * the same set.
   */
  it("is fixed for somebody holding no directory grant", () => {
    expect(scopeIsFixed([])).toBe(true);
    expect(scopeIsFixed([dir(null), dir(undefined)])).toBe(true);
  });

  /** An administrator is listed into directories they hold nothing in, with
   *  `level` absent — which is the case this reads rather than counting rows. */
  it("is not fixed for somebody holding one", () => {
    expect(scopeIsFixed([dir(null), dir("viewer")])).toBe(false);
    expect(scopeIsFixed([dir("writer")])).toBe(false);
  });

  const teams = [
    { id: "t_1", name: "Platform" },
    { id: "t_2", name: "Interface" },
  ];
  const people = [
    { id: "u_1", username: "kevin" },
    { id: "u_2", username: "dana" },
  ];

  it("offers everyone and just me before anybody's name", () => {
    const all = scopeMatches("", teams, people);
    expect(all.wide.map((w) => w.id)).toEqual(["all", "me"]);
    expect(all.teams).toHaveLength(2);
    expect(all.people).toHaveLength(2);
  });

  it("narrows to what was typed, across all three groups", () => {
    expect(scopeMatches("plat", teams, people).teams.map((t) => t.name)).toEqual(["Platform"]);
    expect(scopeMatches("dan", teams, people).people.map((p) => p.username)).toEqual(["dana"]);
    expect(scopeMatches("just", teams, people).wide.map((w) => w.id)).toEqual(["me"]);
  });

  it("has nothing at all to offer for a string nobody matches", () => {
    const none = scopeMatches("zzz", teams, people);
    expect(none.wide).toHaveLength(0);
    expect(none.teams).toHaveLength(0);
    expect(none.people).toHaveLength(0);
  });

  /**
   * Finding beats ranking on the list long enough to need it.
   *
   * **It was the pair and is one.** `task` went with the tracker, and
   * workspace is the half that was never NULL — which is why it is also what
   * the ledger opens on. The negative half is the one that matters: a
   * `Find a task` box reappearing is the sharpest single sign the removal
   * came undone, because it is the control that names the dimension in the
   * placeholder a person reads.
   */
  it("offers a search on workspace only", () => {
    expect(SEARCHABLE).toEqual(["workspace"]);
    expect(SEARCHABLE).not.toContain("task");
  });
});

/* ── the request the controls add up to ─────────────────────────────── */

describe("what the controls ask the server for", () => {
  const now = new Date(2026, 10, 26, 12);
  /* **`workspace`, where this said `task`.** The describe is about the
     request the *controls* add up to, so it has to start from a grouping the
     controls can produce: asking what the pane sends while grouped by a
     dimension the Group-by menu does not offer is a request nothing on the
     page can make. */
  const base = {
    range: "d14" as const,
    group: "workspace" as const,
    then: "" as const,
    scope: { kind: "all" } as const,
    sort: "tokens:desc" as SortKey,
    find: "",
    limit: 25,
    now,
  };

  /**
   * **The query key is the request.** A control that is drawn and not folded
   * in here narrows nothing, and the pane would still look like it was
   * working — which is why the whole ask is one function the pane calls
   * rather than seven spreads at the call site.
   */
  it("is the period, the bucket, the grouping, the sort and the page", () => {
    expect(consumptionAsk(base)).toEqual({
      ...periodOf("d14", now),
      bucket: "day",
      group: "workspace",
      sort: "tokens",
      direction: "desc",
      limit: 25,
    });
  });

  it("buckets to match the period the segment names", () => {
    expect(consumptionAsk({ ...base, range: "d90" }).bucket).toBe("week");
    expect(consumptionAsk({ ...base, range: "m12" }).bucket).toBe("month");
  });

  /**
   * **`me` rather than the signed-in id**, which is the server's own
   * spelling: a link somebody shares must not quietly show them whoever sent
   * it.
   */
  it("narrows to a person, a team, or to whoever is asking", () => {
    expect(consumptionAsk({ ...base, scope: { kind: "me" } }).person).toBe("me");
    expect(consumptionAsk({ ...base, scope: { kind: "person", id: "u_2", name: "dana" } }).person).toBe("u_2");
    expect(consumptionAsk({ ...base, scope: { kind: "team", id: "t_1", name: "Platform" } }).team).toBe("t_1");
  });

  /** Everyone is the absence of a narrowing, not a narrowing to everyone. */
  it("asks for no scope at all when the scope is everyone", () => {
    const ask = consumptionAsk(base);
    expect(ask).not.toHaveProperty("person");
    expect(ask).not.toHaveProperty("team");
  });

  /** `find=""` on the wire is a different request from no `find` at all. */
  it("sends a search only when there is one, trimmed", () => {
    expect(consumptionAsk(base)).not.toHaveProperty("find");
    expect(consumptionAsk({ ...base, find: "   " })).not.toHaveProperty("find");
    expect(consumptionAsk({ ...base, find: "  renderer " }).find).toBe("renderer");
  });

  /**
   * **And only where a search is offered.** Moving to a grouping with no
   * field clears what was typed, and the debounced copy is 300ms behind it —
   * so one request used to go out narrowing by something nobody could see,
   * immediately replaced by a second without it. Two reads to answer one
   * question. Asked here rather than raced in the handler, so it is true for
   * every grouping rather than for the ones somebody remembered.
   */
  it("carries no search into a grouping that offers no field", () => {
    for (const group of Object.keys(GROUPS) as (keyof typeof GROUPS)[]) {
      const ask = consumptionAsk({ ...base, group, find: "renderer" });
      if (SEARCHABLE.includes(group)) expect(ask.find).toBe("renderer");
      else expect(ask).not.toHaveProperty("find");
    }
  });

  /** A second level equal to the first cuts nothing, so it is not sent. */
  it("sends a second level only where it is a different one", () => {
    expect(consumptionAsk({ ...base, then: "model" }).then).toBe("model");
    expect(consumptionAsk({ ...base, then: "workspace" })).not.toHaveProperty("then");
    expect(consumptionAsk(base)).not.toHaveProperty("then");
  });

  it("carries the sort as the two parameters the wire takes", () => {
    expect(consumptionAsk({ ...base, sort: "name:asc" })).toMatchObject({ sort: "name", direction: "asc" });
    expect(consumptionAsk({ ...base, sort: "breadth:desc" })).toMatchObject({ sort: "breadth", direction: "desc" });
  });

  /** Asking twice in the same day asks for the same answer, so it is asked
   *  for once. */
  it("is the same request twice in one day", () => {
    const morning = consumptionAsk({ ...base, now: new Date(2026, 10, 26, 7, 1) });
    const evening = consumptionAsk({ ...base, now: new Date(2026, 10, 26, 23, 1) });
    expect(morning).toEqual(evening);
  });

  it("pages by asking for more rather than by cutting what it has", () => {
    expect(consumptionAsk({ ...base, limit: 50 }).limit).toBe(50);
  });
});

/* ── limits ─────────────────────────────────────────────────────────── */

const limit = (l: Partial<Limit>): Limit =>
  ({ observedAt: "2026-11-26T00:00:00Z", scope: "month", status: "allowed", ...l }) as Limit;

describe("a quota window", () => {
  /**
   * **The number decides, not the word.** A provider says `allowed` right up
   * until it says `blocked`, so colouring by status drew a bar at 94% in
   * green and one at 79% in red. The word only gets a say when it is the
   * only thing we were told.
   */
  it("is coloured by its percentage wherever there is one", () => {
    expect(tone(limit({ usedPercent: 68 }))).toBe("sage");
    expect(tone(limit({ usedPercent: 74.9 }))).toBe("sage");
    expect(tone(limit({ usedPercent: 75 }))).toBe("amber");
    expect(tone(limit({ usedPercent: 89 }))).toBe("amber");
    expect(tone(limit({ usedPercent: 90 }))).toBe("brick");
    expect(tone(limit({ usedPercent: 94, status: "allowed" }))).toBe("brick");
  });

  it("falls back to the word only where there is no number", () => {
    expect(tone(limit({ status: "allowed" }))).toBe("sage");
    expect(tone(limit({ status: "blocked" }))).toBe("brick");
    expect(tone(limit({ status: "rejected" }))).toBe("brick");
    expect(tone(limit({ status: "reached" }))).toBe("amber");
  });

  /** **Never ember.** Urgency has one carrier and this screen may not use it. */
  it("is never ember, however full it is", () => {
    for (const pct of [0, 50, 75, 90, 99, 100]) expect(tone(limit({ usedPercent: pct }))).not.toBe("ember");
    expect(tone(limit({ status: "blocked" }))).not.toBe("ember");
  });

  /** A blocked window with no percentage is full, because it is. */
  it("counts a block as full and an unreported one as unknown", () => {
    expect(fullness(limit({ usedPercent: 41 }))).toBe(41);
    expect(fullness(limit({ status: "blocked" }))).toBe(100);
    expect(fullness(limit({ status: "allowed" }))).toBeNull();
  });

  /** An account is ranked by its fullest window: the one nearest running out
   *  is the reason to look at it, whatever the others say. */
  it("ranks an account by its fullest window", () => {
    expect(peak([limit({ usedPercent: 41 }), limit({ usedPercent: 68 })])).toBe(68);
    expect(peak([limit({ status: "allowed" })])).toBeNull();
  });

  /** "We do not know" must not sort to the top of "least used". */
  it("sorts a window with no number last, either way round", () => {
    const known = limit({ usedPercent: 10 });
    const unknown = limit({ status: "allowed" });
    expect(fuller(unknown, known, "desc")).toBeGreaterThan(0);
    expect(fuller(unknown, known, "asc")).toBeGreaterThan(0);
    expect(fuller(known, unknown, "asc")).toBeLessThan(0);
  });

  /** `five_hour` is how an agent spells it; nobody says that out loud. */
  it("says a window in words, however the provider spelt it", () => {
    expect(windowSaid("five_hour")).toBe("5-hour window");
    expect(windowSaid("5_hour")).toBe("5-hour window");
    expect(windowSaid("seven_day")).toBe("7-day window");
    expect(windowSaid("month")).toBe("this month");
    expect(windowSaid("month_code")).toBe("this month, coding");
    expect(windowSaid("account")).toBe("this account");
  });

  /**
   * A key nobody has seen is still read as English. Claude Code's own binary
   * knows `seven_day_opus`, none has reached the wire here, and the parser
   * keeps every key it is sent — so one will arrive without anybody changing
   * anything, and it must not read as "seven day opus".
   */
  it("reads a window nobody has seen yet", () => {
    expect(windowSaid("seven_day_opus")).toBe("7-day window, opus");
    expect(windowSaid("five_hour_sonnet")).toBe("5-hour window, sonnet");
    expect(windowSaid("rolling_fortnight")).toBe("rolling fortnight");
  });

  /**
   * **The longest prefix wins, not the first one declared.** `month` and
   * `month_code` are both prefixes of `month_code_opus`, and taking the first
   * match made it read *this month, code opus* — a wording that depended on
   * which key happened to be written higher up an object literal.
   */
  it("takes the most specific window it knows, not the first", () => {
    expect(windowSaid("month_code_opus")).toBe("this month, coding, opus");
    expect(windowSaid("month_opus")).toBe("this month, opus");
  });

  /** A fortnight shown as `364 h 15 m` is a number nobody reads as two weeks. */
  it("counts down in units somebody can hold in their head", () => {
    expect(untilText(72 * 60_000)).toBe("1h 12m");
    expect(untilText(15 * 1440 * 60_000 + 4 * 60 * 60_000)).toBe("15d 4h");
    expect(untilText(2 * 1440 * 60_000 + 5 * 60_000)).toBe("2d 5m");
    expect(untilText(20_000)).toBe("under a minute");
  });

  const now = Date.UTC(2026, 10, 26, 12, 0, 0);

  it("says when it turns over, or that it already has", () => {
    expect(resets(now / 1000 + 4320, now)).toBe("resets in 1h 12m");
    expect(resets(now / 1000 - 10, now)).toBe("due to reset");
    expect(resets(null, now)).toBeNull();
  });

  /**
   * **Three different silences, said three different ways.** A provider that
   * reports no percentage at all is a different answer from one that reported
   * a percentage and no reset time, and both are different from a window that
   * has turned over.
   */
  it("tells the three silences apart", () => {
    expect(whenSaid(limit({ status: "allowed" }), now)).toBe("this agent reports no percentage");
    expect(whenSaid(limit({ usedPercent: 50 }), now)).toBe("no reset time reported");
    expect(whenSaid(limit({ usedPercent: 50, resetsAt: now / 1000 + 4320 }), now)).toBe(
      "resets in 1h 12m",
    );
    expect(whenSaid(limit({ status: "blocked" }), now)).toBe("no reset time reported");
  });

  it("says the figure, or the word where there is none", () => {
    expect(usedSaid(limit({ usedPercent: 68 }))).toBe("68% used");
    expect(usedSaid(limit({ usedPercent: 77.5 }))).toBe("77.5% used");
    expect(usedSaid(limit({ status: "blocked" }))).toBe("Blocked");
    expect(usedSaid(limit({ status: "allowed" }))).toBe("Allowed");
  });

  /**
   * A subscription's own name is on the end of its path, and the page wants
   * the folder it sits in — `u/admin`, not `yours`, because this page is a
   * fleet seen from above.
   */
  it("files a subscription by its folder rather than by itself", () => {
    expect(folder("u/admin/perso_01m4anp7")).toBe("u/admin");
    expect(folder("d/platform/acct_1")).toBe("d/platform");
    expect(folder("u/kevin")).toBe("u");
  });
});
