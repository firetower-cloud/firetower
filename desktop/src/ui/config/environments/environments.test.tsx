/**
 * The Environments screens, as they come out.
 *
 * `renderToStaticMarkup` with a seeded cache, as the rest of `ui/` does: no
 * jsdom, no testing-library, no network. What that reaches is every state a
 * screen is in because of its *data* — which is all of them here, since the
 * picker's two halves, the strike-through, the file's refusal and the read-only
 * editor are decided by what came off the server rather than by a gesture.
 *
 * What it cannot reach is what a click opens: the popover portals to the body
 * and the sharing sheet is an overlay. The rules behind both are in `rules.ts`
 * and tested directly, which is where the answers actually live.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { Environments } from "./Environments";
import { Editor } from "./Editor";
import { EnvironmentSection } from "./EnvironmentSection";
import { Variables } from "./Variables";
import { COPY } from "./copy";
import {
  getListEnvironmentsQueryKey,
  getOneEnvironmentQueryKey,
} from "~/api/generated/environments/environments";
import { getListReposQueryKey, getListRepoEnvQueryKey } from "~/api/generated/repos/repos";
import { getListDirectoriesQueryKey } from "~/api/generated/access/access";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import type { Environment, Project, Repo } from "~/api/generated/model";

const ME = {
  user: { id: "p_kevin", slug: "kevin", role: "member", name: "Kevin P", email: "k@acme.test" },
};

const repo = (slug: string): Repo =>
  ({ id: `r_${slug}`, slug, remote: `git@github.com:${slug}.git`, path: "u/kevin", defaultBranch: "main" }) as Repo;

const REPOS = [repo("acme/web"), repo("acme/ledger"), repo("acme/billing")];

const VARIABLES = ["NODE_ENV", "DATABASE_URL", "REDIS_HOST", "OTEL_EXPORTER_OTLP_ENDPOINT"];

function environment(p: Partial<Environment> = {}): Environment {
  return {
    id: "env_prod",
    path: "d/backend/acme_production",
    name: "Acme production",
    setup: "pnpm install --frozen-lockfile",
    envFile: ".env",
    repos: ["r_acme/web", "r_acme/ledger"],
    variables: VARIABLES,
    projects: 2,
    mayAdminister: true,
    createdAt: "2026-12-19T00:00:00Z",
    updatedAt: "2026-12-19T00:00:00Z",
    ...p,
  };
}

function seeded({
  environments,
  repoEnv,
}: {
  environments?: Environment[];
  repoEnv?: Record<string, string[]>;
} = {}) {
  const cache = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  });
  cache.setQueryData(getMeQueryKey(), ME);
  cache.setQueryData(getListReposQueryKey(), REPOS);
  cache.setQueryData(getListDirectoriesQueryKey(), [
    { id: "d_backend", name: "Backend", slug: "backend", level: "admin", workspaces: 0, hosts: 0, agentAccounts: 0, secrets: 0, skills: 0, projects: 1, environments: 2 },
  ]);
  if (environments) {
    cache.setQueryData(getListEnvironmentsQueryKey(), environments);
    for (const e of environments) cache.setQueryData(getOneEnvironmentQueryKey(e.id), e);
  }
  for (const [id, names] of Object.entries(repoEnv ?? {})) {
    cache.setQueryData(getListRepoEnvQueryKey(id), names);
  }
  return cache;
}

const draw = (cache: QueryClient, node: React.ReactNode) =>
  renderToStaticMarkup(<QueryClientProvider client={cache}>{node}</QueryClientProvider>);

/**
 * What a person reads, with the markup taken out.
 *
 * **For the absences, and only for them.** Two of these assertions passed the
 * wrong thing first time round: *no `overrides`* matched this screen's own
 * `data-testid="environment-variable-overrides"`, and *no `Run`* matched the
 * word *Runs* in the setup script's helper line. Both were the test being
 * wrong about where it was looking rather than the screen being wrong, and an
 * absence asserted against a tag soup is an absence that passes for the wrong
 * reason as easily as it fails for one.
 *
 * `aria-label` and `title` are kept, because they are read out and a control
 * that exists only for a screen reader is still a control on the screen.
 */
function text(html: string): string {
  const labels = [...html.matchAll(/(?:aria-label|title)="([^"]*)"/g)].map((m) => m[1]);
  /* **Entities decoded, or the haystack is not what anybody reads.** React
     escapes an apostrophe to `&#x27;`, so asserting a sentence holding `can't`
     against the raw markup fails for a reason that has nothing to do with the
     sentence — which is the same mistake as matching across a line break. */
  return `${html.replace(/<[^>]*>/g, " ")} ${labels.join(" ")}`
    .replace(/&#x27;|&#39;/g, "'")
    .replace(/&quot;/g, '"')
    .replace(/&amp;/g, "&")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/\s+/g, " ");
}

/* ── The list ──────────────────────────────────────────────────────────── */

describe("the list", () => {
  const html = () =>
    draw(
      seeded({
        environments: [
          environment(),
            environment({ id: "env_sandbox", name: "Ledger sandbox", path: "u/kevin/ledger_sandbox", variables: ["NODE_ENV", "DATABASE_URL"], repos: ["r_acme/ledger"], projects: 1, envFile: null }),
        ],
      }),
      <Environments open={null} />,
    );

  it("says what each bundle is made of", () => {
    expect(html()).toContain(COPY.page.holds(4, 2));
    expect(html()).toContain(COPY.page.holds(2, 1));
  });

  /** The fact you want before opening a shared bundle and changing it. */
  it("says how many projects point at one", () => {
    expect(html()).toContain(COPY.page.projects(2));
    expect(html()).toContain(COPY.page.projects(1));
  });

  it("draws the path as a fact", () => {
    expect(html()).toContain('<span class="path">d/backend</span>');
    /* Your own space reads `yours`, which is `where()`'s own answer and what
       every other chip and path in the app says. */
    expect(html()).toContain('<span class="path">yours</span>');
  });

  /**
   * **The recorded finding, as a standing check.**
   *
   * `WhoCanAccess look="chip"` cannot sit on a row that navigates — a button
   * cannot contain a button — and a row here does. The chip's own title is the
   * thing to look for, because that is what `WhoCanAccess` renders and nothing
   * else in the app does.
   *
   * Without this, somebody reading "reuse the filing chip" and adding it to the
   * row would produce invalid HTML that renders, and React only warns about it
   * in the browser console.
   */
  it("puts no filing chip on a row", () => {
    const out = html();
    expect(text(out)).not.toContain("Who can access it");
    /* And the thing that made it impossible is still true: the rows are
       buttons. If they stop being buttons the chip becomes legal and this
       test should be reconsidered rather than silently kept. */
    expect(out).toContain('<button class="r"');
  });

  it("has no sentence defining what an environment is, when there are none", () => {
    const out = draw(seeded({ environments: [] }), <Environments open={null} />);
    expect(out).toContain(COPY.page.emptyTitle);
    expect(out).toContain(COPY.page.new);
  });

  /**
   * The page's header action is not drawn when the body is a `Blank` whose
   * action is the same action — `bits.tsx` states the rule and leaves it with
   * the caller.
   */
  it("offers New environment once when the list is empty", () => {
    const out = draw(seeded({ environments: [] }), <Environments open={null} />);
    expect(out.split(COPY.page.new).length - 1).toBe(1);
  });
});

/* ── Making one ────────────────────────────────────────────────────────── */

describe("new environment", () => {
  it("asks for a name and nothing else", () => {
    const out = draw(seeded({ environments: [] }), <Environments open="new" />);
    expect(out).toContain(COPY.form.name);
    expect(out).toContain(COPY.form.namePlaceholder);
    /* **Where it lives was a row of directory pills here and it has gone.**
       `Backend` is seeded as a directory this person administers, so if the
       step came back it would be on the screen. */
    expect(text(out)).not.toContain("Where it lives");
    expect(text(out)).not.toContain("Backend");
    expect(text(out)).not.toContain("Only you");
  });

  /** The disabled state is the requirement: no asterisk, no "required". */
  it("has Create dead until there is a name", () => {
    const out = draw(seeded({ environments: [] }), <Environments open="new" />);
    expect(out).toMatch(/<button disabled=""[^>]*data-testid="environment-create"/);
    expect(text(out)).not.toContain("required");
    expect(text(out)).not.toContain("*");
  });

  /**
   * **The path is the answer to "where".** Started from Configuration it is
   * yours, and the line says so before anybody has met the rule that makes it
   * matter.
   */
  it("previews the path it will have", () => {
    const out = draw(seeded({ environments: [] }), <Environments open="new" />);
    expect(out).toContain("u/kevin/");
  });
});

/* ── The editor ────────────────────────────────────────────────────────── */

function editor(p: Partial<Environment> = {}) {
  const it = environment(p);
  return draw(
    seeded({ environments: [it] }),
    <Editor
      environment={it}
      repos={REPOS}
      onSave={() => {}}
      onSetRepos={() => {}}
      onAddVariable={() => {}}
      onPasteVariables={async () => null}
      onRevealVariable={async () => null}
      onRemoveVariable={() => {}}
      onRemove={() => {}}
    />,
  );
}

describe("the editor", () => {
  /**
   * **Clone, inject, run.** The file's resolved paths and the strike-through
   * both name repositories, so the repositories are on screen before either.
   */
  it("is in the order the session starts in", () => {
    const out = editor();
    const at = (s: string) => out.indexOf(s);
    expect(at(COPY.one.repositories)).toBeGreaterThan(-1);
    expect(at(COPY.one.repositories)).toBeLessThan(at(COPY.one.variables));
    expect(at(COPY.one.variables)).toBeLessThan(at(COPY.one.setup));
  });

  it("says what points at it", () => {
    expect(editor()).toContain(COPY.one.usedBy(2));
  });

  /** Nothing at zero. A page cannot open by narrating an absence. */
  it("says nothing about projects when nothing points at it", () => {
    const out = editor({ projects: 0 });
    expect(out).not.toContain("Used by");
  });

  /**
   * **This asserted there was no *Reveal*.**
   *
   * The premise was that no route hands a value back, and
   * `api::secrets::reveal_secret` had been doing exactly that since before
   * this screen was written. So the assertion was the false sentence in the
   * place where it acted — it would have reddened the day somebody added the
   * control, which is the one thing it should not have done.
   *
   * What is true is the pair below: dots at rest, and the control that asks.
   * `No copy button` survives, because there still is not one.
   */
  it("names every variable, draws dots where a value would be, and offers the ask", () => {
    const out = editor();
    for (const name of VARIABLES) expect(out).toContain(name);
    expect(out).toContain("••••••••");
    /* No value, because none has been asked for: nothing on this screen has
       one to draw. */
    expect(out).not.toContain("environment-variable-shown");
    expect(out).not.toContain(COPY.variables.revealed);
    /* And the way to ask, named for whoever is not looking at the row. */
    expect(text(out)).toContain(COPY.variables.reveal);
    expect(text(out)).toContain(COPY.variables.revealHint);
    expect(text(out)).not.toContain("Copy");
  });

  it("offers replace as the only write a value gets", () => {
    const out = editor();
    expect(out).toContain(COPY.variables.replace);
    expect(out).toContain(COPY.variables.add);
    expect(out).toContain(COPY.variables.paste);
  });

  /* The repository's variables are seeded, so the strike has something to
     say. `DATABASE_URL` is set by both; `NODE_ENV` by one. */
  const colliding = { "r_acme/web": ["NODE_ENV", "DATABASE_URL"], "r_acme/ledger": ["DATABASE_URL"] };

  it("draws precedence as one struck line and nothing else", () => {
    const it = environment();
    const out = draw(
      seeded({ environments: [it], repoEnv: colliding }),
      <Editor
        environment={it}
        repos={REPOS}
        onSave={() => {}}
        onSetRepos={() => {}}
        onAddVariable={() => {}}
        onPasteVariables={async () => null}
        onRevealVariable={async () => null}
        onRemoveVariable={() => {}}
        onRemove={() => {}}
      />,
    );
    expect(out).toContain("<del");
    expect(out).toContain("acme/web");
    /* **No label, no control, nothing clickable.** Repository variables are on
       a deprecation path, so this must not grow furniture that outlives them.
       The strike itself is a `<del>`, which is not a button and has no handler
       — what is asserted is that no word was put beside it. */
    expect(text(out)).not.toContain("Overridden");
    expect(text(out)).not.toContain("overridden");
    expect(text(out)).not.toContain("Resolve");
    expect(text(out)).not.toContain("Precedence");
    expect(out).not.toMatch(/<a[\s>]/);
  });

  it("says where the file lands, one line per repository", () => {
    const out = editor();
    expect(out).toContain("acme/web/.env");
    expect(out).toContain("acme/ledger/.env");
  });

  /** The toggle refuses rather than accepting a setting with nowhere to land. */
  it("refuses the file when there is no repository", () => {
    const out = editor({ repos: [] });
    expect(out).toContain(COPY.variables.noRepositories);
    expect(out).toMatch(/<button[^>]*disabled=""[^>]*class="tog"/);
  });

  /** Absence is the state. A row reading *File — none* is about nothing. */
  it("draws no path when it writes no file", () => {
    const out = editor({ envFile: null });
    expect(out).not.toContain("acme/web/.env");
  });

  it("is the repo textarea with its shipped line, and no editor", () => {
    const out = editor();
    expect(out).toContain(COPY.one.setupNote);
    expect(out).toContain("<textarea");
    /* No highlighting, no gutter, no run. The helper line says *Runs after
       checkout*, so what is checked is that nothing offers to run it. */
    expect(text(out)).not.toContain("Run it");
    expect(text(out)).not.toContain("Test");
    expect(text(out)).not.toContain("Format");
    expect(out).not.toContain("<pre");
    expect(out).not.toContain("<code");
  });

  /**
   * **The chip is on this header**, because the list's rows could not carry it.
   */
  it("carries the filing chip", () => {
    expect(text(editor())).toContain("Who can access it");
    expect(editor()).toContain("d/backend");
  });

  /**
   * Somebody who may read it and not change it is shown what is true and
   * offered nothing to change — which is `Sharing`'s own rule, and needs no
   * sentence of its own.
   */
  describe("when they may not change it", () => {
    const out = () => editor({ mayAdminister: false });

    it("still says what is in it", () => {
      for (const name of VARIABLES) expect(out()).toContain(name);
      expect(out()).toContain(COPY.one.setupNote);
    });

    it("draws no write control", () => {
      const html = out();
      const said = text(html);
      expect(said).not.toContain(COPY.variables.paste);
      expect(said).not.toContain(COPY.variables.replace);
      /* **Including the reveal.** A read of a value takes admin on the
         environment — `api::secrets::reaching` — so a reader who cannot change
         what runs in it cannot read what it holds either, and the control is
         not drawn for them. */
      expect(said).not.toContain(COPY.variables.reveal);
      expect(said).not.toContain(COPY.variables.revealHint);
      expect(said).not.toContain(COPY.one.addRepository);
      expect(said).not.toContain(COPY.variables.file);
      /* `Add`, `Save` and `Remove` are substrings of nothing else on this
         screen once the markup is gone, so they are checked as whole words. */
      expect(said).not.toMatch(/\bAdd\b/);
      expect(said).not.toMatch(/\bSave\b/);
      expect(said).not.toMatch(/\bRemove\b/);
      /* And nothing is editable, which is the part a missing label would not
         catch: the textarea is there and disabled. */
      expect(html).toMatch(/<textarea[^>]*disabled=""/);
    });

    it("still carries the chip, which opens for everybody", () => {
      expect(text(out())).toContain("Who can access it");
    });
  });
});

/**
 * **A value reaches the screen only because somebody asked for it.**
 *
 * The two halves of that, as two renders of one component with one difference
 * between them: whether a reveal has come back. Neither passes for the other's
 * reason — a list that drew the value unconditionally fails the first, and one
 * that never drew it fails the second.
 *
 * **`Variables` directly, and the value is the bait.** `postgres://…` is in
 * both fixtures; what changes is whether this screen has been handed it. The
 * row is where it would appear, so the row is what is rendered, and the suite's
 * standing arrangement has no clicks in it — the gesture is the editor's own
 * state and the thing worth pinning is what each state draws.
 *
 * The only producer of that state is the reveal route: an environment read
 * carries variable *names*, `Environment.variables` is `string[]`, and there is
 * no field on it a value could arrive in. `Editor` fills the map from
 * `onRevealVariable` and from nothing else.
 */
describe("a value, before and after it is asked for", () => {
  const SECRET = "postgres://ledger@db.internal:5432/ledger";

  const list = (revealed: Record<string, string>) =>
    draw(
      seeded(),
      <Variables
        names={["DATABASE_URL", "NODE_ENV"]}
        repos={[]}
        repoVariables={{}}
        mayAdminister
        revealed={revealed}
        file={null}
        onFile={() => {}}
        onAdd={() => {}}
        onPaste={async () => null}
        onReveal={() => {}}
        onHide={() => {}}
        onReplace={() => {}}
        onRemove={() => {}}
      />,
    );

  it("is dots until then, and the receipt is not on screen", () => {
    const out = list({});
    expect(out).toContain("••••••••");
    expect(out).not.toContain(SECRET);
    expect(out).not.toContain(COPY.variables.revealed);
    /* The control reads *Reveal*, not *Hide*: there is nothing to hide. */
    expect(text(out)).toContain(COPY.variables.reveal);
    expect(text(out)).not.toContain(COPY.variables.hide);
  });

  it("is on screen once it has been asked for, and says the read was logged", () => {
    const out = list({ DATABASE_URL: SECRET });
    expect(out).toContain(SECRET);
    /* Said on the screen that revealed it, rather than left in a log somebody
       has to know exists. */
    expect(out).toContain(COPY.variables.revealed);
    /* The way back off the screen, in the place the ask was. */
    expect(text(out)).toContain(COPY.variables.hide);

    /* **And only that one.** The other row is still covered, so the reveal is
       per variable rather than a switch over the list. */
    expect(out).toContain("••••••••");
    expect(out.split(COPY.variables.revealed).length - 1).toBe(1);
  });

  /**
   * An empty value is a value somebody stored — `FOO=` is what the `.env`
   * grammar means by one, and the bulk route keeps it. Drawing dots for it
   * would say the reveal had not happened, which is the difference between
   * `?? null` and `|| null` on the row.
   */
  it("says an empty value is empty rather than redrawing the dots", () => {
    const out = list({ DATABASE_URL: "" });
    expect(out).toContain("environment-variable-shown");
    expect(out).toContain(COPY.variables.revealed);
    /* One row is covered — `NODE_ENV` — and it is not this one. */
    expect(out.split("••••••••").length - 1).toBe(1);
  });
});

/**
 * **The editor holds a draft, so it must not hold the wrong one.**
 *
 * The setup script and the file path are edited in the component's own state
 * and committed by `Save`. Moving from one environment to the next renders the
 * same component with different props, so without a key React keeps the
 * instance — and hands somebody the previous environment's script under the new
 * one's name, one press of `Save` away from writing it there.
 *
 * Checked at the seam rather than through two renders, because a static render
 * has no second one: what makes it impossible is the `key`, and that is what
 * this reads.
 */
describe("one environment's draft is not another's", () => {
  it("keys the editor by the environment it is editing", () => {
    const source = readFileSync(new URL("./Environments.tsx", import.meta.url), "utf8");
    expect(source).toMatch(/<Editor\s+key=\{one\.data\.id\}/);
  });

  /* And the two scripts are genuinely different, so the bug would have been
     visible — a fixture where both are blank proves nothing. */
  it("has two environments with different scripts to confuse", () => {
    expect(environment().setup).not.toBe(environment({ setup: "pnpm install" }).setup);
  });
});

/* ── The project's section ─────────────────────────────────────────────── */

const project = (p: Partial<Project> = {}): Project =>
  ({
    id: "p_ledger",
    name: "Ledger rounding",
    path: "d/backend/ledger_rounding",
    workspaces: 4,
    mayWrite: true,
    createdAt: "2026-12-19T00:00:00Z",
    updatedAt: "2026-12-19T00:00:00Z",
    ...p,
  }) as Project;

describe("the project's environment", () => {
  const far = environment({ id: "env_sandbox", name: "Ledger sandbox", path: "u/kevin/ledger_sandbox", projects: 1 });

  const section = (environmentId: string | null, list = [environment(), far]) =>
    draw(
      seeded({ environments: list }),
      <EnvironmentSection project={project()} environmentId={environmentId} />,
    );

  it("names the one it points at", () => {
    expect(section("env_prod")).toContain("Acme production");
  });

  /** Names, not counts: the reader is deciding whether this is the right bundle. */
  it("lists the variables rather than counting them", () => {
    const out = section("env_prod");
    for (const name of VARIABLES) expect(out).toContain(name);
    expect(out).not.toContain(COPY.page.holds(4, 2));
  });

  it("says where the file lands and what it brings", () => {
    const out = section("env_prod");
    expect(out).toContain(COPY.picker.factFile);
    expect(out).toContain("acme/web");
    expect(out).toContain(COPY.picker.factSetup);
    expect(out).toContain("pnpm install --frozen-lockfile");
  });

  /** **Off states draw nothing.** No empty plate, no sentence. */
  it("draws nothing but the control when it points at none", () => {
    const out = section(null);
    expect(out).toContain(COPY.picker.none);
    expect(text(out)).not.toContain(COPY.picker.edit);
    expect(text(out)).not.toContain(COPY.picker.factVariables);
    expect(text(out)).not.toContain("Who can access it");
  });

  it("is the one way through to changing it", () => {
    const out = section("env_prod");
    expect(out).toContain(COPY.picker.edit);
    /* Nothing in the section is editable. */
    expect(out).not.toContain("<textarea");
    expect(out).not.toContain("<input");
  });

  it("carries the filing chip beside the control", () => {
    expect(text(section("env_prod"))).toContain("Who can access it");
  });

  /**
   * **Points at nothing, and points at something unreadable, are two states.**
   *
   * `chosen` is `null` for both — the environment is looked up in the list the
   * reader can see, and an unreadable one is not in it — so a bare `find` drew
   * `None` over a project whose sessions will not start at all. The pointer is
   * what tells them apart.
   *
   * Each case below is a different *pair*: what is drawn, and what is not. A
   * test that only asserted the sentence appears would pass while `None` sat
   * beside it saying the opposite.
   */
  describe("when it points at one the reader cannot see", () => {
    /* The list holds the sandbox and not `env_hidden`, which is what being
       unable to read it looks like from here. */
    const hidden = () =>
      draw(
        seeded({ environments: [far] }),
        <EnvironmentSection project={project()} environmentId="env_hidden" />,
      );

    it("says what the launch will say", () => {
      expect(text(hidden())).toContain(COPY.picker.unreadable);
    });

    /** The defect itself: the sentence is worth nothing if `None` is beside it. */
    it("does not say None", () => {
      expect(text(hidden())).not.toContain(COPY.picker.none);
    });

    /**
     * **The control stays.** `deselect` asks `Admin` on the project and
     * nothing of the environment, so that somebody who administers a project
     * can always get it out of a configuration they cannot read — and a screen
     * that removed the picker here would shut the one door the server left
     * open.
     */
    it("leaves the way out open", () => {
      expect(hidden()).toContain('data-testid="project-environment-pick"');
    });

    /** Nothing is claimed about a bundle nobody here can read. */
    it("draws no facts and no chip", () => {
      const out = hidden();
      expect(text(out)).not.toContain(COPY.picker.factVariables);
      expect(text(out)).not.toContain("Who can access it");
      expect(text(out)).not.toContain(COPY.picker.edit);
    });

    /**
     * **And the other state still reads the other way.** Both of these pass if
     * the branch is inverted and only one of them is written down, which is
     * what makes them a pair rather than two tests.
     */
    it("still says None when it genuinely points at nothing", () => {
      const out = draw(
        seeded({ environments: [environment(), far] }),
        <EnvironmentSection project={project()} environmentId={null} />,
      );
      expect(text(out)).toContain(COPY.picker.none);
      expect(text(out)).not.toContain(COPY.picker.unreadable);
    });

    /**
     * **Not while the list is still arriving.** Everything is absent from a
     * list that has not loaded, so the pointer would read as unreadable on
     * every open — a refusal drawn over a request in flight.
     */
    it("claims neither state while the list is still coming", () => {
      const cache = new QueryClient({
        defaultOptions: { queries: { retry: false, refetchOnMount: false } },
      });
      cache.setQueryData(getMeQueryKey(), ME);
      cache.setQueryData(getListReposQueryKey(), REPOS);
      const out = draw(
        cache,
        <EnvironmentSection project={project()} environmentId="env_hidden" />,
      );
      expect(text(out)).not.toContain(COPY.picker.unreadable);
      /* And not `None` either: a pointer that is set is not nothing, and a
         list that has not arrived cannot say which one it is. */
      expect(text(out)).not.toContain(COPY.picker.none);
    });
  });

  /**
   * A project cannot point at one outside its root, and the picker will not
   * offer it — but it is still listed. The split is `reachableFrom`'s and is
   * tested there; what this holds is that the section renders with one of each
   * without complaint, and that the legend names the root rather than the
   * project.
   */
  it("names the root the legend is about", () => {
    expect(COPY.picker.notIn("d/backend")).toBe("Not in d/backend");
    expect(section("env_prod")).toContain("Acme production");
  });
});
