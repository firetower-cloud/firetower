/**
 * Copying out of the terminal, which the platform cannot do for us.
 *
 * xterm keeps its own selection and never puts one in the document, so a
 * native copy — the Edit menu's, and `⌘C` in a WebKit view, which is what the
 * desktop app is — finds nothing selected and copies nothing. Chrome dispatches
 * a `copy` event anyway and xterm fills it in; that is the whole reason this
 * read as working while the installed app quietly did not.
 *
 * What is asserted here is the order, because the order is the fix. The copy
 * has to finish inside the keypress: WebKit's clipboard API rejects outside
 * one, and a rejection arrives too late to do anything about.
 */
import { describe, it, expect, vi, afterEach } from "vitest";
import { copyOut, terminalKey } from "~/ui/Shell";

afterEach(() => vi.unstubAllGlobals());

type Held = { value: string; selected: boolean; removed: boolean };

/** Just enough document to copy through a textarea, and to watch it happen. */
function fakeDocument(execCommand: (what: string) => boolean) {
  const made: Held[] = [];
  const copied: string[] = [];
  const focused: string[] = [];
  const order: string[] = [];
  vi.stubGlobal("document", {
    activeElement: { focus: () => focused.push("back where it was") },
    createElement: () => {
      const el = {
        value: "",
        selected: false,
        removed: false,
        style: { cssText: "" },
        setAttribute: () => {},
        select() {
          el.selected = true;
        },
        remove() {
          el.removed = true;
        },
      };
      made.push(el);
      return el;
    },
    body: { append: () => {} },
    execCommand: (what: string) => {
      order.push("execCommand");
      const did = execCommand(what);
      if (did && what === "copy") copied.push(made[made.length - 1]!.value);
      return did;
    },
  });
  return { made, copied, focused, order };
}

describe("copying the terminal's selection", () => {
  it("copies through a textarea, inside the keypress", () => {
    vi.stubGlobal("navigator", { clipboard: { writeText: vi.fn() } });
    const doc = fakeDocument(() => true);
    copyOut("cargo build --release");
    expect(doc.copied).toEqual(["cargo build --release"]);
    expect(doc.made[0]?.selected).toBe(true);
    // And it does not stay on the page, or keep the focus it took.
    expect(doc.made[0]?.removed).toBe(true);
    expect(doc.focused).toEqual(["back where it was"]);
    // The API was not needed, so it was not asked.
    expect((navigator.clipboard.writeText as ReturnType<typeof vi.fn>)).not.toHaveBeenCalled();
  });

  /* A browser that has retired `execCommand`. The clipboard API is what is
     left, and in that browser it is allowed. */
  it("falls back to the clipboard API when the old command refuses", () => {
    const writeText = vi.fn(() => Promise.resolve());
    vi.stubGlobal("navigator", { clipboard: { writeText } });
    const doc = fakeDocument(() => false);
    copyOut("ls -R");
    expect(doc.copied).toEqual([]);
    expect(writeText).toHaveBeenCalledWith("ls -R");
  });

  it("survives a webview with no clipboard object at all", () => {
    vi.stubGlobal("navigator", {});
    const doc = fakeDocument(() => false);
    expect(() => copyOut("git status")).not.toThrow();
    expect(doc.order).toEqual(["execCommand"]);
  });

  /* The key is claimed everywhere, because no platform can do this one —
     unlike `⌘K`, which a browser is allowed to keep. */
  it("is claimed in the app and in a browser alike", () => {
    expect(terminalKey("c", true)).toBe("copy");
    expect(terminalKey("c", false)).toBe("copy");
  });
});
