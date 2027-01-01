#!/usr/bin/env python3
"""Version, changelog and immutable candidate checks shared by release tooling."""
import base64
from datetime import date
import hashlib
import json
import re
import tarfile
import tomllib
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
PACKAGES = {"runtime": "agent-job-relay-runtime"}
PACKAGE_PATHS = {"runtime": "packages/runtime"}
PLUGIN_MANIFESTS = ("plugins/chatgpt/plugin.json", "plugins/chatgpt/.codex-plugin/plugin.json", "plugins/agent-job-relay/plugin.json")
RUNTIME_LAUNCHERS = ("plugins/chatgpt/.mcp.json", "plugins/chatgpt/mcp.json", "plugins/chatgpt/relay", "plugins/chatgpt/relay.cmd")


def require(condition, message):
    if not condition:
        raise ValueError(message)


VERSION_RE = re.compile(r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:-rc([1-9][0-9]*))?$")
STABLE_VERSION_RE = re.compile(r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$")
SEMVER_RE = re.compile(r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?$")


def version(root=REPO):
    value = tomllib.loads((root / "Cargo.toml").read_text())["package"]["version"]
    return validate_version(value)


def validate_version(value):
    require(isinstance(value, str) and VERSION_RE.fullmatch(value) is not None, "Release version must be numeric x.y.z or pre-release x.y.z-rcN")
    return value


def parse_version(value):
    validate_version(value)
    major, minor, patch, rc = VERSION_RE.fullmatch(value).groups()
    return int(major), int(minor), int(patch), int(rc) if rc is not None else None


def core_version(value):
    major, minor, patch, _ = parse_version(value)
    return major, minor, patch


def base_version(value):
    major, minor, patch, _ = parse_version(value)
    return f"{major}.{minor}.{patch}"


def is_prerelease(value):
    return parse_version(value)[3] is not None


def semver_sort_key(value):
    if not isinstance(value, str):
        return None
    match = SEMVER_RE.fullmatch(value)
    if match is None:
        return None
    core = (int(match[1]), int(match[2]), int(match[3]))
    prerelease = match[4]
    if prerelease is None:
        return (core, 1, ())
    parts = []
    for identifier in prerelease.split("."):
        if not identifier:
            return None
        if identifier.isdigit():
            if len(identifier) > 1 and identifier.startswith("0"):
                return None
            parts.append((0, int(identifier), "", 0))
        else:
            alpha_num = re.fullmatch(r"([A-Za-z-]+)([1-9][0-9]*)", identifier)
            if alpha_num is not None:
                parts.append((1, 0, alpha_num[1], int(alpha_num[2])))
            else:
                parts.append((1, 0, identifier, -1))
    return (core, 0, tuple(parts))


def validate_notes(body):
    require(any(line.strip() and not line.startswith("#") and line.strip() != "---" for line in body.splitlines()), "Release notes must not be empty")
    require(not re.search(r"\b(?:TODO|TBD)\b", body), "Finish CHANGELOG placeholders before release")


def candidate_blocks(body, version):
    """Return the baseline and each delta with category headings at the same level."""
    parts = re.split(r"^---[ \t]*\r?\n(?:[ \t]*\r?\n)*### rc([1-9][0-9]*)[ \t]*\r?$", body, flags=re.M)
    blocks = [parts[0].strip()]
    previous = 1
    for number, delta in zip(parts[1::2], parts[2::2]):
        require(int(number) > previous, "Candidate deltas must be in increasing RC order")
        previous = int(number)
        blocks.append(re.sub(r"^#### ", "### ", delta.strip(), flags=re.M))
    require(len(blocks) == 1 or previous == parse_version(version)[3], "Last RC delta must match the release heading")
    for block in blocks:
        require(not re.search(r"^### rc[0-9]", block, re.M), "Separate RC deltas with --- and a ### rcN heading")
        validate_notes(block)
    return blocks


def stable_notes(blocks):
    """Fold candidate deltas into their original categories for the stable release."""
    sections = {}
    for block in blocks:
        parts = re.split(r"^(### [^\n]+)$", block, flags=re.M)
        if parts[0].strip():
            sections.setdefault("", []).append(parts[0].strip())
        for title, body in zip(parts[1::2], parts[2::2]):
            sections.setdefault(title, []).append(body.strip())
    return "\n\n".join((title + "\n\n" + "\n".join(entries)).strip() for title, entries in sections.items())


def changelog_notes(text, selected, *, allow_unreleased=False):
    # Support current `## x.y.z (YYYY-MM-DD)` / `## x.y.z-rcN (YYYY-MM-DD)` and legacy bracketed headings.
    headers = list(re.finditer(r"^## (?:\[)?(\d+\.\d+\.\d+(?:-rc[1-9]\d*)?)(?:\])?(?=\s|$)[^\n]*$", text, re.M))
    matches = [h for h in headers if h[1] == selected]
    if not matches and allow_unreleased:
        matches = list(re.finditer(r"^## \[Unreleased\][ \t]*$", text, re.M))
    require(len(matches) == 1, f"CHANGELOG.md must contain exactly one section for {selected}")
    if not allow_unreleased:
        for pending in re.finditer(r"^## \[Unreleased\][ \t]*$", text, re.M):
            following = re.search(r"^## ", text[pending.end():], re.M)
            pending_end = pending.end() + following.start() if following else len(text)
            require(not text[pending.end():pending_end].strip(), "Finalize Unreleased changes into the selected version before release")
    heading = matches[0]
    next_heading = re.search(r"^## ", text[heading.end():], re.M)
    end = heading.end() + next_heading.start() if next_heading else len(text)
    body = text[heading.end():end].strip()
    if not allow_unreleased and is_prerelease(selected):
        prefix = base_version(selected) + "-rc"
        require(sum(h[1].startswith(prefix) for h in headers) == 1,
                "Use one CHANGELOG heading per release candidate series")
        candidate_blocks(body, selected)
    else:
        validate_notes(body)
    return body + "\n"


def finalized_changelog(text, selected, release_date):
    validate_version(selected)
    require(re.fullmatch(r"\d{4}-\d{2}-\d{2}", release_date) and date.fromisoformat(release_date).isoformat() == release_date, "Release date must be YYYY-MM-DD")
    headings = list(re.finditer(r"^## [^\r\n]*", text, re.M))
    pending = [h for h in headings if h[0].strip() == "## [Unreleased]"]
    require(len(pending) == 1 and pending[0] == headings[0], "CHANGELOG.md must start with exactly one Unreleased section")
    heading = pending[0]
    end = headings[1].start() if len(headings) > 1 else len(text)
    existing = [h for h in headings if re.match(rf"^## \[?{re.escape(selected)}\]?(?=\s|$)", h[0])]
    if existing:
        require(len(existing) == 1 and not text[heading.end():end].strip(), "Refusing to merge Unreleased changes into an existing version")
        match = re.fullmatch(rf"## {re.escape(selected)} \((\d{{4}}-\d{{2}}-\d{{2}})\)", existing[0][0])
        require(match is not None, "Existing release heading must use `## <version> (YYYY-MM-DD)` format")
        date.fromisoformat(match[1])
        changelog_notes(text, selected)
        return text
    newline = "\r\n" if text[heading.end():].startswith("\r\n") else "\n"
    title = f"## {selected} ({release_date})"
    prefix = text[:heading.end()] + newline * 2 + title
    base = base_version(selected)
    candidates = [i for i, h in enumerate(headings) if re.match(rf"^## {re.escape(base)}-rc[1-9][0-9]*(?=\s|$)", h[0])]
    if candidates:
        require(len(candidates) == 1, "Expected one current section for this RC series")
        index = candidates[0]
        current = headings[index]
        previous = current[0].split()[1]
        stop = headings[index + 1].start() if index + 1 < len(headings) else len(text)
        body = text[current.end():stop].strip().replace("\r\n", "\n")
        blocks = candidate_blocks(body, previous)
        changes = text[heading.end():end].strip().replace("\r\n", "\n")
        rc = parse_version(selected)[3]
        if changes or rc is not None:
            validate_notes(changes)
            require(not re.search(r"^### rc[0-9]", changes, re.M), "Unreleased must not contain RC headings")
        if rc is not None:
            require(rc > parse_version(previous)[3], "New RC must be later than the current candidate")
            delta = re.sub(r"^### ", "#### ", changes, flags=re.M)
            body += f"\n\n---\n\n### rc{rc}\n\n{delta}"
        else:
            if changes:
                blocks.append(changes)
            body = stable_notes(blocks)
        result = prefix + newline * 2 + body.replace("\n", newline) + newline
        # A patch release on another series may have landed between candidates.
        history = text[end:current.start()] + text[stop:]
        if history:
            result += newline + history
    else:
        result = prefix + text[heading.end():]
    changelog_notes(result, selected)
    return result


def source_metadata(root=REPO, *, allow_unreleased=False, contents=None):
    # Preparation validates a complete proposed edit before touching any file.
    def read(relative):
        if contents is not None and relative in contents:
            return contents[relative].decode("utf-8")
        return (root / relative).read_text(encoding="utf-8")

    selected = validate_version(tomllib.loads(read("Cargo.toml"))["package"]["version"])
    lock = tomllib.loads(read("Cargo.lock"))
    require([p["version"] for p in lock["package"] if p["name"] == "agent-job-relay"] == [selected], "Cargo.lock version differs from Cargo.toml")
    for key, name in PACKAGES.items():
        package = json.loads(read(f"{PACKAGE_PATHS[key]}/package.json"))
        require(package["name"] == name and package["version"] == selected, f"{PACKAGE_PATHS[key]}/package.json name/version mismatch")
        require(not package.get("private") and not package.get("scripts"), f"{name} must be public without lifecycle scripts")
        require(package["publishConfig"]["registry"] == "https://registry.npmjs.org" and package["publishConfig"]["access"] == "public", "Unexpected npm publication destination")
        require(package["repository"]["url"] == "git+https://github.com/MorningFrog/agent-job-relay.git", "npm provenance repository mismatch")
    for relative in PLUGIN_MANIFESTS:
        require(json.loads(read(relative))["version"] == selected, f"{relative} version mismatch")
    pin = f"agent-job-relay-runtime@{selected}"
    for relative in RUNTIME_LAUNCHERS:
        pins = re.findall(r"agent-job-relay-runtime@[^\s\"']+", read(relative))
        require(pins and all(p == pin for p in pins), f"{relative} runtime pin mismatch")
    require(json.loads(read("plugins/chatgpt/.mcp.json"))["mcpServers"] == json.loads(read("plugins/chatgpt/mcp.json"))["mcpServers"], "MCP declarations differ")
    return {"version": selected, "tag": f"v{selected}", "notes": changelog_notes(read("CHANGELOG.md"), selected, allow_unreleased=allow_unreleased)}


def release_version_updates(selected, root=REPO, *, changelog=None):
    """Plan only release metadata edits; do not resolve or upgrade dependencies."""
    validate_version(selected)
    originals, updated = {}, {}

    def read(relative):
        path = root / relative
        require(path.is_file() and not path.is_symlink(), f"{relative} must be a regular file")
        originals[relative] = path.read_bytes()
        return originals[relative].decode("utf-8")

    def save(relative, text):
        updated[relative] = text.encode("utf-8")

    def toml_version(block):
        pattern = r"(?m)^([ \t]*version[ \t]*=[ \t]*)([\"'])([^\"'\r\n]*)(\2)"
        result, count = re.subn(pattern, lambda m: m[1] + m[2] + selected + m[4], block)
        require(count == 1, "Expected exactly one package version assignment")
        return result

    text = read("Cargo.toml")
    require(tomllib.loads(text)["package"]["name"] == "agent-job-relay", "Unexpected Cargo package")
    text, count = re.subn(r"(?ms)^\[package\][ \t]*\r?\n.*?(?=^\[|\Z)", lambda m: toml_version(m[0]), text)
    require(count == 1, "Expected one Cargo package table")
    save("Cargo.toml", text)

    text = read("Cargo.lock")
    matches = []
    for match in re.finditer(r"(?ms)^\[\[package\]\][ \t]*\r?\n.*?(?=^\[|\Z)", text):
        if tomllib.loads(match[0])["package"][0]["name"] == "agent-job-relay":
            matches.append(match)
    require(len(matches) == 1, "Expected exactly one agent-job-relay lockfile entry")
    match = matches[0]
    save("Cargo.lock", text[:match.start()] + toml_version(match[0]) + text[match.end():])

    manifests = [f"{relative}/package.json" for relative in PACKAGE_PATHS.values()] + list(PLUGIN_MANIFESTS)
    for relative in manifests:
        text = read(relative)
        doc = json.loads(text)
        changed = doc.get("version") != selected
        require("version" in doc, f"Missing version in {relative}")
        doc["version"] = selected
        newline = "\r\n" if "\r\n" in text else "\n"
        save(relative, (json.dumps(doc, indent=2, ensure_ascii=False) + "\n").replace("\n", newline) if changed else text)

    for relative in RUNTIME_LAUNCHERS:
        text, count = re.subn(r"agent-job-relay-runtime@[^\s\"']+", f"agent-job-relay-runtime@{selected}", read(relative))
        require(count > 0, f"Missing runtime pin in {relative}")
        save(relative, text)
    # Validate names, publication destinations and matching launchers as well as pins.
    proposed = updated if changelog is None else {**updated, "CHANGELOG.md": changelog}
    source_metadata(root, allow_unreleased=changelog is None, contents=proposed)
    return {name: (originals[name], content) for name, content in updated.items() if content != originals[name]}


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def integrity(path):
    return "sha512-" + base64.b64encode(hashlib.sha512(path.read_bytes()).digest()).decode()


def write_checksums(directory):
    files = sorted(p for p in directory.iterdir() if p.name != "SHA256SUMS")
    require(all(p.is_file() and not p.is_symlink() for p in files), "Candidate assets must be regular files")
    (directory / "SHA256SUMS").write_text("".join(f"{sha256(p)}  {p.name}\n" for p in files))


def check_checksums(directory):
    checksums = directory / "SHA256SUMS"
    require(checksums.is_file() and not checksums.is_symlink(), "Missing regular SHA256SUMS")
    names = set()
    for line in checksums.read_text().splitlines():
        match = re.fullmatch(r"([0-9a-f]{64})  ([A-Za-z0-9][A-Za-z0-9._-]*)", line)
        require(match is not None, "Invalid checksum entry")
        digest, name = match.groups()
        require(name != "SHA256SUMS" and name not in names, "Duplicate/self checksum entry")
        path = directory / name
        require(path.is_file() and not path.is_symlink() and sha256(path) == digest, f"Checksum mismatch: {name}")
        names.add(name)
    require(names and names == {p.name for p in directory.iterdir()} - {"SHA256SUMS"}, "Checksum inventory differs from candidate assets")


def check_candidate(directory, root=REPO, *, allow_development=False):
    check_checksums(directory)
    meta = json.loads((directory / "release.json").read_text())
    require(allow_development or not meta.get("development", False), "Development-only packages cannot be promoted; prepare a finalized release candidate")
    source = source_metadata(root, allow_unreleased=allow_development)
    require(meta["version"] == source["version"], "Candidate/source version mismatch")
    require({p.name for p in directory.glob("*.tgz")} == {meta["runtime"]["tarball"]}, "Expected only the runtime npm tarball")
    for key, name in PACKAGES.items():
        entry = meta[key]
        require(entry["name"] == name and entry["version"] == meta["version"], "Candidate package identity mismatch")
        require(entry["tarball"] == f"{name}-{meta['version']}.tgz", "Unexpected candidate tarball name")
        tarball = directory / entry["tarball"]
        require(integrity(tarball) == entry["integrity"], f"Tarball integrity mismatch: {name}")
        with tarfile.open(tarball) as archive:
            package = json.load(archive.extractfile("package/package.json"))
        require(package["name"] == name and package["version"] == meta["version"], "Tarball identity mismatch")
    require(meta["marketplace"] == f"agent-job-relay-marketplace-{meta['version']}.zip", "Unexpected marketplace asset")
    return meta


def release_notes(meta, root=REPO, *, allow_development=False):
    notes = source_metadata(root, allow_unreleased=allow_development)["notes"]
    notes += f"\n## Distribution\n\nLinux x86_64/glibc >= {meta['minimumGlibc']} and Windows x86_64; Node.js 20+ for npm plugins. macOS/ARM are unsupported.\n\n"
    notes += "ChatGPT Desktop uses an experimental private continuation interface. A self-hosted marketplace is not an official directory listing.\n\n"
    for name in PACKAGES.values():
        notes += f"- [{name}@{meta['version']}](https://www.npmjs.com/package/{name}/v/{meta['version']})\n"
    notes += "\nSee release.json for runtime metadata and SHA256SUMS for asset integrity. Persistent task profiles remain outside plugin/npm caches.\n"
    return notes


def seal_candidate(directory, channel, repository, revision, run_id, root=REPO):
    meta = check_candidate(directory, root)
    require(meta["platforms"] == ["linux-x64", "win32-x64"], "Actions releases require both tested native platforms")
    require(channel in ("next", "latest") and re.fullmatch(r"[0-9a-f]{40}", revision) and str(run_id).isdigit(), "Invalid candidate identity")
    if is_prerelease(meta["version"]):
        require(channel == "next", "Pre-release versions must use the pre-release (next) channel, never latest")
    else:
        require(channel == "latest", "Pre-release (next) channel requires a x.y.z-rcN version")
    require(not (directory / "candidate.json").exists(), "Candidate is already sealed")
    notes = release_notes(meta, root)
    (directory / "release-notes.md").write_text(notes)
    candidate = {"format": 1, "repository": repository, "revision": revision, "run_id": str(run_id), "workflow": ".github/workflows/release.yml", "channel": channel, "version": meta["version"], "assets": {p.name: sha256(p) for p in directory.iterdir() if p.name != "SHA256SUMS"}}
    (directory / "candidate.json").write_text(json.dumps(candidate, indent=2) + "\n")
    write_checksums(directory)
    return candidate


def validate_promotion(directory, run, repository, revision, run_id, root=REPO):
    meta = check_candidate(directory, root)
    candidate = json.loads((directory / "candidate.json").read_text())
    require(run["status"] == "completed" and run["conclusion"] == "success" and run["event"] == "workflow_dispatch", "Candidate run must be a successful manual dry-run")
    require(run["repository"]["full_name"] == repository and run["head_repository"]["full_name"] == repository, "Candidate run belongs to another repository")
    require(run["path"] == ".github/workflows/release.yml" and run["head_branch"] == "main", "Candidate must come from the main release workflow")
    require(run["head_sha"] == revision and str(run["id"]) == str(run_id), "Candidate run/source commit mismatch; run a fresh dry-run after source changes")
    require(candidate.get("format") == 1 and candidate["workflow"] == run["path"] and candidate["repository"] == repository and candidate["revision"] == revision and candidate["run_id"] == str(run_id), "Candidate manifest/run mismatch")
    require(candidate["version"] == meta["version"] and candidate["channel"] in ("next", "latest"), "Candidate version/channel mismatch")
    require(not is_prerelease(candidate["version"]) or candidate["channel"] == "next", "Pre-release candidate cannot target the latest channel")
    require(meta["platforms"] == ["linux-x64", "win32-x64"], "Candidate lacks a tested native platform")
    require(candidate["assets"] == {p.name: sha256(p) for p in directory.iterdir() if p.name not in ("SHA256SUMS", "candidate.json")}, "Sealed candidate asset inventory mismatch")
    return candidate
