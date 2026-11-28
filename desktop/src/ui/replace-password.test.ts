/**
 * A password is replaced in the app, and nothing in the app sends anybody to
 * the old administration site to do it.
 *
 * **What this file used to pin, and why it now pins the opposite.** The
 * replace-a-password screen was a button out to the control plane's own web
 * interface, and that button broke twice: it opened the bare root, which had
 * become the application and drew the same screen again; then `/login`, which
 * sent a voluntary change straight back into the app. Both were caught here,
 * as a rule (`passwordPage`) and a sweep over every screen that called it.
 *
 * The form is in the app now — `NewPassword`, drawn by the forced screen and
 * by the Account page in both shells — so the rule has no callers and is gone.
 * What is worth keeping from that history is the sweep: the failure was always
 * a control that *looks* like a way to a password form and lands somewhere
 * else, so this asks every screen whether it still points at the old site's
 * pages at all. The answer has to be none, because the site is going.
 */
import { readFileSync, readdirSync } from "node:fs";
import { join, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

/** Every `.ts`/`.tsx` under `src`, the walk `reuse.test.ts` established. */
function sources(): { path: string; text: string }[] {
  const root = fileURLToPath(new URL("../", import.meta.url));
  const out: { path: string; text: string }[] = [];
  const walk = (dir: string) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const path = join(dir, entry.name);
      if (entry.isDirectory()) {
        if (entry.name !== "generated") walk(path);
      } else if (/\.tsx?$/.test(entry.name) && !/\.test\.tsx?$/.test(entry.name)) {
        out.push({ path: `src/${path.slice(root.length).split(sep).join("/")}`, text: readFileSync(path, "utf8") });
      }
    }
  };
  walk(root);
  return out;
}

const read = (file: string) => readFileSync(new URL(file, import.meta.url), "utf8");

describe("where a password is replaced", () => {
  /* Both screens that replace a password draw the one form, and neither draws
     a password field of its own — a second copy of the screen that decides
     whether somebody can get in is the thing this file has always guarded. */
  it("is the app's own form, on both screens that replace one", () => {
    for (const file of ["./ReplacePassword.tsx", "./Account.tsx"]) {
      const text = read(file);
      expect(text, file).toMatch(/<NewPassword\b/);
      expect(text, file).not.toMatch(/type="password"/);
    }
    // The forced screen asks for the temporary password, by that name.
    expect(read("./ReplacePassword.tsx")).toMatch(/<NewPassword[^>]*\btemporary\b/);
  });

  /* The Account page used to draw the form in a tab and a link out in the
     app. Both shells get the form now; the email form alone is the tab's. */
  it("is offered on the Account page whichever shell it is in", () => {
    const account = read("./Account.tsx");
    expect(account).not.toMatch(/canForget\s*\?\s*\(/);
    expect(account).not.toContain("openExternal");
  });

  /* The forced screen used to be a button out and a "try again" for after.
     It replaces the password itself, so it opens nothing. */
  it("sends nobody anywhere from the forced screen", () => {
    expect(read("./ReplacePassword.tsx")).not.toContain("openExternal");
  });

  /**
   * **The sweep.** No screen opens the old administration site's `/login`,
   * `/setup` or `/account` — not through the deleted rule, not as a literal,
   * not as a path glued to this Firetower's origin. In-app routes go through
   * `navigate` and are not what this is about.
   */
  it("never points at the old administration site's pages, on any screen", () => {
    const offenders = sources()
      .filter(
        (f) =>
          /passwordPage\(/.test(f.text) ||
          /openExternal\([^)]*\/(account|login|setup)\b/.test(f.text) ||
          /\$\{origin\}\/(account|login|setup)\b/.test(f.text),
      )
      .map((f) => f.path);
    expect(offenders).toEqual([]);
  });

  /* Kept from before: `origin` is the Firetower this window is signed in to,
     and that address is the application itself, so handing it to
     `openExternal` is never right on any screen. */
  it("is never the bare origin, on any screen", () => {
    const offenders = sources()
      .filter((f) => /openExternal\(\s*origin\s*\)/.test(f.text))
      .map((f) => f.path);
    expect(offenders).toEqual([]);
  });
});
