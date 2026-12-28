#!/usr/bin/env python3
"""Coordinate GitHub Actions dry-runs and explicitly selected publication."""
import argparse
import os
import sys
import time
from urllib.parse import urlencode

sys.dont_write_bytecode = True
from release_actions import (RELEASE_ALL_REF, REPOSITORY, actions_context, candidate_run,
                             github, output, require, require_formal_dispatch, summary)

WORKFLOWS = {
    "prepare": ("release.yml", "Prepare Release"),
    **{step: ("release-publish.yml", "Publish Release") for step in ("preview", "publish", "finalize")},
    "check": ("release-check.yml", "Check Release"),
}


def find_child(filename, title, revision):
    matches = []
    for page in range(1, 21):
        query = urlencode({"event": "workflow_dispatch", "branch": "main", "head_sha": revision, "per_page": 100, "page": page})
        runs = github(f"actions/workflows/{filename}/runs?{query}")["workflow_runs"]
        matches.extend(run for run in runs if run["display_title"] == title)
        require(len(matches) <= 1, "Multiple child runs claim the same pipeline step; inspect without dispatching again")
        if len(runs) < 100:
            return matches[0] if matches else None
    raise ValueError("Child-run search exceeded its bound; no workflow was dispatched")


def validate_child(run, filename, title, revision, allow_initializing=False):
    fields = [
        ("event", run.get("event"), "workflow_dispatch"),
        ("path", run.get("path"), ".github/workflows/" + filename),
        ("head_branch", run.get("head_branch"), "main"),
        ("head_sha", run.get("head_sha"), revision),
        ("display_title", run.get("display_title"), title),
        ("repository", (run.get("repository") or {}).get("full_name"), REPOSITORY),
        ("head_repository", (run.get("head_repository") or {}).get("full_name"), REPOSITORY),
    ]
    mismatches = [(field, value) for field, value, expected in fields if value != expected]
    # The exact dispatched Run ID is already known, but GitHub can expose its
    # default name/empty metadata before evaluating run-name and inputs.
    if allow_initializing and mismatches and all(value in (None, "") or (field == "display_title" and value == title.split(" [", 1)[0]) for field, value in mismatches):
        return False
    require(not mismatches, "Child workflow identity/source differs from this manual pipeline: " + ", ".join(field for field, _ in mismatches))
    return True


def read_child(run_id, filename, title, revision):
    deadline = time.monotonic() + 60
    announced = False
    while True:
        # The dispatch receipt can precede visibility of this exact ID in the run API.
        run = github(f"actions/runs/{run_id}", missing=True)
        if run is not None:
            require(run.get("id") == run_id, "Child workflow identity/source differs from this manual pipeline: id")
            if validate_child(run, filename, title, revision, allow_initializing=True):
                return run
        remaining = deadline - time.monotonic()
        require(remaining > 0, f"Child metadata did not initialize within one minute; inspect exact Run ID {run_id}. No second workflow was dispatched")
        if not announced:
            summary(f"Waiting for GitHub to initialize child metadata for exact Run ID **{run_id}**; repository/source checks remain required before continuing.")
            announced = True
        time.sleep(min(5, remaining))


def dispatch_and_wait(step, inputs, revision):
    filename, name = WORKFLOWS[step]
    parent = os.environ.get("GITHUB_RUN_ID", "")
    require(parent.isdigit(), "Missing manual pipeline Run ID")
    key = f"release-{parent}-{step}"
    title = f"{name} [{key}]"
    require(github("git/ref/heads/main")["object"]["sha"] == revision,
            "main changed during the pipeline; retain the original candidate and follow the release recovery guide")
    run = find_child(filename, title, revision)
    minimum_attempt = 1
    if run is None:
        try:
            dispatched = github(f"actions/workflows/{filename}/dispatches", method="POST", payload={"ref": "main", "inputs": {**inputs, "pipeline_key": key, "expected_revision": revision}})
            require(isinstance(dispatched, dict) and isinstance(dispatched.get("workflow_run_id"), int), "Dispatch did not return an exact Run ID; inspect the pipeline key before retrying")
            run_id = dispatched["workflow_run_id"]
        except (RuntimeError, ValueError):
            # A timed-out response may have created the run. Never POST twice.
            for _ in range(6):
                run = find_child(filename, title, revision)
                if run:
                    break
                time.sleep(10)
            require(run is not None, f"Dispatch outcome is unknown for {key}; inspect Actions before retrying. No second dispatch was sent")
            run_id = run["id"]
    else:
        run_id = run["id"]
        if not validate_child(run, filename, title, revision, allow_initializing=True):
            run = read_child(run_id, filename, title, revision)
        if run["status"] == "completed" and run["conclusion"] != "success":
            minimum_attempt = run["run_attempt"] + 1
            route = "rerun-failed-jobs" if run["conclusion"] == "failure" else "rerun"
            github(f"actions/runs/{run_id}/{route}", method="POST")
    summary(f"**{name}:** https://github.com/{REPOSITORY}/actions/runs/{run_id} (pipeline key `{key}`). Existing matching runs are reused; failed steps resume their original Run ID.")
    output("child_run_id", str(run_id))
    deadline = time.monotonic() + 5400
    while time.monotonic() < deadline:
        run = read_child(run_id, filename, title, revision)
        if run["run_attempt"] >= minimum_attempt and run["status"] == "completed":
            require(run["conclusion"] == "success", f"{name} did not pass: https://github.com/{REPOSITORY}/actions/runs/{run_id}. Preserve candidate {inputs.get('candidate_run_id', run_id)}; retry only the failed step")
            return str(run_id)
        time.sleep(10)
    raise ValueError(f"Waiting for {name} exceeded 90 minutes; child run {run_id} was not cancelled or dispatched again")


def run_step(step, selected, pre_release=False):
    revision = actions_context()
    require(os.environ.get("GITHUB_WORKFLOW_REF") == RELEASE_ALL_REF, "Pipeline coordination requires the manual Release All workflow")
    selected = str(selected).strip()
    if step == "prepare" and selected:
        resolved = candidate_run(selected)
        resolved_id = str(resolved["id"])
        output("candidate_run_id", resolved_id)
        origin = f" (resolved from Release All **{selected}**)" if resolved_id != selected else ""
        summary(f"Reusing original candidate **{resolved_id}**{origin}; no preparation or rebuild was dispatched.")
        return resolved_id
    if step == "prepare":
        selected = dispatch_and_wait(step, {"pre_release": str(pre_release).lower()}, revision)
        output("candidate_run_id", selected)
        return selected
    if step in ("publish", "finalize", "check"):
        original = str(require_formal_dispatch().get("candidate_run_id") or "").strip()
        if original:
            expected_id = original if original == selected else str(candidate_run(original)["id"])
            require(expected_id == selected, "The candidate differs from the manual dispatch selection")
    require(selected.isdigit(), "Select an original successful Release All or Prepare Release Run ID")
    resolved_id = str(candidate_run(selected)["id"])
    inputs = {"candidate_run_id": resolved_id}
    if step != "check":
        inputs["operation"] = step
    return dispatch_and_wait(step, inputs, revision)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("step", choices=WORKFLOWS)
    args = parser.parse_args()
    try:
        run_step(args.step, os.environ.get("CANDIDATE_RUN_ID", ""), os.environ.get("PRE_RELEASE") == "true")
    except (ValueError, RuntimeError, KeyError, OSError) as error:
        parser.exit(1, f"Release pipeline stopped: {error}\n")


if __name__ == "__main__":
    main()
