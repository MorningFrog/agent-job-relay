#!/usr/bin/env python3
"""Manual Actions preparation, trusted npm publication and independent verification."""
import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time
from urllib.error import HTTPError, URLError
from urllib.parse import quote, urlencode
from urllib.request import HTTPRedirectHandler, Request, build_opener, urlopen

sys.dont_write_bytecode = True
from release_metadata import (REPO, PACKAGES, base_version, check_candidate, is_prerelease, require,
                              seal_candidate, semver_sort_key, sha256, source_metadata, validate_promotion)

REGISTRY = "https://registry.npmjs.org"
# Public npm version metadata can be cached for five minutes. Allow another
# minute for propagation after a cached response expires.
REGISTRY_METADATA_TIMEOUT = 360
REPOSITORY = "MorningFrog/agent-job-relay"
RELEASE_ALL_REF = f"{REPOSITORY}/.github/workflows/release-all.yml@refs/heads/main"
OIDC_REQUEST_ENV = ("ACTIONS_ID_TOKEN_REQUEST_TOKEN", "ACTIONS_ID_TOKEN_REQUEST_URL")
# These files do not contribute bytes to the runtime, npm packages or marketplace.
# Candidate recovery is always enabled for descendant commits within this allowlist
# and still verifies the original candidate and every asset.
RECOVERY_PATHS = frozenset({
    ".github/workflows/release.yml", ".github/workflows/release-publish.yml",
    ".github/workflows/release-check.yml", ".github/workflows/release-all.yml",
    ".github/actions/release-candidate/action.yml", "scripts/release_pipeline.py",
    "tests/integration.rs",  # Fixture isolation only; not embedded in payloads.
    "scripts/release_actions.py", "scripts/release_metadata.py", "scripts/finalize_release.py",
    "scripts/test_release.py", "scripts/README.md",
    "AGENTS.md", "PROJECT_SPEC.md", "CONTRIBUTING.md",
    "README.md", "README.zh-CN.md", "docs/release.md", "docs/testing.md",
    "docs/architecture.md", "docs/ci.md", "docs/IMPLEMENTATION_STATUS.md", "docs/TODO.md", "docs/security.md",
    "docs/adr/0013-unified-manual-release.md",
})


class NoCredentialRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        raise RuntimeError("Authenticated release API redirects are refused")


def request(url, token=None, method="GET", payload=None, binary=False, missing=False, context="Release API request"):
    headers = {"Accept": "application/octet-stream" if binary else "application/json", "User-Agent": "AgentJobRelay-release"}
    if url.startswith("https://api.github.com/"):
        headers["X-GitHub-Api-Version"] = "2026-03-10"
    if token:
        headers["Authorization"] = "Bearer " + token
    data = None
    if payload is not None:
        data = payload if isinstance(payload, bytes) else json.dumps(payload).encode()
        headers["Content-Type"] = "application/octet-stream" if isinstance(payload, bytes) else "application/json"
    try:
        opener = build_opener(NoCredentialRedirect).open if token else urlopen
        with opener(Request(url, data=data, headers=headers, method=method), timeout=30) as response:
            # Do not persist/log credential responses or unbounded registry output.
            content = response.read(128 * 1024 * 1024 + 1 if binary else 8 * 1024 * 1024 + 1)
            require(len(content) <= (128 if binary else 8) * 1024 * 1024, "Remote response exceeded release limit")
            return content if binary else (json.loads(content) if content else None)
    except HTTPError as error:
        error.close()
        if missing and error.code == 404:
            return None
        raise RuntimeError(f"{context} failed with HTTP {error.code} ({method}); no credential response was logged") from None
    except (URLError, TimeoutError):
        raise RuntimeError(f"{context} transport failed; no credential response was logged") from None


def github(path, **kwargs):
    token = os.environ.get("GH_TOKEN")
    require(token, "Missing automatic GitHub token")
    suffix = "/" + path if path else ""
    return request(f"https://api.github.com/repos/{REPOSITORY}{suffix}", token=token,
                   context=f"GitHub repository API {suffix.partition('?')[0] or '/'}", **kwargs)


class CommandError(RuntimeError):
    def __init__(self, argv, returncode, npm_code=None):
        self.npm_code = npm_code
        code = f", {npm_code}" if npm_code else ""
        super().__init__(f"{Path(str(argv[0])).name} {argv[1]} failed (exit {returncode}{code}); remote output withheld")


def command(argv, env=None, cwd=REPO, binary=False):
    result = subprocess.run(list(map(str, argv)), cwd=cwd, env=env, capture_output=True, text=not binary, timeout=180)
    if result.returncode:
        # npm/HTTP errors may contain tokens, signed URLs or private stage metadata.
        error_text = result.stderr.decode(errors="replace") if binary else result.stderr
        codes = re.findall(r"npm error code ([A-Z][A-Z0-9_]+)", error_text)
        raise CommandError(argv, result.returncode, codes[0] if codes else None)
    return result.stdout


def summary(message):
    print(message, flush=True)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as stream:
            stream.write(message + "\n\n")


def output(key, value):
    if os.environ.get("GITHUB_OUTPUT"):
        with open(os.environ["GITHUB_OUTPUT"], "a") as stream:
            stream.write(f"{key}={value}\n")


def actions_context():
    require(os.environ.get("GITHUB_ACTIONS") == "true" and os.environ.get("GITHUB_EVENT_NAME") == "workflow_dispatch", "Release network operations require a manual GitHub Actions run")
    require(os.environ.get("GITHUB_REPOSITORY") == REPOSITORY and os.environ.get("GITHUB_REF") == "refs/heads/main", "Release runs must select this repository's main branch")
    revision = os.environ.get("GITHUB_SHA", "")
    require(re.fullmatch(r"[0-9a-f]{40}", revision), "Invalid source revision")
    expected = os.environ.get("EXPECTED_RELEASE_REVISION")
    require(not expected or expected == revision, "main changed after the release pipeline started; no release operation was authorized for this revision")
    return revision


def dispatch_inputs():
    event_path = os.environ.get("GITHUB_EVENT_PATH")
    require(event_path, "Missing GitHub dispatch event")
    return json.loads(Path(event_path).read_text()).get("inputs") or {}


def require_formal_dispatch():
    inputs = dispatch_inputs()
    dry_run = inputs.get("dry_run")
    require(dry_run == "false" or dry_run is False, "Release All publication requires explicitly unchecking dry_run")
    return inputs


@contextmanager
def npm_environment(auth):
    (REPO / ".tmp").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="release-auth-", dir=REPO / ".tmp") as temp:
        root = Path(temp)
        config = root / "npmrc"
        env = os.environ.copy()
        for key in list(env):
            if key.lower().startswith("npm_config_") or key in ("NODE_AUTH_TOKEN", "NPM_TOKEN", "NPM_STAGE_TOKEN", "NPM_ID_TOKEN"):
                env.pop(key)
        if auth == "publish":
            require(all(env.get(key) for key in OIDC_REQUEST_ENV),
                    "npm Trusted Publishing requires id-token: write on the npm publish job in the release environment")
            env["npm_config_fetch_retries"] = "0"
        else:
            for key in OIDC_REQUEST_ENV:
                env.pop(key, None)
        for key in ("GH_TOKEN", "GITHUB_TOKEN", "GH_ENTERPRISE_TOKEN", "GITHUB_ENTERPRISE_TOKEN", "GH_CONFIG_DIR"):
            env.pop(key, None)
        config.write_text(f"registry={REGISTRY}\nignore-scripts=true\n")
        config.chmod(0o600)
        env.update(npm_config_userconfig=str(config), npm_config_globalconfig=str(root / "global-npmrc"), npm_config_cache=str(root / "cache"))
        yield env


def registry_version(entry):
    return request(f"{REGISTRY}/{quote(entry['name'], safe='')}/{quote(entry['version'], safe='')}", missing=True,
                   context=f"npm version lookup for {entry['name']}@{entry['version']}")


def registry_versions(name):
    doc = request(f"{REGISTRY}/{quote(name, safe='')}", missing=True,
                  context=f"npm version inventory for {name}")
    if doc is None:
        return set()
    versions = doc.get("versions")
    require(isinstance(versions, dict), f"Unexpected npm version inventory for {name}")
    return set(versions.keys())


def public_package(entry):
    published = registry_version(entry)
    if published is not None:
        require(published.get("name") == entry["name"] and published.get("version") == entry["version"] and published.get("dist", {}).get("integrity") == entry["integrity"], f"Published bytes conflict with candidate: {entry['name']}@{entry['version']}")
    return published


def wait_for_registry(read, ready, description, *, timeout=120, interval=5, pending_details=None):
    deadline = time.monotonic() + timeout
    announced = False
    while True:
        value = read()
        if ready(value):
            return value
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            pending = f" ({pending_details(value)})" if pending_details else ""
            raise ValueError(f"Timed out waiting for {description}{pending}; retry the same original candidate")
        if not announced:
            summary(f"Waiting up to {timeout // 60} minutes for {description}.")
            announced = True
        time.sleep(min(interval, remaining))


def check_channel(name, channel, selected):
    tags = request(f"{REGISTRY}/-/package/{quote(name, safe='')}/dist-tags", missing=True,
                   context=f"npm channel lookup for {name}") or {}
    current = tags.get(channel)
    if current:
        current_key = semver_sort_key(current)
        selected_key = semver_sort_key(selected)
        require(current_key is not None and selected_key is not None and current_key <= selected_key,
                "Refusing to move a newer/unknown npm channel backwards")
    return tags


def prepare(pre_release=False):
    revision = actions_context()
    source = source_metadata()
    version_is_pre = is_prerelease(source["version"])
    if pre_release:
        require(version_is_pre, f"Pre-release requires a x.y.z-rcN version in Cargo.toml, found {source['version']}; run scripts/finalize_release.py --pre-release or uncheck pre_release")
    else:
        require(not version_is_pre, f"Version {source['version']} is a pre-release candidate; check pre_release to publish to npm next and GitHub pre-release")
    repo = github("")
    require(repo["full_name"] == REPOSITORY, "Unexpected GitHub repository")
    require(not check_tag(source["tag"], revision), "This version already has a Git tag; reuse its original candidate")
    releases = github_list("releases")
    require(not any(release["tag_name"] == source["tag"] for release in releases), "This version already has a GitHub release/draft; reuse its original candidate_run_id instead of rebuilding")
    require(all(registry_version({"name": name, "version": source["version"]}) is None for name in PACKAGES.values()), "This version is already partially/publicly published; reuse the original candidate_run_id instead of rebuilding")
    if pre_release:
        base = base_version(source["version"])
        base_tag = f"v{base}"
        require(github(f"git/ref/tags/{quote(base_tag, safe='')}", missing=True) is None, f"Stable version {base} already has a Git tag; choose a new unused base version")
        require(not any(release["tag_name"] == base_tag for release in releases), f"Stable version {base} already has a GitHub release/draft; choose a new unused base version")
        require(all(registry_version({"name": name, "version": base}) is None for name in PACKAGES.values()), f"Stable version {base} is already published on npm; choose a new unused base version")
    output("version", source["version"])
    kind = "pre-release candidate (npm `next`, GitHub pre-release)" if pre_release else "stable release (npm `latest`)"
    summary(f"Preparing **{source['version']}** as a {kind} from Cargo.toml with matching pins and CHANGELOG. Build jobs receive no publishing credentials. Review the sealed candidate before selecting any publication operation.")


def preview(directory, run_id):
    candidate = validate(directory, run_id)
    meta = check_candidate(directory)
    find_release(directory, candidate)
    existing = check_registry_selection(meta, candidate["channel"])
    selected = ", ".join(meta[key]["name"] for key, public in existing.items() if public is not None) or "none"
    summary(f"**Preview verified:** version `{meta['version']}`, sealed channel `{candidate['channel']}`, candidate run `{candidate['run_id']}`. Matching public npm versions: {selected}.")


def check_registry_selection(meta, channel):
    existing = {key: public_package(meta[key]) for key in PACKAGES}
    for entry in PACKAGES.values():
        check_channel(entry, channel, meta["version"])
    return existing


def check_tag(tag, revision):
    ref = github(f"git/ref/tags/{quote(tag, safe='')}", missing=True)
    if ref:
        obj = ref["object"]
        for _ in range(5):
            if obj["type"] != "tag":
                break
            obj = github(f"git/tags/{obj['sha']}")["object"]
        require(obj["type"] == "commit" and obj["sha"] == revision, "Existing tag targets another commit; it will not be moved")
    return ref is not None


def check_recovery_source(original, current):
    require(all(re.fullmatch(r"[0-9a-f]{40}", value) for value in (original, current)), "Invalid recovery source revision")
    require(command(["git", "rev-parse", "HEAD"]).strip() == current, "Recovery checkout differs from the manual workflow revision")
    command(["git", "merge-base", "--is-ancestor", original, current])
    changed = command(["git", "diff", "--name-only", "-z", original, current, "--"], binary=True).decode().split("\0")
    changed = {name for name in changed if name}
    require(changed and changed <= RECOVERY_PATHS, "Recovery permits only allowlisted release-tooling/documentation changes; runtime, package, build, version and CHANGELOG changes require a new candidate")
    summary(f"**Candidate recovery:** original source `{original}`, workflow tools `{current}`. Only allowlisted release-tooling/documentation files changed; the original candidate bytes and source identity are retained.")


def find_prepare_child(parent_run):
    parent_id = parent_run["id"]
    revision = parent_run["head_sha"]
    title = f"Prepare Release [release-{parent_id}-prepare]"
    matches = []
    for page in range(1, 21):
        query = urlencode({"event": "workflow_dispatch", "branch": "main", "head_sha": revision, "per_page": 100, "page": page})
        runs = github(f"actions/workflows/release.yml/runs?{query}")["workflow_runs"]
        matches.extend(child for child in runs if child.get("display_title") == title)
        require(len(matches) <= 1, f"Multiple Prepare Release runs claim Release All {parent_id}; inspect before reusing")
        if len(runs) < 100:
            break
    else:
        raise ValueError("Candidate lookup exceeded its bound; provide the original Prepare Release Run ID")
    require(len(matches) == 1, f"Release All run {parent_id} did not prepare a candidate; provide the original Prepare Release Run ID or the Release All Run ID that prepared it")
    return matches[0]


def candidate_run(run_id):
    raw_id = str(run_id).strip()
    require(re.fullmatch(r"[1-9][0-9]{0,19}", raw_id), "candidate_run_id must be a numeric Release All or Prepare Release Run ID")
    run = github(f"actions/runs/{raw_id}")
    # Validate before asking download-artifact to read any files.
    require(str(run.get("id")) == raw_id, "Candidate API returned a different run")
    require(run["event"] == "workflow_dispatch", "Candidate must be a successful manual Prepare Release or Release All workflow run")
    require(run["head_branch"] == "main" and run["repository"]["full_name"] == REPOSITORY and run["head_repository"]["full_name"] == REPOSITORY, "Candidate must belong to this repository's main branch")
    require(re.fullmatch(r"[0-9a-f]{40}", run["head_sha"]), "Candidate has an invalid commit")
    resolved_from = None
    if run["path"] == ".github/workflows/release-all.yml":
        resolved_from = raw_id
        child = find_prepare_child(run)
        require(re.fullmatch(r"[1-9][0-9]{0,19}", str(child.get("id")))
                and child.get("head_sha") == run["head_sha"] and child.get("head_branch") == "main"
                and (child.get("repository") or {}).get("full_name") == REPOSITORY
                and (child.get("head_repository") or {}).get("full_name") == REPOSITORY,
                "Resolved Prepare Release child identity/source differs from its Release All run")
        run = child
    require(run["status"] == "completed" and run["conclusion"] == "success" and run["event"] == "workflow_dispatch" and run["path"] == ".github/workflows/release.yml", "Candidate must be a successful manual Prepare Release or Release All workflow run")
    require(re.fullmatch(r"[0-9a-f]{40}", run["head_sha"]), "Candidate has an invalid commit")
    if run["head_sha"] != os.environ["GITHUB_SHA"]:
        check_recovery_source(run["head_sha"], os.environ["GITHUB_SHA"])
    resolved_id = str(run["id"])
    inventory = github(f"actions/runs/{resolved_id}/artifacts?per_page=100")
    artifacts = inventory["artifacts"]
    require(len(artifacts) < 100 and inventory.get("total_count", len(artifacts)) == len(artifacts),
            "Candidate artifact inventory exceeds the complete listing")
    matches = [a for a in artifacts if a["name"] in ("release-candidate-bundle", "release-candidate") and not a["expired"]]
    require(len(matches) == 1, "Missing/expired verified release-candidate artifact; never rebuild during promotion")
    extra = {"resolved_from_run_id": resolved_from} if resolved_from else {}
    return {**run, "candidate_artifact": matches[0], **extra}


def validate(directory, run_id):
    actions_context()
    run = candidate_run(run_id)
    return validate_promotion(directory, run, REPOSITORY, run["head_sha"], str(run["id"]))


def github_list(path):
    items = []
    for page in range(1, 21):
        batch = github(f"{path}?per_page=100&page={page}")
        require(isinstance(batch, list), "Unexpected GitHub list response")
        items.extend(batch)
        if len(batch) < 100:
            return items
    raise ValueError("GitHub inventory exceeds the bounded release listing; nothing was changed")


RECEIPT_NAME = re.compile(r"npm-publish-receipt-([1-9]\d*)-([1-9]\d*)-(runtime)\.json")


def receipt_fields(candidate, key):
    entry = PACKAGES[key]
    return {"format": 1, "kind": "npm_publish_accepted", "repository": REPOSITORY,
            "candidate_run_id": candidate["run_id"], "revision": candidate["revision"],
            "version": candidate["version"], "channel": candidate["channel"],
            "package_name": entry, "tarball_sha256": candidate["assets"][f"{entry}-{candidate['version']}.tgz"]}


def read_receipt(asset, candidate, match):
    require(asset.get("size", 0) <= 16384, "Publication receipt is too large")
    data = command(["gh", "api", "-H", "Accept: application/octet-stream", f"repos/{REPOSITORY}/releases/assets/{asset['id']}"], binary=True)
    require(len(data) <= 16384 and (not asset.get("digest") or asset["digest"] == "sha256:" + hashlib.sha256(data).hexdigest()), "Publication receipt digest mismatch")
    receipt = json.loads(data)
    revision = receipt.get("publisher_revision") if isinstance(receipt, dict) else None
    require(isinstance(revision, str) and re.fullmatch(r"[0-9a-f]{40}", revision), "Invalid publication receipt")
    expected = {**receipt_fields(candidate, match[3]), "publisher_run_id": match[1], "publisher_run_attempt": match[2], "publisher_revision": receipt.get("publisher_revision")}
    require(receipt == expected, "Publication receipt does not match this sealed candidate")
    run = github(f"actions/runs/{match[1]}")
    require(str(run["id"]) == match[1] and run["event"] == "workflow_dispatch" and run["path"] == ".github/workflows/release-publish.yml" and run["head_branch"] == "main" and run["head_sha"] == receipt["publisher_revision"] and run["repository"]["full_name"] == REPOSITORY and run["head_repository"]["full_name"] == REPOSITORY and int(match[2]) <= run["run_attempt"], "Publication receipt does not belong to the publishing workflow")
    return match[3]


def verify_release_assets(directory, assets, candidate=None):
    local = {p.name: p for p in directory.iterdir()}
    require(len(assets) == len({a['name'] for a in assets}), "Existing Release has foreign/duplicate assets; nothing will be overwritten")
    accepted = set()
    for asset in assets:
        if asset["name"] not in local:
            match = RECEIPT_NAME.fullmatch(asset["name"])
            require(candidate is not None and match is not None, "Existing Release has foreign/duplicate assets; nothing will be overwritten")
            accepted.add(read_receipt(asset, candidate, match))
            continue
        expected = sha256(local[asset["name"]])
        if asset.get("digest"):
            require(asset["digest"] == "sha256:" + expected, "Existing Release asset differs from reviewed candidate")
        else:
            data = command(["gh", "api", "-H", "Accept: application/octet-stream", f"repos/{REPOSITORY}/releases/assets/{asset['id']}"], binary=True)
            require(hashlib.sha256(data).hexdigest() == expected, "Existing Release asset differs from reviewed candidate")
    return accepted


def upload_release_asset(release_id, path):
    token = os.environ.get("GH_TOKEN")
    require(token, "Missing automatic GitHub token")
    require(isinstance(release_id, int) and release_id > 0, "Invalid GitHub Release ID")
    asset = request(f"https://uploads.github.com/repos/{REPOSITORY}/releases/{release_id}/assets?name={quote(path.name, safe='')}", token=token, method="POST", payload=path.read_bytes(), context="GitHub release asset upload")
    require(asset.get("name") == path.name, "Uploaded asset identity mismatch")
    verify_release_assets(path.parent, [asset])


def find_release(directory, candidate):
    tag = "v" + candidate["version"]
    check_tag(tag, candidate["revision"])
    marker = f"<!-- AgentJobRelay candidate {candidate['run_id']} {candidate['revision']} {candidate['channel']} -->"
    body = (directory / "release-notes.md").read_text() + "\n" + marker
    # The by-tag endpoint omits drafts. Enumerate authenticated drafts as well,
    # and upload to an exact ID rather than gh's potentially ambiguous tag lookup.
    matches = [r for r in github_list("releases") if r["tag_name"] == tag]
    inventories = {}
    accepted = {}
    for release in matches:
        require(release["body"] == body and release["target_commitish"] == candidate["revision"] and release["prerelease"] == (candidate["channel"] == "next"), "Existing Release is foreign/modified; preserve it and stop")
        inventories[release["id"]] = github_list(f"releases/{release['id']}/assets")
        accepted[release["id"]] = verify_release_assets(directory, inventories[release["id"]], candidate)
    published = [r for r in matches if not r["draft"]]
    populated = [r for r in matches if inventories[r["id"]]]
    require(len(published) <= 1 and len(populated) <= 1, "Multiple populated/published Releases claim this candidate; preserve them and stop")
    if matches:
        release = (published or populated or sorted(matches, key=lambda r: r["id"]))[0]
        for duplicate in matches:
            if duplicate["id"] != release["id"]:
                require(duplicate["draft"] and not inventories[duplicate["id"]], "Conflicting duplicate Release; preserve it and stop")
                summary(f"Preserving matching empty duplicate draft `{duplicate['id']}`; using Release `{release['id']}` without deleting or replacing anything.")
        return {**release, "_assets": inventories[release["id"]], "_accepted_npm_packages": accepted[release["id"]]}
    return None


def draft_release(directory, candidate):
    release = find_release(directory, candidate)
    if release is None:
        marker = f"<!-- AgentJobRelay candidate {candidate['run_id']} {candidate['revision']} {candidate['channel']} -->"
        body = (directory / "release-notes.md").read_text() + "\n" + marker
        release = github("releases", method="POST", payload={"tag_name": "v" + candidate["version"], "target_commitish": candidate["revision"], "name": f"AgentJobRelay {candidate['version']}", "body": body, "draft": True, "prerelease": candidate["channel"] == "next"})
        require(release["body"] == body and release["target_commitish"] == candidate["revision"] and release["prerelease"] == (candidate["channel"] == "next"), "Existing Release is foreign/modified; preserve it and stop")
    assets = release.get("_assets", [])
    local = {p.name: p for p in directory.iterdir()}
    missing = sorted(set(local) - {a["name"] for a in assets})
    require(release["draft"] or not missing, "Published Release has missing assets; preserve it and stop")
    for name in missing:
        upload_release_asset(release["id"], local[name])
    return release


def publish_package(entry, tarball, channel, env):
    package = f"{entry['name']}@{entry['version']}"
    summary(f"Candidate tarball for `{package}` on `{channel}`. SHA-256 `{sha256(tarball)}`.")
    try:
        result = json.loads(command(
            ["npm", "publish", tarball.resolve(), "--ignore-scripts", "--access=public",
             f"--tag={channel}", "--json", f"--registry={REGISTRY}"],
            env=env, cwd=Path(env["npm_config_userconfig"]).parent,
        ))
        require(isinstance(result, dict), "Unexpected npm publish response")
        published = result.get(entry["name"], result)
        require(isinstance(published, dict) and published.get("name") == entry["name"]
                and published.get("version") == entry["version"]
                and published.get("integrity") == entry["integrity"],
                "npm CLI tarball manifest or integrity differs from the sealed candidate")
    except (ValueError, CommandError, subprocess.TimeoutExpired) as error:
        reason = "npm command timed out" if isinstance(error, subprocess.TimeoutExpired) else str(error)
        raise ValueError(f"npm publication for {package} could not be verified ({reason}). "
                         "Check Trusted Publisher settings and the public version before retrying this original candidate.") from None
    summary(f"npm accepted `{package}` on `{channel}`. GitHub finalization will verify public bytes and channel.")


def publish_npm(directory, run_id):
    candidate = validate(directory, run_id)
    meta = check_candidate(directory)
    existing = check_registry_selection(meta, candidate["channel"])
    release = find_release(directory, candidate)
    if release and not release["draft"]:
        summary("GitHub Release is already public. Continue with read-only npm verification.")
        return
    accepted = release.get("_accepted_npm_packages", set()) if release else set()
    pending = [key for key in PACKAGES if existing[key] is None and key not in accepted]
    if not pending:
        summary("The runtime is public or has a legacy upload receipt. Finalize requires matching public bytes and channel.")
        return

    with npm_environment("publish") as env:
        for key in pending:
            publish_package(meta[key], directory / meta[key]["tarball"], candidate["channel"], env)


def verify_public_bytes(directory, meta, *, channel=None):
    """Verify the runtime tarball with bounded read-only requests."""
    entry = meta["runtime"]
    published = public_package(entry)
    require(published is not None, "The npm runtime must be public before verification; inspect the original npm publication")
    tarball_url = published["dist"]["tarball"]
    require(tarball_url.startswith(REGISTRY + "/"), "Unexpected registry tarball origin")
    description = f"public npm tarball for {entry['name']}@{entry['version']}"
    data = wait_for_registry(lambda: request(tarball_url, binary=True, missing=True, context=description),
                             lambda content: content is not None, description)
    require(hashlib.sha256(data).hexdigest() == sha256(directory / entry["tarball"]), "Public tarball bytes differ from candidate")

    if channel is not None:
        require(check_channel(entry["name"], channel, entry["version"]).get(channel) == entry["version"],
                "Public channel has not selected the sealed version; do not move tags automatically")


def verify_public(directory, *, source_root=None, channel=None):
    meta = check_candidate(directory) if source_root is None else check_candidate(directory, source_root)
    verify_public_bytes(directory, meta, channel=channel)

    def install():
        # npm's install metadata can lag the version/dist-tag endpoints. Retry
        # only missing versions, with no cached metadata or partial installation.
        with npm_environment("public") as env, tempfile.TemporaryDirectory(prefix="release-public-", dir=REPO / ".tmp") as temp:
            root = Path(temp)
            # No publishing credentials or real application state reach the install.
            env.update(HOME=temp, XDG_STATE_HOME=str(root / "state"), XDG_CONFIG_HOME=str(root / "config"), XDG_CACHE_HOME=str(root / "cache"), AJR_STATE_DIR=str(root / "state"), CODEX_HOME=str(root / "codex"))
            try:
                command(["npm", "install", "--prefix", root, "--prefer-online", "--ignore-scripts", "--no-audit", "--no-fund", f"--registry={REGISTRY}", *[f"{name}@{meta['version']}" for name in PACKAGES.values()]], env=env, cwd=root)
            except CommandError as error:
                if error.npm_code != "ETARGET":
                    raise
                return False
            modules = root / "node_modules"
            require(command(["node", modules / PACKAGES["runtime"] / "cli.mjs", "--version"], env=env, cwd=root).strip() == f"agent-job-relay {meta['version']}", "Public native runtime version mismatch")
            return True

    wait_for_registry(install, bool, "clean npm installation (ETARGET); rerun Check Release only")
    summary("Public npm tarball matches the candidate. Clean registry installation and native --version passed. Candidate host-loader checks remain distinct from real-provider/ChatGPT UI acceptance.")


def finalize(directory, run_id):
    candidate = validate(directory, run_id)
    meta = check_candidate(directory)
    wait_for_public_versions(meta, candidate["channel"])
    verify_public_bytes(directory, meta, channel=candidate["channel"])
    release = draft_release(directory, candidate)
    if release["draft"]:
        github(f"releases/{release['id']}", method="PATCH", payload={"draft": False, "make_latest": "true" if candidate["channel"] == "latest" else "false"})
    require(check_tag("v" + candidate["version"], candidate["revision"]), "Finalized Release tag is missing")
    summary(f"**Release complete:** https://github.com/{REPOSITORY}/releases/tag/v{candidate['version']} — npm channel `{candidate['channel']}`, candidate run `{candidate['run_id']}`. Existing matching uploads were retained.")


def wait_for_public_versions(meta, channel, *, guidance=""):
    def pending():
        missing = []
        for key in PACKAGES:
            entry = meta[key]
            name, version = entry["name"], entry["version"]
            if public_package(entry) is None:
                missing.append(f"{name}@{version} metadata unavailable")
            if check_channel(name, channel, version).get(channel) != version:
                missing.append(f"{name} channel {channel} has not selected {version}")
        return missing

    wait_for_registry(pending, lambda missing: not missing,
                      f"the published npm runtime on its sealed channel{guidance}",
                      timeout=REGISTRY_METADATA_TIMEOUT, pending_details=", ".join)


def check_publication(directory, run_id):
    candidate = validate(directory, run_id)
    meta = check_candidate(directory)

    wait_for_public_versions(meta, candidate["channel"], guidance="; rerun Check Release only")
    verify_public(directory, channel=candidate["channel"])
    release = find_release(directory, candidate)
    require(release is not None and not release["draft"], "GitHub Release is not public; select Finalize in Publish Release with the same candidate")
    require({p.name for p in directory.iterdir()} <= {a["name"] for a in release["_assets"]}, "Public GitHub Release lacks candidate assets; preserve it and inspect")
    require(check_tag("v" + candidate["version"], candidate["revision"]), "Public GitHub Release tag is missing")
    summary(f"**Public verification passed:** npm bytes, channel, clean installation and GitHub Release match candidate `{candidate['run_id']}`. This read-only check changed no package, tag, receipt or Release.")


def verify_workflow(operation, run_id):
    allowed = {
        "prepare": ("release.yml",), "seal": ("release.yml",),
        "run": ("release-publish.yml", "release-check.yml"),
        "preview": ("release-publish.yml",), "publish": ("release-publish.yml",),
        "finalize": ("release-publish.yml",), "check": ("release-check.yml",),
    }
    revision = actions_context()
    require(os.environ.get("GITHUB_WORKFLOW_REF") in {
        f"{REPOSITORY}/.github/workflows/{file}@refs/heads/main" for file in allowed[operation]
    }, "Release operation is outside its selected workflow")
    require(command(["git", "rev-parse", "HEAD"]).strip() == revision, "Checkout differs from the manual release revision")
    if operation in ("publish", "finalize", "preview"):
        inputs = dispatch_inputs()
        require(inputs.get("operation", "preview") == operation, "Release operation differs from the manual dispatch selection")
        require(inputs.get("candidate_run_id") == run_id, "The candidate differs from the manual dispatch selection")
    if operation == "check":
        require(dispatch_inputs().get("candidate_run_id") == run_id, "The candidate differs from the manual dispatch selection")
    return revision


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("operation", choices=["source", "prepare", "run", "seal", "preview", "publish", "finalize", "check"])
    parser.add_argument("--release", type=Path, default=REPO / ".tmp/release-candidate")
    parser.add_argument("--candidate-run-id", default="")
    parser.add_argument("--pre-release", action="store_true", help="Prepare/seal a pre-release candidate (npm next channel and GitHub pre-release)")
    parser.add_argument("--allow-unreleased", action="store_true", help="Allow development notes for source validation only")
    args = parser.parse_args()
    try:
        require(not args.allow_unreleased or args.operation == "source", "--allow-unreleased is only supported for source validation")
        if args.operation == "source":
            meta = source_metadata(allow_unreleased=args.allow_unreleased)
            print(json.dumps(meta))
            return
        revision = verify_workflow(args.operation, args.candidate_run_id)
        pre_release = args.pre_release or os.environ.get("PRE_RELEASE") == "true"
        if args.operation == "prepare":
            prepare(pre_release=pre_release)
        elif args.operation == "seal":
            prepare(pre_release=pre_release)  # Recheck unused-version evidence after the builds and installed-package checks.
            channel = "next" if pre_release else "latest"
            candidate = seal_candidate(args.release, channel, REPOSITORY, revision, os.environ["GITHUB_RUN_ID"])
            summary(f"**Verified candidate:** version `{candidate['version']}`, channel `{candidate['channel']}`, original Run ID **{candidate['run_id']}**. Review the notes and select Preview in Publish Release.")
            summary((args.release / "release-notes.md").read_text())
        elif args.operation == "run":
            run = candidate_run(args.candidate_run_id)
            artifact = run["candidate_artifact"]
            require(type(artifact.get("id")) is int and artifact["id"] > 0, "Invalid candidate artifact ID")
            if run.get("resolved_from_run_id"):
                summary(f"Resolved Release All run **{run['resolved_from_run_id']}** to original Prepare Release candidate **{run['id']}**.")
            output("run_id", run["id"])
            output("artifact_id", artifact["id"])
            output("bundle", str(artifact["name"] == "release-candidate-bundle").lower())
            output("revision", run["head_sha"])
        else:
            operations = {"preview": preview, "publish": publish_npm,
                          "finalize": finalize, "check": check_publication}
            operations[args.operation](args.release.resolve(), args.candidate_run_id)
    except (ValueError, RuntimeError, KeyError, OSError) as error:
        parser.exit(1, f"Release stopped: {error}\n")


if __name__ == "__main__":
    main()
