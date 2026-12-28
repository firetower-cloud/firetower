/**
 * The project sheet's third field — which environment every session in it
 * starts with.
 *
 * **Every string here is `config/environments/copy.ts`'s**, which is the whole
 * claim this file makes and the reason it compares against `ENV.*` rather than
 * against quoted text. The feature writes no customer-facing words of its own:
 * if one of these assertions can only be satisfied by a literal, somebody has
 * invented a string and the copy gate was skipped.
 *
 * ## The states, which are the prototype's
 *
 * Not only the happy path: *None*, a chosen one with its sub-line, a pointer
 * this reader cannot resolve, and the list still arriving.
 *
 * The one that exists because it was a shipped defect: **a pointer that is set
 * and a pointer that is unreadable are two states**, and a bare `find` cannot
 * tell them apart. Drawing *None* for the second tells somebody their sessions
 * start bare; they do not start at all.
 *
 * ## What this suite cannot see, said plainly rather than faked
 *
 * **The popover is not reachable from here.** `renderToStaticMarkup` drops
 * handlers, so nothing can open it, and its contents — the *None* row, the
 * near list, the `Not in …` legend over the far one, *New environment* and the
 * name field behind it — are not in this markup at all. Six of the field's
 * states therefore live in the browser pass rather than here.
 *
 * What *is* held here is everything the closed control decides, which is where
 * the defect this field was written for lives, plus the near/far split and the
 * duplicate rule through the functions that compute them — `reachableFrom` and
 * `permissionRoot` have their own tests in `config/environments/rules.test.ts`
 * and this field adds no rule of its own to either.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { ProjectForm } from "~/ui/projects/ProjectForm";
import { withoutEnvironment } from "~/ui/projects/environment";
import { COPY as ENV } from "~/ui/config/environments/copy";
import type { Environment, Project } from "~/api/generated/model";

const ME = { slug: "kevin", role: "member" };

function environment(p: Partial<Environment> = {}): Environment {
  return {
    id: "env_prod",
    path: "u/kevin/acme_production",
    name: "Acme production",
    setup: null,
    envFile: ".env",
    repos: ["r_acme/web", "r_acme/ledger"],
    variables: ["DATABASE_URL", "REDIS_URL", "STRIPE_KEY"],
    projects: 2,
    mayAdminister: true,
    createdAt: "2026-12-19T00:00:00Z",
    updatedAt: "2026-12-19T00:00:00Z",
    ...p,
  } as Environment;
}

function project(p: Partial<Project> = {}): Project {
  return {
    id: "pr_acme",
    path: "u/kevin/acme",
    name: "Acme",
    workspaces: 0,
    mayWrite: true,
    createdAt: "2026-12-19T00:00:00Z",
    updatedAt: "2026-12-19T00:00:00Z",
    ...p,
  } as Project;
}

/**
 * **Seven, and one name long enough to truncate.** Six is where `Sift` turns
 * its search box on, so a fixture of three would draw a control this field is
 * meant to have and never show it — and the long one is how the truncating row
 * gets drawn at all. The real list is somebody's whole organisation.
 */
const LONG = "Acme production, Europe, read replicas and the nightly batch";
const MANY = [
  environment({ id: "env_1", name: "Acme production", path: "u/kevin/acme_production" }),
  environment({ id: "env_2", name: "Acme staging", path: "u/kevin/acme_staging" }),
  environment({ id: "env_3", name: "Acme review", path: "u/kevin/acme_review" }),
  environment({ id: "env_4", name: "Ledger CI", path: "u/kevin/ledger_ci" }),
  environment({ id: "env_5", name: "Billing sandbox", path: "u/kevin/billing_sandbox" }),
  environment({ id: "env_6", name: "Docs preview", path: "u/kevin/docs_preview" }),
  environment({ id: "env_7", name: LONG, path: "u/kevin/acme_eu" }),
];

/**
 * The markup, with the entities React writes turned back into the characters
 * the copy module holds.
 *
 * **Without this the comparison is against the wrong string.** `picker.unreadable`
 * contains an apostrophe, React writes it `&#x27;`, and a `toContain` on the raw
 * sentence fails while the screen is perfectly correct — or worse, a test written
 * around the escaped form passes and then breaks the day the copy gains a quote.
 * The same shape the sign-in and signup tests use.
 */
const said = (html: string) =>
  html
    .replace(/&#x27;|&apos;/g, "'")
    .replace(/&quot;/g, '"')
    .replace(/&amp;/g, "&");

function form({
  on = null,
  environments = [],
  loading = false,
  creatable = true,
}: {
  on?: Project | null;
  environments?: Environment[];
  loading?: boolean;
  creatable?: boolean;
} = {}) {
  return renderToStaticMarkup(
    <ProjectForm
      project={on}
      siblings={[]}
      directories={[{ slug: "backend", name: "Backend", id: "d_backend" }]}
      environments={environments}
      environmentsLoading={loading}
      onCreateEnvironment={creatable ? async () => environment() : undefined}
      me={ME}
      onSave={async () => {}}
      onClose={() => {}}
    />,
  );
}

describe("the field itself", () => {
  it("is drawn, named by the picker's own title", () => {
    const html = form();
    expect(html).toContain('data-testid="project-form-environment"');
    expect(html).toContain('data-testid="project-form-environment-pick"');
    expect(html).toContain(ENV.picker.title);
  });

  /**
   * **`button.box`, not `.btn plain`.** The designer's one layout change: on
   * the project page the picker sits in a row of buttons; here it sits under
   * Name and Description and has to look like them.
   */
  it("wears the form's control rather than the page's button", () => {
    const html = form();
    const at = html.indexOf('data-testid="project-form-environment-pick"');
    const tag = html.lastIndexOf("<button", at);
    expect(html.slice(tag, at)).toContain('class="box"');
    expect(html.slice(tag, at)).not.toContain("btn plain");
  });

  it("says None when the project points at nothing", () => {
    expect(form({ environments: MANY })).toContain(ENV.picker.none);
  });

  it("names the one it points at, and what is in it", () => {
    const html = form({
      on: project({ environmentId: "env_1" }),
      environments: MANY,
    });
    expect(html).toContain("Acme production");
    // The Environments list's own sub-line — three variables, two repositories.
    expect(html).toContain('data-testid="project-form-environment-holds"');
    expect(html).toContain(ENV.page.holds(3, 2));
  });

  /** *None* has nothing in it, so there is no sub-line to draw. */
  it("draws no sub-line for None", () => {
    expect(form({ environments: MANY })).not.toContain(
      'data-testid="project-form-environment-holds"',
    );
  });
});

/**
 * The defect this field exists not to repeat.
 *
 * `chosen` is `null` both for *points at nothing* and for *points at something
 * I may not read*, and drawing `None` for the second told somebody their
 * sessions start bare. They do not start at all.
 */
describe("a pointer it cannot resolve", () => {
  const unreadable = () =>
    form({ on: project({ environmentId: "env_hers" }), environments: MANY });

  it("never says None for a pointer that is set", () => {
    const html = unreadable();
    const at = html.indexOf('data-testid="project-form-environment-pick"');
    const button = html.slice(at, html.indexOf("</button>", at));
    // It names the field instead — the convention `COPY.chip.unset` states.
    expect(button).toContain(ENV.picker.title);
    expect(button).not.toContain(ENV.picker.none);
  });

  it("says what the launch will say, before somebody presses it", () => {
    expect(unreadable()).toContain('data-testid="project-form-environment-unreadable"');
    expect(said(unreadable())).toContain(ENV.picker.unreadable);
  });

  /**
   * **Not while the list is still coming.** Everything is absent from a list
   * that has not arrived, and a refusal drawn over a request in flight is a
   * screen that cries wolf on every open.
   */
  it("holds its tongue until the list has landed", () => {
    const html = form({
      on: project({ environmentId: "env_1" }),
      environments: [],
      loading: true,
    });
    expect(html).not.toContain('data-testid="project-form-environment-unreadable"');
    // And it still refuses to say None, because the pointer is set.
    const at = html.indexOf('data-testid="project-form-environment-pick"');
    expect(html.slice(at, html.indexOf("</button>", at))).not.toContain(ENV.picker.none);
  });
});

/**
 * What the caller does with the answer.
 *
 * `ProjectEdit` has never carried an `environmentId`, and a draft handed whole
 * to `change` would put the field on the wire where serde drops it silently —
 * the pointer unsaved and nothing on screen to say so.
 */
describe("the draft the edit route is given", () => {
  it("drops the field that route has never had", () => {
    const sent = withoutEnvironment({ name: "Acme", description: "x", environmentId: "env_1" });
    expect(sent).toEqual({ name: "Acme", description: "x" });
    expect("environmentId" in sent).toBe(false);
  });

  it("keeps everything else, including a cleared description", () => {
    expect(withoutEnvironment({ name: "Acme", environmentId: null })).toEqual({ name: "Acme" });
  });
});

/**
 * **Zero new customer-facing strings**, which is this feature's hard
 * constraint and the one thing a reviewer cannot check by eye across 300
 * lines of JSX.
 *
 * The field reuses a control that already exists, so every word in it should
 * already be written down in `config/environments/copy.ts`. This reads the
 * source and fails on a quoted word that reaches the screen without going
 * through a copy module — which is how a string gets invented, shipped, and
 * then found by a translator rather than by a reviewer.
 *
 * Attributes a person reads are included; `className`, `data-testid`, `id`,
 * `role` and the rest are furniture and are not.
 */
describe("the words", () => {
  const source = readFileSync(
    fileURLToPath(new URL("./ProjectForm.tsx", import.meta.url)),
    "utf8",
  );
  /** From `<EnvironmentField` to the end — the part this ticket added. */
  const added = source.slice(source.indexOf("function EnvironmentField"));

  /**
   * `Sift`'s two props, and the only strings here not read from a copy module.
   *
   * **They are the prototype's, verbatim, and they are `Sift`'s own formula**
   * — `RepoMenu` writes *Search repositories* / *repository* and the schedules
   * sheet writes *Search zones* / *zone*, both inline, because the noun is
   * what the component inflects its no-match line from. Listed by name rather
   * than waved through by a rule, so that the day `Sift` grows a copy module
   * these two are the list of what moves into it.
   */
  const INLINE = ["Search environments", "environment"];

  it("puts no word on screen that is not in a copy module", () => {
    const literals = [...added.matchAll(/(?:placeholder|label|title|alt|noun)=\{?"([^"]+)"/g)]
      .map((m) => m[1])
      .filter((s) => !INLINE.includes(s));
    expect(literals).toEqual([]);
  });

  it("writes no bare sentence between tags", () => {
    // Text sitting directly in JSX, which is the other way a string arrives.
    const prose = [...added.matchAll(/>\s*([A-Z][a-z]+(?: [a-z]+){2,}[.?!])\s*</g)].map(
      (m) => m[1],
    );
    expect(prose).toEqual([]);
  });

  /**
   * And the guard is about the right region — a cheap check that the slice
   * above still contains the field, so the two tests cannot pass by reading
   * an empty string.
   */
  it("is reading the field it is about", () => {
    expect(added).toContain("ENV.picker.title");
    expect(added).toContain("ENV.page.holds");
    expect(added.length).toBeGreaterThan(2000);
  });
});
