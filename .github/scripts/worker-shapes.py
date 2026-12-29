#!/usr/bin/env python3
"""The `worker` job's matrix and build command, read out of `release.yml`.

**One matrix, two entry points.** `worker-build.yml` runs the shapes a release
runs, and the way to be sure of that is to read them from the job that does it
rather than keep a second copy in step. A second copy drifts, and a guard that
builds something other than what ships is the defect this repository keeps
finding: a check that passes while checking nothing.

Two modes, because a matrix is data and a build is code:

  --matrix  the `GITHUB_OUTPUT` line for `strategy.matrix`, as JSON.
  --build   a shell script that runs the job's `build` step for `$TARGET`.
            Written out and then run, rather than interpolated into a `run:`,
            so what executes is what was read and the log shows it.

Either way it exits non-zero saying what it could not find. A silent fallback
to a hardcoded answer would be the drift this exists to prevent, arriving the
day somebody renames the job.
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


def job_of(workflow: dict) -> dict:
    job = workflow.get("jobs", {}).get(JOB)
    if job is None:
        sys.exit(
            f"{WORKFLOW} has no `{JOB}` job. It is what builds the worker for "
            f"each shape, and this workflow exists to run it without cutting a "
            f"release — so if it has been renamed, rename it here too rather "
            f"than letting this build a matrix nobody ships."
        )
    return job


def matrix_of(job: dict) -> str:
    shapes = job.get("strategy", {}).get("matrix", {}).get("include")
    if not shapes:
        sys.exit(
            f"`{JOB}` in {WORKFLOW} has no `strategy.matrix.include`. There is "
            f"nothing to build, which means either the matrix moved or the job "
            f"stopped being a matrix — both of which this has to be taught."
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
        sys.exit(
            f"`{JOB}` in {WORKFLOW} has no step named `{STEP}`. That step is "
            f"the command this has to run — building something else would "
            f"prove something else."
        )
    for expression, shell in TRANSLATES.items():
        command = command.replace(expression, shell)
    if "${{" in command:
        sys.exit(
            f"`{JOB}`'s `{STEP}` step uses a GitHub expression this does not "
            f"know how to run outside a release:\n\n    {command}\n\n"
            f"Teach it, in TRANSLATES, or give the command a form that needs "
            f"no context. Guessing would run something other than what a "
            f"release runs, which is the one thing this must not do."
        )
    return command


def main() -> None:
    asked = argparse.ArgumentParser(description=__doc__)
    asked.add_argument("--matrix", action="store_true")
    asked.add_argument("--build", action="store_true")
    said = asked.parse_args()

    with open(WORKFLOW) as f:
        job = job_of(yaml.safe_load(f))

    # Resolved before anything is printed, so a failure leaves no half a
    # script behind for a `>` redirection to have captured.
    said.matrix and print(f"matrix={matrix_of(job)}")
    if said.build:
        command = build_of(job)
        print("set -eux")
        print(command)


if __name__ == "__main__":
    main()
