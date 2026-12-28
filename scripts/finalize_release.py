#!/usr/bin/env python3
"""Synchronize release versions, run local gates, then finalize CHANGELOG; never publish."""
import argparse
from datetime import datetime, timedelta, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
from release_actions import REPOSITORY, registry_version, registry_versions
from release_metadata import (PACKAGES, REPO, base_version, finalized_changelog, is_prerelease,
                              release_version_updates, require, source_metadata, validate_version, version)


def capture(argv, root):
    result = subprocess.run(argv, cwd=root, capture_output=True, timeout=60)
    require(result.returncode == 0, f"{argv[0]} read failed; check Git/GitHub authentication and repository access")
    require(len(result.stdout) <= 8 * 1024 * 1024, "Release inventory exceeded its bound")
    return result.stdout


def github(path, root):
    return json.loads(capture(["gh", "api", "--hostname", "github.com", f"repos/{REPOSITORY}{path}"], root))


def check_available(selected, root):
    tag = f"v{selected}"
    require(not capture(["git", "tag", "--list", tag], root).strip(), "Version already has a local tag; reuse its original candidate")
    repo = github("", root)
    require(repo["full_name"] == REPOSITORY and repo.get("permissions", {}).get("push"), "Maintainer GitHub access is required to inspect release drafts and receipts")
    refs = github(f"/git/matching-refs/tags/{tag}", root)
    require(isinstance(refs, list), "Unexpected GitHub tag inventory")
    require(not any(ref["ref"] == f"refs/tags/{tag}" for ref in refs), "Version already has a remote tag; reuse its original candidate")
    for page in range(1, 21):
        releases = github(f"/releases?per_page=100&page={page}", root)
        require(isinstance(releases, list), "Unexpected GitHub release inventory")
        require(not any(release["tag_name"] == tag for release in releases), "Version already has a GitHub release/draft or publication receipts; reuse its original candidate")
        if len(releases) < 100:
            break
    else:
        raise ValueError("GitHub release inventory exceeded its bound")
    for name in PACKAGES.values():
        require(registry_version({"name": name, "version": selected}) is None, f"{name}@{selected} is already published; reuse its original candidate")


def next_prerelease_version(base, root):
    validate_version(base)
    require(not is_prerelease(base), f"Pass a base x.y.z version with --pre-release (for example, --version {base_version(base)} --pre-release); the rc number is incremented automatically")
    stable_tag = f"v{base}"
    rc_tag_pattern = re.compile(rf"^v{re.escape(base)}-rc([1-9][0-9]*)$")
    rc_version_pattern = re.compile(rf"^{re.escape(base)}-rc([1-9][0-9]*)$")
    found = []

    require(not capture(["git", "tag", "--list", stable_tag], root).strip(), f"Stable version {base} already has a local tag; pass --version <next-x.y.z> --pre-release")
    for line in capture(["git", "tag", "--list", f"{stable_tag}-rc*"], root).decode("utf-8", errors="replace").splitlines():
        match = rc_tag_pattern.fullmatch(line.strip())
        if match:
            found.append(int(match[1]))

    repo = github("", root)
    require(repo["full_name"] == REPOSITORY and repo.get("permissions", {}).get("push"), "Maintainer GitHub access is required to inspect release drafts and receipts")

    refs = github(f"/git/matching-refs/tags/{stable_tag}", root)
    require(isinstance(refs, list), "Unexpected GitHub tag inventory")
    for ref in refs:
        name = ref.get("ref", "")
        require(name != f"refs/tags/{stable_tag}", f"Stable version {base} already has a remote tag; pass --version <next-x.y.z> --pre-release")
        if name.startswith("refs/tags/"):
            match = rc_tag_pattern.fullmatch(name.removeprefix("refs/tags/"))
            if match:
                found.append(int(match[1]))

    for page in range(1, 21):
        releases = github(f"/releases?per_page=100&page={page}", root)
        require(isinstance(releases, list), "Unexpected GitHub release inventory")
        for release in releases:
            tag_name = release.get("tag_name", "")
            require(tag_name != stable_tag, f"Stable version {base} already has a GitHub release/draft; pass --version <next-x.y.z> --pre-release")
            match = rc_tag_pattern.fullmatch(tag_name)
            if match:
                found.append(int(match[1]))
        if len(releases) < 100:
            break
    else:
        raise ValueError("GitHub release inventory exceeded its bound")

    for name in PACKAGES.values():
        versions = registry_versions(name)
        require(base not in versions, f"{name}@{base} is already published on npm; pass --version <next-x.y.z> --pre-release")
        for published in versions:
            match = rc_version_pattern.fullmatch(published)
            if match:
                found.append(int(match[1]))

    return f"{base}-rc{max(found, default=0) + 1}"


def source_snapshot(root):
    require(Path(os.fsdecode(capture(["git", "rev-parse", "--show-toplevel"], root)).strip()).resolve() == root, "Run release preparation from its own Git checkout")
    names = capture(["git", "ls-files", "--cached", "--others", "--exclude-standard", "-z"], root)
    digest = hashlib.sha256()
    digest.update(capture(["git", "rev-parse", "HEAD"], root))
    for name in sorted(set(names.split(b"\0")) - {b""}):
        path = root / os.fsdecode(name)
        digest.update(name + b"\0")
        if not path.exists() and not path.is_symlink():
            digest.update(b"deleted\0")
            continue
        mode = path.lstat().st_mode
        require(stat.S_ISREG(mode), "Release sources must be regular files; symlinks and nested repositories are unsupported")
        content = path.read_bytes()
        digest.update(str(mode).encode() + b"\0" + hashlib.sha256(content).digest())
    return digest.digest()


def run_checks(root):
    npm = "npm.cmd" if os.name == "nt" else "npm"
    commands = [
        [npm, "ci", "--prefix", "web", "--ignore-scripts", "--no-audit", "--no-fund"],
        [npm, "test", "--prefix", "web"],
        [npm, "run", "build", "--prefix", "web"],
        [sys.executable, "-B", "-m", "unittest", "discover", "-s", "scripts", "-p", "test_release.py", "-v"],
        ["node", "--test", "scripts/test_online_update.mjs", "scripts/test_online_uninstall.mjs"],
        ["cargo", "fmt", "--check"],
        ["cargo", "clippy", "--all-targets", "--locked", "--", "-D", "warnings"],
        ["cargo", "test", "--all-targets", "--locked"],
        ["cargo", "build", "--release", "--locked"],
    ]
    for argv in commands:
        print("Checking: " + " ".join(argv), flush=True)
        subprocess.run(argv, cwd=root, check=True)


def replace_files(root, changes):
    """Stage all replacements first; preserve modes and refuse stale file contents.

    Each replacement is atomic, not the group. An interrupted version update can
    be completed by rerunning with the same explicit --version.
    """
    temporary = root / ".tmp"
    temporary.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="finalize-release-", dir=temporary) as directory:
        replacements = []
        for index, (relative, (original, updated)) in enumerate(changes.items()):
            path = root / relative
            require(path.is_file() and not path.is_symlink() and path.read_bytes() == original, f"Source changed before writing {relative}; rerun preparation")
            staged = Path(directory) / str(index)
            staged.write_bytes(updated)
            staged.chmod(stat.S_IMODE(path.stat().st_mode))
            replacements.append((staged, path, original))
        for staged, path, original in replacements:
            require(not path.is_symlink() and path.read_bytes() == original, f"Source changed before writing {path.relative_to(root)}; rerun preparation")
            os.replace(staged, path)


def finalize(root=REPO, release_date=None, selected_version=None, pre_release=False):
    root = root.resolve()
    require(sys.platform in ("linux", "win32"), "Formal release gates require Linux or Windows native support")
    path = root / "CHANGELOG.md"
    require(path.is_file() and not path.is_symlink(), "CHANGELOG.md must be a regular file")
    snapshot = source_snapshot(root)
    original = path.read_bytes()
    base = None
    if pre_release:
        if selected_version is not None:
            validate_version(selected_version)
            require(not is_prerelease(selected_version), f"Pass a base x.y.z version with --pre-release (for example, --version {base_version(selected_version)} --pre-release); the rc number is incremented automatically")
            base = selected_version
        else:
            base = base_version(version(root))
        selected = next_prerelease_version(base, root)
        sync_version = True
    elif selected_version is not None:
        selected = validate_version(selected_version)
        sync_version = True
    else:
        selected = source_metadata(root, allow_unreleased=True)["version"]
        sync_version = False
    # Pin one preparation date across the checks, independently of machine TZ.
    release_date = release_date or datetime.now(timezone(timedelta(hours=8))).date().isoformat()
    updated = finalized_changelog(original.decode("utf-8"), selected, release_date).encode("utf-8")
    changes = release_version_updates(selected, root) if sync_version else {}
    check_available(selected, root)
    if changes:
        require(source_snapshot(root) == snapshot and path.read_bytes() == original, "Source changed during version inventory; rerun preparation")
        replace_files(root, changes)
        snapshot = source_snapshot(root)
        print(f"Synchronized release metadata to {selected}. Version edits remain for review if a gate fails; CHANGELOG is finalized only after all gates pass.", flush=True)
    run_checks(root)
    # Recheck publication and the exact tested sources immediately before writing.
    if pre_release:
        require(next_prerelease_version(base, root) == selected, f"Pre-release inventory changed during checks; rerun preparation to advance past {selected}")
    check_available(selected, root)
    require(source_snapshot(root) == snapshot and path.read_bytes() == original, "Source changed during release checks; rerun preparation before finalizing notes")
    source_metadata(root, contents={"CHANGELOG.md": updated})
    if updated != original:
        replace_files(root, {"CHANGELOG.md": (original, updated)})
    source_metadata(root)
    next_hint = " Select pre_release in Release All." if is_prerelease(selected) else ""
    print(f"Release {selected} checks passed; CHANGELOG.md is finalized. Review and commit before manual Actions preparation.{next_hint} No push or publication performed.", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", help="Set x.y.z (or x.y.z-rcN; with --pre-release, supply base x.y.z) in Cargo/npm/plugin metadata and runtime pins before checks; default: current Cargo version")
    parser.add_argument("--pre-release", action="store_true", help="Prepare the next release candidate (x.y.z-rcN), automatically incrementing rc based on existing tags, GitHub releases, and npm versions")
    parser.add_argument("--date", help="Preparation date YYYY-MM-DD; default: today in Asia/Shanghai")
    args = parser.parse_args()
    try:
        finalize(release_date=args.date, selected_version=args.version, pre_release=args.pre_release)
    except (ValueError, RuntimeError, KeyError, OSError, subprocess.CalledProcessError, subprocess.TimeoutExpired) as error:
        parser.exit(1, f"Release preparation stopped: {error}\n")


if __name__ == "__main__":
    main()
