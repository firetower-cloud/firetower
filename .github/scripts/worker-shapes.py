#!/usr/bin/env python3
"""The `worker` job's matrix and build command, read out of `release.yml`.

**One matrix, two entry points.** `worker-build.yml` runs the shapes a release
runs, and the way to be sure of that is to read them from the job that does it
rather than keep a second copy in step. A second copy drifts, and a guard that
builds something other than what ships is the defect this repository keeps
finding: a check that passes while checking nothing.

**It runs once, on Linux, and never on a build leg.** The first version ran on
every leg of the matrix, which put `import yaml` on `depot-macos-latest` —
where there is no PyYAML — and both Apple legs of #832 went red at the
extraction step. Red *as the guard for the macOS worker build*, which is the
one alarm it exists to raise: it cried wolf about the thing it is watching.

So the parse happens in the `read` job and the answer is passed to the legs as
a job output. The legs need no Python, no YAML and no network. The property
that made this worth doing is unchanged — what a leg builds is still read out
of `release.yml` rather than copied beside it.

Writes `matrix` and `build` to the file named by `--github-output`, and keeps
stdout for a person: a summary on success, a `::error` annotation on failure,
so a run's summary says the release job could not be read rather than showing
a traceback that reads like a build failure.
"""

import argparse
import json
import sys

import yaml

WORKFLOW = ".github/workflows/release.yml"
JOB = "worker"
STEP = "build"
# The only GitHub expression this knows how to turn into shell. Anything else
# in the build command is a question for a person: it may name a secret, an
# output or a context that does not exist here.
TRANSLATES = {"${{ matrix.target }}": '"$TARGET"'}


def give_up(title: str, why: str) -> "typing.NoReturn":  # noqa: F821
    """Fail in a way a run's summary can show.

    The annotation is what somebody reads first, and the distinction it has to
    carry is *this guard could not read the release job* against *the macOS
    worker is broken again*. Newlines are escaped because a workflow command
    is one line.
    """
    print(f"::error title={title}::{why.replace(chr(10), '%0A')}")
    print(f"\n{title}\n\n{why}\n", file=sys.stderr)
    sys.exit(1)


def job_of(workflow: dict) -> dict:
    job = workflow.get("jobs", {}).get(JOB)
    if job is None:
        give_up(
            f"No `{JOB}` job in {WORKFLOW}",
            f"It is what builds the worker for each shape, and this workflow "
            f"exists to run it without cutting a release. If it has been "
            f"renamed, rename it in worker-shapes.py too rather than letting "
            f"this build a matrix nobody ships. Nothing is wrong with the "
            f"macOS worker build; this guard could not find what to run.",
        )
    return job


def matrix_of(job: dict) -> str:
    shapes = job.get("strategy", {}).get("matrix", {}).get("include")
    if not shapes:
        give_up(
            f"`{JOB}` in {WORKFLOW} has no `strategy.matrix.include`",
            "There is nothing to build, which means either the matrix moved "
            "or the job stopped being a matrix. Both have to be taught here. "
            "Nothing is wrong with the macOS worker build; this guard could "
            "not find the shapes to run.",
        )
    # The shapes carry an `asset` naming the tarball a release uploads.
    # Nothing here uploads one, and leaving it in would put a filename in
    # every job's title that no artifact corresponds to.
    kept = [{"os": s["os"], "target": s["target"]} for s in shapes]
    return json.dumps({"include": kept})


def build_of(job: dict) -> str:
    command = next(
        (s.get("run") for s in job.get("steps", []) if s.get("name") == STEP),
        None,
    )
    if not command:
        give_up(
            f"`{JOB}` in {WORKFLOW} has no step named `{STEP}`",
            "That step is the command this has to run, and building something "
            "else would prove something else. Nothing is wrong with the macOS "
            "worker build; this guard could not find the command to run.",
        )
    for expression, shell in TRANSLATES.items():
        command = command.replace(expression, shell)
    if "${{" in command:
        give_up(
            f"`{JOB}`'s `{STEP}` step needs a context this cannot give it",
            f"It uses a GitHub expression that has no meaning outside a "
            f"release:\n\n    {command.strip()}\n\nTeach it, in TRANSLATES, or "
            f"give the command a form that needs no context. Guessing would "
            f"run something other than what a release runs, which is the one "
            f"thing this must not do.",
        )
    return command.strip()


def main() -> None:
    asked = argparse.ArgumentParser(description=__doc__)
    asked.add_argument(
        "--github-output",
        required=True,
        help="the GITHUB_OUTPUT file to write `matrix` and `build` into",
    )
    said = asked.parse_args()

    try:
        with open(WORKFLOW) as f:
            workflow = yaml.safe_load(f)
    except OSError as e:
        give_up(f"Cannot read {WORKFLOW}", f"{e}")

    # Both resolved before either is written, so a failure leaves no half an
    # answer behind for a build leg to act on.
    job = job_of(workflow)
    matrix = matrix_of(job)
    build = build_of(job)

    # The heredoc form, because a `run:` in that job may be several lines and
    # `key=value` cannot carry one.
    with open(said.github_output, "a") as out:
        out.write(f"matrix<<__FT_SHAPES__\n{matrix}\n__FT_SHAPES__\n")
        out.write(f"build<<__FT_SHAPES__\n{build}\n__FT_SHAPES__\n")

    print(f"{WORKFLOW} `{JOB}`:\n")
    for shape in json.loads(matrix)["include"]:
        print(f"  {shape['os']:<24} {shape['target']}")
    print(f"\n  build: {build}")


if __name__ == "__main__":
    main()
