/**
 * The phone reads the same marks the desk does, and both read the server's.
 *
 * `mobile/src/api/relay.ts` is a port of `desktop/src/api/relay.ts` and the
 * header of each says it has to stay one. Written down is not enforced: there
 * is no shared package between the two clients, so nothing but this stops one
 * of them drawing a hand-back as a card from the child while the other draws
 * `⟦ft:handback:s_abc:reviewer⟧` as the first line of a message from you. That
 * was the phone's state until the parser was ported, and a person moves
 * between these two surfaces.
 *
 * **It is the same test in both suites, and that is the path filters' doing.**
 * `desktop.yml` runs on `desktop/**` and `mobile.yml` on `mobile/**`, so a
 * change to one client's parser never runs the other client's suite. One copy
 * of this would be checked on exactly half of the edits it exists to catch.
 * `org-copy-port.test.ts` established the shape.
 *
 * ## Why the server is in here too
 *
 * The two clients agreeing is not the property that matters — `relay_marker`
 * in `crates/ft-server/src/delegate.rs` is what actually writes these, and two
 * clients can agree with each other and both be wrong. The mark's *kinds* are
 * the part that drifts: a fourth `relay_marker("…")` call is one line of Rust,
 * it ships a mark neither client's alternation accepts, and the failure is
 * silent in the only way that matters — the body still renders, as a bubble
 * from you, with a line of punctuation on top. So the set of kinds the server
 * writes is read out of the Rust and compared with the set each client reads.
 *
 * Read as text rather than imported, because the three live in different
 * packages — one of them not even JavaScript — and the question is about what
 * is written, not about what anything can load.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const DESK = new URL("../../../desktop/src/api/relay.ts", import.meta.url);
const PHONE = new URL("../../../mobile/src/api/relay.ts", import.meta.url);
const SERVER = new URL("../../../crates/ft-server/src/delegate.rs", import.meta.url);

/** The `MARK` pattern a client matches a relayed turn with, verbatim. */
function mark(at: URL): string | undefined {
  return readFileSync(at, "utf8").match(/^const MARK = (\/.+\/g);$/m)?.[1];
}

/** The kinds a client's `Relay["kind"]` union admits. */
function kinds(at: URL): string[] {
  const union = readFileSync(at, "utf8").match(/kind: ((?:"[a-z]+"(?: \| )?)+);/)?.[1] ?? "";
  return [...union.matchAll(/"([a-z]+)"/g)].map((m) => m[1]).sort();
}

/** The kinds the control plane actually writes a mark for. */
function written(at: URL): string[] {
  const source = readFileSync(at, "utf8");
  const calls = [...source.matchAll(/relay_marker\("([a-z]+)"/g)].map((m) => m[1]);
  return [...new Set(calls)].sort();
}

describe("the phone's relay parser is the desk's", () => {
  /* The control on everything below. Three regexes reading three files: one
     that matched nothing would make two `undefined`s equal and two empty
     arrays equal, which is the shape of a check that cannot fail. So each is
     asserted to have found something recognisable first. */
  it("reads all three files", () => {
    expect(mark(DESK)).toContain("⟦ft:");
    expect(mark(PHONE)).toContain("⟦ft:");
    expect(kinds(DESK)).toContain("handback");
    expect(kinds(PHONE)).toContain("handback");
    expect(written(SERVER)).toContain("handback");
  });

  it("matches a relayed turn with the same pattern, character for character", () => {
    // Not "both work on the examples in the suites": the bodies are sliced by
    // the match's own index and length, so a pattern that differs by its
    // trailing `\n?` cuts a different body out of the same turn.
    expect(mark(PHONE)).toBe(mark(DESK));
  });

  it("admits the same kinds", () => {
    expect(kinds(PHONE)).toEqual(kinds(DESK));
  });

  it("reads every kind the control plane writes, and invents none", () => {
    // Both directions. A kind the server writes and a client cannot read is a
    // mark drawn as punctuation; a kind a client reads and the server never
    // writes is a card nothing can produce, and the dead branch is how the
    // first one hides.
    expect(kinds(PHONE)).toEqual(written(SERVER));
    expect(kinds(DESK)).toEqual(written(SERVER));
  });

  it("accepts the mark the server's format string actually produces", () => {
    // `relay_marker` builds `⟦ft:{kind}:{id}:{name}⟧`. Asked of the pattern
    // rather than of a hand-written example, so the two cannot drift apart
    // while this stays green.
    const format = readFileSync(SERVER, "utf8").match(/format!\("(⟦ft:[^"]*)"/)?.[1];
    expect(format).toBe("⟦ft:{kind}:{}:{}⟧");

    const pattern = new RegExp(mark(PHONE)!.slice(1, -2), "g");
    for (const kind of written(SERVER)) {
      const sample = `⟦ft:${kind}:s_01m9pgkn05v2:Hello / saluteur⟧\nthe body`;
      const [m] = [...sample.matchAll(pattern)];
      expect(m, `the mark for ${kind} is not matched`).toBeTruthy();
      expect(m[1]).toBe(kind);
      expect(m[2]).toBe("s_01m9pgkn05v2");
      expect(m[3]).toBe("Hello / saluteur");
    }
  });
});
