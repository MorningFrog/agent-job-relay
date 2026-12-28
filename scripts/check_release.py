#!/usr/bin/env python3
"""Install real candidate tarballs in isolation; no npm publication or real model."""
import argparse
import asyncio
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import threading
import time
from urllib.parse import unquote, parse_qs, urlsplit
from urllib.request import Request, urlopen

sys.dont_write_bytecode = True
from check_codex_plugin import run as check_codex
from check_online_update import check_online_update
from release_metadata import core_version, is_prerelease

REPO = Path(__file__).resolve().parents[1]


def require_completed_job(command, launcher, job_id, name):
    cursor = 0
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        receipt = json.loads(command(
            [*launcher, "wait", job_id, "--after", str(cursor), "--seconds", "5"], name,
        ))
        job = receipt["job"]
        if job["job_id"] != job_id:
            raise RuntimeError(f"{name}: wait returned a different job")
        if job["status"] == "completed" and job["exit_code"] == 0:
            return
        if job["status"] not in {"queued", "launching", "running"}:
            raise RuntimeError(f"{name}: job ended as {job['status']} (exit {job['exit_code']})")
        cursor = receipt["next_cursor"]
    raise RuntimeError(f"{name}: job did not finish within the test deadline")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--release", type=Path, required=True)
    parser.add_argument("--binary", type=Path, default=REPO / "target/release/agent-job-relay")
    parser.add_argument("--codex", help="Also check the actual Codex marketplace loader")
    args = parser.parse_args()
    release = args.release.resolve(strict=True)
    meta = json.loads((release / "release.json").read_text())
    for line in (release / "SHA256SUMS").read_text().splitlines():
        digest, name = line.split("  ", 1)
        if Path(name).name != name or hashlib.sha256((release / name).read_bytes()).hexdigest() != digest:
            parser.error("candidate checksums do not match")
    (REPO / ".tmp").mkdir(exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="r-", dir=REPO / ".tmp"))
    print(json.dumps({"isolated_check": str(root)}), flush=True)
    home = root / "home"
    home.mkdir()
    (root / "tmp").mkdir()
    env = {"PATH": os.environ["PATH"], "HOME": str(home), "XDG_STATE_HOME": str(root),
           "XDG_CONFIG_HOME": str(root / "config"), "XDG_CACHE_HOME": str(root / "cache"),
           "npm_config_cache": str(root / "npm"), "npm_config_userconfig": str(root / "empty-npmrc"), "TMPDIR": str(root / "tmp")}
    installed = root / "installed"

    def command(argv, name, expected=0):
        result = subprocess.run(list(map(str, argv)), cwd=home, env=env, capture_output=True, text=True, timeout=120)
        (root / f"{name}.stdout").write_text(result.stdout)
        (root / f"{name}.stderr").write_text(result.stderr)
        if result.returncode != expected:
            raise RuntimeError(f"{name}: exit {result.returncode}; inspect {root}\n{result.stderr[-2000:]}")
        return result.stdout

    # A tiny loopback registry serves only our unpublished runtime. No production
    # registry, token, npm account, version or dist-tag is written.
    entry = meta["runtime"]
    tarball = release / entry["tarball"]
    with tarfile.open(tarball) as archive:
        package = json.load(archive.extractfile("package/package.json"))

    class Registry(BaseHTTPRequestHandler):
        def log_message(self, *_args):
            pass

        def do_GET(self):
            path = unquote(self.path.split("?", 1)[0]).strip("/")
            if path == entry["name"]:
                data = {**package, "dist": {"tarball": f"http://127.0.0.1:{self.server.server_port}/{entry['tarball']}", "integrity": entry["integrity"]}}
                dist_tags = {"next": entry["version"]} if is_prerelease(entry["version"]) else {"latest": entry["version"]}
                content = json.dumps({"name": entry["name"], "dist-tags": dist_tags, "versions": {entry["version"]: data}}).encode()
                mime = "application/json"
            elif path == tarball.name:
                content, mime = tarball.read_bytes(), "application/octet-stream"
            else:
                # Public dependency metadata stays on its real registry; never
                # forward credentials or accept arbitrary upstream destinations.
                self.send_response(302)
                self.send_header("Location", "https://registry.npmjs.org/" + path)
                self.end_headers()
                return
            self.send_response(200)
            self.send_header("Content-Type", mime)
            self.send_header("Content-Length", str(len(content)))
            self.end_headers()
            self.wfile.write(content)

    registry = ThreadingHTTPServer(("127.0.0.1", 0), Registry)
    threading.Thread(target=registry.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{registry.server_port}"
    cli = installed / "node_modules/agent-job-relay-runtime/cli.mjs"
    job_id = None
    short_job_id = None
    online_update = None
    codex_state = root / "agent-job-relay/codex"

    def check_ui(argv, selected_job, name):
        ui = json.loads(command([*argv, "ui", "--no-open"], name))
        access = urlsplit(ui["url"])
        if access.hostname != "127.0.0.1" or access.scheme != "http":
            raise RuntimeError("UI did not select a loopback endpoint")
        base = f"http://{access.netloc}"
        with urlopen(base + "/", timeout=5) as response:
            if b"/assets/index-" not in response.read(65536):
                raise RuntimeError("packaged UI assets are missing")
        token = parse_qs(access.fragment)["token"][0]
        request = Request(base + "/api/request", data=json.dumps({"op": "inspect", "job_id": selected_job}).encode(), headers={"Authorization": "Bearer " + token, "Content-Type": "application/json"})
        with urlopen(request, timeout=5) as response:
            inspected = json.load(response)
        if inspected["job"]["job_id"] != selected_job or inspected["job"]["status"] != "completed":
            raise RuntimeError("packaged UI selected different runtime history")
        return ui

    try:
        command(["npm", "install", "--prefix", installed, "--ignore-scripts", "--no-audit", "--no-fund", "--registry=https://registry.npmjs.org", tarball], "npm-install")
        if command(["node", cli, "--version"], "version").strip() != f"agent-job-relay {meta['version']}":
            raise RuntimeError("installed native version mismatch")
        short_cli = core_version(meta["version"]) >= (0, 1, 11)
        if short_cli:
            prefix = root / "global"
            command(["npm", "install", "--global", "--prefix", prefix, "--ignore-scripts", "--no-audit", "--no-fund", tarball], "npm-global-install")
            env["PATH"] = str(prefix / "bin") + os.pathsep + env["PATH"]
            if command(["ajr", "--version"], "short-version").strip() != f"agent-job-relay {meta['version']}":
                raise RuntimeError("npm did not register the short command")
            for argv, expected, name in [
                (["ajr", "doctor"], codex_state, "short-profile"),
                (["ajr", "codex", "doctor"], codex_state, "short-explicit-codex"),
                (["agent-job-relay", "doctor"], root / "agent-job-relay", "long-default-profile"),
            ]:
                if json.loads(command(argv, name))["state_dir"] != str(expected):
                    raise RuntimeError(f"{name}: selected a different profile")
            env["AJR_STATE_DIR"] = str(root / "override")
            for options, expected, name in [
                ([], root / "override", "short-env-profile"),
                (["--state-dir", str(root / "explicit")], root / "explicit", "short-state-profile"),
                (["--state-dir=" + str(root / "explicit")], root / "explicit", "short-equals-profile"),
            ]:
                if json.loads(command(["ajr", *options, "doctor"], name))["state_dir"] != str(expected):
                    raise RuntimeError(f"{name}: explicit profile override was ignored")
            del env["AJR_STATE_DIR"]
            short_job_id = json.loads(command(["ajr", "start", "--cwd", home, "--", "/usr/bin/printf", "%s", "--state-dir"], "short-start"))["job"]["job_id"]
            require_completed_job(command, ["ajr"], short_job_id, "short-wait")
            shared = json.loads(command(["agent-job-relay", "codex", "status", short_job_id], "short-shared-status"))
            if shared["job_id"] != short_job_id or shared["status"] != "completed" or shared["exit_code"] != 0:
                raise RuntimeError("short command did not share the plugin profile")
            check_ui(["ajr"], short_job_id, "short-ui")
            if core_version(meta["version"]) >= (0, 1, 14):
                online_update = check_online_update(root, prefix, env, meta, url, command, short_job_id)
        # Exercise profile persistence after moving the installed npm payload.
        job_id = json.loads(command(["node", cli, "start", "--cwd", home, "--", "/usr/bin/printf", "packaged-runtime"], "start"))["job"]["job_id"]
        require_completed_job(command, ["node", cli], job_id, "wait")
        moved = root / "relocated-runtime"
        shutil.copytree(cli.parent, moved)
        status = json.loads(command(["node", moved / "cli.mjs", "status", job_id], "relocated-status"))
        if status["status"] != "completed" or status["exit_code"] != 0:
            raise RuntimeError("relocation did not retain original job history")
        bundled_ui = False
        if core_version(meta["version"]) >= (0, 1, 10):
            check_ui(["node", moved / "cli.mjs"], job_id, "relocated-ui")
            bundled_ui = True
        command(["node", moved / "cli.mjs", "daemon", "stop"], "stop")
        corrupt = moved / "native/linux-x64/agent-job-relay"
        with corrupt.open("ab") as stream:
            stream.write(b"invalid")
        command(["node", moved / "cli.mjs", "--version"], "corrupt-refused", expected=1)
        if "integrity validation" not in (root / "corrupt-refused.stderr").read_text():
            raise RuntimeError("corrupt payload was not refused before execution")
        if args.codex:
            asyncio.run(check_codex(args.binary.resolve(), args.codex, release / meta["marketplace"], url))
        report = {"result": "passed", "version": meta["version"], "npm_tarball_install": True, "npm_global_short_cli": short_cli, "online_update": online_update, "bundled_ui": bundled_ui, "native_integrity_refusal": True, "relocation_preserves_history": True,
                  "codex": "actual marketplace loader with loopback registry" if args.codex else "not requested", "publication": "none"}
        (root / "report.json").write_text(json.dumps(report, indent=2) + "\n")
        print(json.dumps({**report, "report": str(root / "report.json")}))
    finally:
        # Independent runners survive daemon shutdown, including failed checks.
        for workspace in ("continued-work", "removal-work"):
            if (root / workspace).is_dir():
                (root / workspace / "finish").touch()
        if short_job_id:
            command(["node", cli, "--state-dir", codex_state, "daemon", "stop"], "short-cleanup-stop")
        if cli.exists() and job_id:
            command(["node", cli, "daemon", "stop"], "cleanup-stop")
        registry.shutdown()
        registry.server_close()


if __name__ == "__main__":
    main()
