/**
 * `wire.ts` is temporary, and this is what stops it being permanent.
 *
 * The screens were built while the HTTP endpoints were being written in
 * parallel, so there is no generated client for them yet and `wire.ts` names
 * the routes and mirrors the shapes by hand. That is a reasonable thing to do
 * for a week and a bad thing to still be doing in a month — and the way a file
 * like this survives is that nothing ever goes red on account of it.
 *
 * So two things do.
 *
 * **The shapes are held to the Rust that decides them.** Every field below is
 * read out of `crates/ft-server/src/environments.rs`, which merged with the
 * data layer and is what the handlers serialize. A field renamed there and not
 * here is a screen reading `undefined`, which has no type error and no runtime
 * one either — it simply draws nothing, which is the failure this exists for.
 *
 * **The `Project` widening fails the moment it is unnecessary.** `environmentOf`
 * reads `environmentId` off a project without asserting the generated `Project`
 * already has it. When the endpoints land and `just gen` runs, it will — and
 * this test goes red, pointing at the one line to delete. That is the only way
 * a shim gets removed rather than noticed and left.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { environmentOf } from "~/ui/config/environments/wire";

const SERVER = readFileSync(
  new URL("../../../../../crates/ft-server/src/environments.rs", import.meta.url),
  "utf8",
);

const WIRE = readFileSync(new URL("./wire.ts", import.meta.url), "utf8");

const PROJECT_MODEL = readFileSync(
  new URL("../../../api/generated/model/project.ts", import.meta.url),
  "utf8",
);

/** `env_file` ← `envFile`. Both structs are `#[serde(rename_all = "camelCase")]`. */
const snake = (camel: string) => camel.replace(/[A-Z]/g, (c) => `_${c.toLowerCase()}`);

describe("the shapes, against the Rust that serializes them", () => {
  it("read the server", () => {
    expect(SERVER).toContain("pub struct Environment {");
    expect(SERVER).toContain("pub struct NewEnvironment {");
    expect(SERVER).toContain("pub struct EnvironmentEdit {");
    /* And it renames, which is why `snake` above is the comparison. */
    expect(SERVER).toContain('#[serde(rename_all = "camelCase")]');
  });

  /** What `Environment` is, as the handlers will send it. */
  it.each([
    "id",
    "path",
    "name",
    "description",
    "setup",
    "envFile",
    "repos",
    "projects",
    "mayAdminister",
    "createdAt",
    "updatedAt",
  ])("Environment.%s is a field on the Rust struct", (field) => {
    expect(SERVER).toContain(`pub ${snake(field)}:`);
  });

  it.each(["name", "description", "directoryId"])(
    "NewEnvironment.%s is a field on the Rust struct",
    (field) => {
      expect(SERVER).toContain(`pub ${snake(field)}:`);
    },
  );

  /**
   * **`variables` is the one field that is not on the data layer's struct**, and
   * it is deliberate rather than missed: the endpoints branch adds it to the
   * read model as the variable *names*, which is what the project's section
   * draws and what the list's count is the length of.
   *
   * Asserted as an absence here so that the day it arrives, whoever rebases
   * sees this line and checks the two agree on *names* rather than on a count.
   */
  it("variables is the endpoints branch's addition, not the data layer's", () => {
    expect(SERVER).not.toContain("pub variables:");
    expect(WIRE).toContain("variables: string[]");
  });

  /** A value never comes back, and there is nowhere in the type to put one. */
  it("has no field that could carry a value", () => {
    expect(WIRE).not.toMatch(/^\s*value\??:/m);
    expect(WIRE).not.toContain("EnvVariable[]");
  });
});

describe("the Project widening", () => {
  it("reads the pointer when it is there", () => {
    expect(environmentOf({ environmentId: "env_prod" })).toBe("env_prod");
  });

  /** Omitted when a project points at nothing, which is not the same as `null`. */
  it("is null when a project points at nothing", () => {
    expect(environmentOf({})).toBeNull();
    expect(environmentOf({ environmentId: null })).toBeNull();
  });

  /**
   * **Delete `environmentOf` and read `it.environmentId` directly** when this
   * goes red. The widening exists only because the generated `Project` does not
   * carry the field yet; once it does, the widening hides a type the generator
   * is already asserting, and a cast that outlives its reason is how a client
   * stops being checked against its contract.
   */
  it("is still necessary", () => {
    expect(
      PROJECT_MODEL.includes("environmentId"),
      "`Project` carries `environmentId` now — delete `environmentOf` in wire.ts and read the field directly.",
    ).toBe(false);
  });
});
