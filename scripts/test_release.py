"""Behavioral release tests: no real accounts, registry writes or application state."""
from contextlib import contextmanager
import io
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
from threading import Thread
import unittest
from unittest.mock import patch

sys.dont_write_bytecode = True
import release_actions as actions
import release_metadata as metadata
import release_pipeline as pipeline
import check_online_update as online_fixture
import check_release as install_fixture
import finalize_release as finalizer
import prepare_release as preparation
import build_macos_arm64 as macos_build


class MacOSDevelopmentTests(unittest.TestCase):
    """Static Mac artifact/source checks on the build host; no Mac execution."""

    @staticmethod
    def image(extra=(), *, minimum=0x000b0000, loader="/usr/lib/dyld"):
        import struct

        def command(kind, data):
            return struct.pack("<2I", kind, 8 + len(data)) + data

        def dependency(kind, name):
            raw = name.encode() + b"\0"
            header = 12 if kind == 0xe else 24
            data = struct.pack("<I", header) + bytes(header - 12) + raw
            data += bytes(-(8 + len(data)) % 8)
            return command(kind, data)

        commands = [command(0x32, struct.pack("<4I", 1, minimum, 0x001a0500, 0)),
                    command(0x1b, bytes(range(16)))]
        if loader is not None:
            commands.append(dependency(0xe, loader))
        for kind, name in [(0xc, "/usr/lib/libSystem.B.dylib"), *extra]:
            commands.append(dependency(kind, name))
        size = sum(map(len, commands)) + 16
        # This fixture checks signature-blob presence, not signature validity.
        commands.append(command(0x1d, struct.pack("<2I", 32 + size, 16)))
        return struct.pack("<8I", 0xfeedfacf, 0x0100000c, 0, 2, len(commands), size, 0, 0) + b"".join(commands) + bytes(16)

    @staticmethod
    def validate(image, **changes):
        import hashlib

        descriptor = {"format": 1, "platform": "darwin-arm64", "version": "1.2.3", "revision": "a" * 40,
                      "source_dirty": False, "sha256": hashlib.sha256(image).hexdigest(), "minimumMacOS": "11.0",
                      "validation": "untested", "tests": "not-run", "cross_compiled": True, **changes}
        preparation.validate_macos_image(image, descriptor, "1.2.3", "a" * 40)

    def test_macos_artifacts_require_system_loader_and_portable_dependencies(self):
        self.validate(self.image([(0x80000018, "/System/Library/Frameworks/Security.framework/Security")]))
        for name in ["@rpath/libsqlite3.dylib", "@executable_path/libfoo.dylib", "/opt/homebrew/lib/libfoo.dylib",
                     "/tmp/SDK/usr/lib/libSystem.B.dylib", "/usr/lib/../../tmp/libfoo.dylib", "/usr/lib//libfoo.dylib"]:
            for kind in (0xc, 0x80000018, 0x8000001f, 0x20, 0x80000023):
                with self.subTest(name=name, kind=kind), self.assertRaises(ValueError):
                    self.validate(self.image([(kind, name)]))
        for loader in (None, "/tmp/dyld", "@executable_path/dyld"):
            with self.subTest(loader=loader), self.assertRaises(ValueError):
                self.validate(self.image(loader=loader))
        for kind in (0x8000001c, 0x27):
            with self.subTest(kind=kind), self.assertRaises(ValueError):
                self.validate(self.image([(kind, "/tmp/build-machine")]))

    def test_macos_artifacts_keep_explicit_untested_architecture_version_and_source_fences(self):
        import struct

        image = self.image()
        for change in [{"validation": "passed"}, {"tests": "passed"}, {"cross_compiled": False}, {"source_dirty": None},
                       {"revision": "b" * 40}, {"sha256": "0" * 64}, {"minimumMacOS": "12.0"}]:
            with self.subTest(change=change), self.assertRaises(ValueError):
                self.validate(image, **change)
        for data in [b"", image[:-1], self.image(minimum=0x000c0000), image[:4] + struct.pack("<I", 0x01000007) + image[8:]]:
            with self.subTest(size=len(data)), self.assertRaises(ValueError):
                self.validate(data)

    def test_cross_build_snapshot_detects_dirty_untracked_mode_and_revision_changes(self):
        (metadata.REPO / ".tmp").mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(prefix="mac-source-", dir=metadata.REPO / ".tmp") as temp:
            root = Path(temp)
            def git(*args):
                subprocess.run(["git", "-C", str(root), *args], check=True, capture_output=True)
            git("init", "--quiet")
            source = root / "source.rs"
            source.write_text("original")
            (root / ".gitignore").write_text("ignored/\n")
            git("add", ".")
            git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "-c", "commit.gpgsign=false", "commit", "--quiet", "-m", "test: source fixture")
            with patch.object(macos_build, "ROOT", root):
                original = macos_build.source_snapshot()
                source.write_text("changed")
                self.assertNotEqual(macos_build.source_snapshot(), original)
                source.write_text("original")
                self.assertEqual(macos_build.source_snapshot(), original)
                other = root / "new.rs"
                other.write_text("untracked")
                self.assertNotEqual(macos_build.source_snapshot(), original)
                other.unlink()
                (root / "ignored").mkdir()
                (root / "ignored" / "generated").write_text("not an input")
                self.assertEqual(macos_build.source_snapshot(), original)
                if os.name != "nt":
                    source.chmod(0o755)
                    self.assertNotEqual(macos_build.source_snapshot(), original)
                    source.chmod(0o644)
                git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "-c", "commit.gpgsign=false", "commit", "--quiet", "--allow-empty", "-m", "test: next revision")
                self.assertNotEqual(macos_build.source_snapshot(), original)

    def test_cross_build_refuses_source_changes_before_emitting_a_descriptor(self):
        (metadata.REPO / ".tmp").mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(prefix="mac-build-", dir=metadata.REPO / ".tmp") as temp:
            root = Path(temp)
            for name in ("usr/include/stdlib.h", "usr/lib/libSystem.tbd", "libstd-fixture.rlib"):
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.touch()
            def capture(argv):
                if argv[0] == "rustc":
                    return str(root)
                return "a" * 40 if argv[1] == "rev-parse" else ""
            for check in (False, True):
                argv = ["build_macos_arm64.py", "--osxcross", str(root), "--sdk", str(root), "--output", str(root / ".tmp/output")]
                if check:
                    argv.append("--check")
                with self.subTest(check=check), patch.object(macos_build, "ROOT", root), \
                     patch.object(sys, "argv", argv), patch.object(macos_build, "capture", side_effect=capture), \
                     patch.object(macos_build, "compiler", return_value=root / "compiler"), \
                     patch.object(macos_build.shutil, "which", return_value="fixture-tool"), \
                     patch.object(macos_build, "source_snapshot", side_effect=[b"before", b"after"]), \
                     patch.object(macos_build.subprocess, "run") as run, patch("sys.stderr", new_callable=io.StringIO) as stderr:
                    with self.assertRaises(SystemExit) as error:
                        macos_build.main()
                    self.assertEqual(error.exception.code, 1)
                    self.assertIn("Source changed", stderr.getvalue())
                    self.assertEqual([call.args[0][:2] for call in run.call_args_list], [["npm", "ci"], ["npm", "run"], ["cargo", "check" if check else "build"]])
                    self.assertFalse((root / ".tmp/output/native.json").exists())


class ReleaseTests(unittest.TestCase):
    def test_cross_platform_packaging_checks_pe_digest_version_and_explicit_source_identity(self):
        import hashlib

        image = bytearray(80)
        image[:2] = b"MZ"
        image[60:64] = (64).to_bytes(4, "little")
        image[64:70] = b"PE\0\0\x64\x86"
        descriptor = {"format": 1, "platform": "win32-x64", "version": "1.2.3", "sha256": hashlib.sha256(image).hexdigest(), "revision": "a" * 40}
        preparation.validate_windows_image(image, descriptor, "1.2.3", "a" * 40)
        preparation.validate_windows_image(image, {**descriptor, "version": "0.9.0-rc1"}, "0.9.0-rc1", "a" * 40)
        for override in [{"platform": "linux-x64"}, {"version": "1.2.4"}, {"sha256": "0" * 64}, {"revision": "b" * 40}, {"format": 2}]:
            with self.subTest(override=override), self.assertRaises(ValueError):
                preparation.validate_windows_image(image, {**descriptor, **override}, "1.2.3", "a" * 40)
        with self.assertRaises(ValueError):
            preparation.validate_windows_image(b"not a PE image", descriptor, "1.2.3", "a" * 40)
        ps1 = (metadata.REPO / "scripts/describe_native.ps1").read_text()
        match = re.search(r"-cnotmatch '([^']+)'", ps1)
        self.assertIsNotNone(match, "describe_native.ps1 must enforce a case-sensitive canonical version pattern")
        pattern = re.compile(match.group(1))
        for valid in ("0.8.1", "0.9.0-rc1", "0.9.0-rc10"):
            found = pattern.fullmatch(f"agent-job-relay {valid}")
            self.assertIsNotNone(found, valid)
            self.assertEqual(found.group(1), valid)
        for invalid in ("0.9.0-rc0", "0.9.0-rc01", "0.9.0-RC1", "01.2.3", "0.9.0-alpha.1"):
            self.assertIsNone(pattern.fullmatch(f"agent-job-relay {invalid}"), invalid)

    def setUp(self):
        (metadata.REPO / ".tmp").mkdir(exist_ok=True)
        self.temp = tempfile.TemporaryDirectory(prefix="release-test-", dir=metadata.REPO / ".tmp")
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name) / "source"
        self.root.mkdir()
        files = ["Cargo.toml", "Cargo.lock", "plugins/chatgpt/plugin.json", "plugins/chatgpt/.codex-plugin/plugin.json", "plugins/agent-job-relay/plugin.json", "plugins/chatgpt/mcp.json", "plugins/chatgpt/.mcp.json", "plugins/chatgpt/relay", "plugins/chatgpt/relay.cmd", "packages/runtime/package.json"]
        for name in files:
            target = self.root / name
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(metadata.REPO / name, target)
        self.directory = Path(self.temp.name) / "candidate"
        self.directory.mkdir()
        self.version = metadata.version(self.root)
        self.prerelease = metadata.is_prerelease(self.version)
        self.channel = "next" if self.prerelease else "latest"
        # Release fixtures finalize their own notes; development keeps Unreleased.
        (self.root / "CHANGELOG.md").write_text(f"# Changelog\n\n## [Unreleased]\n\n## {self.version} (2026-10-27)\n\n### Fixed\n\n- Prepare an isolated release fixture.\n")
        self.meta = {"version": self.version, "platforms": ["linux-x64", "win32-x64"], "minimumGlibc": "2.35", "marketplace": f"agent-job-relay-marketplace-{self.version}.zip"}
        for key, name in metadata.PACKAGES.items():
            tarball = self.directory / f"{name}-{self.version}.tgz"
            with tarfile.open(tarball, "w:gz") as archive:
                data = (self.root / metadata.PACKAGE_PATHS[key] / "package.json").read_bytes()
                member = tarfile.TarInfo("package/package.json")
                member.size = len(data)
                archive.addfile(member, io.BytesIO(data))
            self.meta[key] = {"name": name, "version": self.version, "tarball": tarball.name, "integrity": metadata.integrity(tarball)}
        (self.directory / self.meta["marketplace"]).write_bytes(b"isolated fake marketplace")
        (self.directory / "release.json").write_text(json.dumps(self.meta))
        metadata.write_checksums(self.directory)
        self.revision = "a" * 40
        self.run = {"id": 123, "status": "completed", "conclusion": "success", "event": "workflow_dispatch", "path": ".github/workflows/release.yml", "head_branch": "main", "head_sha": self.revision, "repository": {"full_name": actions.REPOSITORY}, "head_repository": {"full_name": actions.REPOSITORY}}
        self.candidate = metadata.seal_candidate(self.directory, self.channel, actions.REPOSITORY, self.revision, "123", self.root)
        # Exercise real metadata validation against the finalized fixture only.
        self.enterContext(patch.object(actions, "source_metadata", side_effect=lambda: metadata.source_metadata(self.root)))
        self.enterContext(patch.object(actions, "check_candidate", side_effect=lambda directory: metadata.check_candidate(directory, self.root)))
        # A missing mock must fail before it can contact a real service.
        self.real_request = actions.request
        self.network = patch.object(actions, "request", side_effect=AssertionError("Unexpected real network operation"))
        self.network.start()
        self.addCleanup(self.network.stop)

    def validate(self, run=None):
        return metadata.validate_promotion(self.directory, run or self.run, actions.REPOSITORY, self.revision, "123", self.root)

    def draft(self, release_id=1):
        body = (self.directory / "release-notes.md").read_text() + f"\n<!-- AgentJobRelay candidate 123 {self.revision} {self.channel} -->"
        return {"body": body, "tag_name": "v" + self.version, "target_commitish": self.revision, "prerelease": self.prerelease, "draft": True, "id": release_id}

    def publish_receipt(self, key="runtime"):
        entry = self.meta[key]
        return {
            "name": entry["name"], "version": entry["version"], "integrity": entry["integrity"],
        }

    @contextmanager
    def registry_clock(self):
        elapsed = 0

        def advance(seconds):
            nonlocal elapsed
            elapsed += seconds

        with patch.object(actions.time, "monotonic", side_effect=lambda: elapsed), patch.object(actions.time, "sleep", side_effect=advance) as sleep:
            yield sleep

    def test_installed_job_wait_advances_past_started_event(self):
        def receipt(status, cursor, exit_code):
            return json.dumps({
                "next_cursor": cursor,
                "job": {"job_id": "original-job", "status": status, "exit_code": exit_code},
            })

        calls = []
        events = iter([receipt("running", 7, None), receipt("completed", 8, 0)])

        def command(argv, name):
            calls.append((argv, name))
            return next(events)

        install_fixture.require_completed_job(command, ["ajr"], "original-job", "short-wait")
        self.assertEqual(calls, [
            (["ajr", "wait", "original-job", "--after", "0", "--seconds", "5"], "short-wait"),
            (["ajr", "wait", "original-job", "--after", "7", "--seconds", "5"], "short-wait"),
        ])

    def test_version_and_changelog_are_enforced_before_build(self):
        self.assertEqual(metadata.source_metadata(self.root)["version"], self.version)
        # Validate the executable entry points; stable skill text carries no version pin.
        for relative in ["plugins/chatgpt/.mcp.json", "plugins/chatgpt/mcp.json", "plugins/chatgpt/relay", "plugins/chatgpt/relay.cmd"]:
            path = self.root / relative
            original = path.read_text()
            with self.subTest(entry=relative):
                path.write_text(original.replace(f"agent-job-relay-runtime@{self.version}", "agent-job-relay-runtime@0.0.1"))
                with self.assertRaisesRegex(ValueError, "runtime pin mismatch"):
                    metadata.source_metadata(self.root)
            path.write_text(original)
        for text in ["# Changes\n## [Unreleased]\n- Future\n", f"## {self.version} (2026-10-27)\n\n### Fixed\n", f"## {self.version} (2026-10-27)\n- One\n## {self.version} (2026-10-28)\n- Two\n"]:
            with self.assertRaises(ValueError):
                metadata.changelog_notes(text, self.version)
        text = f"## [Unreleased]\n- Future\n## {self.version} (2026-10-27)\n- Actual change\n## 0.0.1 (2026-01-01, unreleased)\n- History\n"
        with self.assertRaisesRegex(ValueError, "Finalize Unreleased"):
            metadata.changelog_notes(text, self.version)
        self.assertEqual(metadata.changelog_notes(text, self.version, allow_unreleased=True), "- Actual change\n")
        # Distinct rc and stable sections never collide.
        rc_text = "## [Unreleased]\n\n## 0.7.0 (2026-12-30)\n- Stable release\n\n## 0.7.0-rc1 (2026-12-29)\n- Release candidate\n"
        self.assertEqual(metadata.changelog_notes(rc_text, "0.7.0"), "- Stable release\n")
        self.assertEqual(metadata.changelog_notes(rc_text, "0.7.0-rc1"), "- Release candidate\n")

    def test_pending_changes_block_formal_preparation_and_sealed_candidate_reuse(self):
        path = self.root / "CHANGELOG.md"
        path.write_text(path.read_text().replace("## [Unreleased]\n", "## [Unreleased]\n\n### Fixed\n\n- Pending runtime change.\n", 1))
        self.assertEqual(metadata.source_metadata(self.root, allow_unreleased=True)["version"], self.version)
        with self.assertRaisesRegex(ValueError, "Finalize Unreleased"):
            metadata.source_metadata(self.root)
        with self.assertRaisesRegex(ValueError, "Finalize Unreleased"):
            metadata.seal_candidate(self.directory, self.channel, actions.REPOSITORY, self.revision, "123", self.root)
        with self.assertRaisesRegex(ValueError, "Finalize Unreleased"):
            self.validate()

    def pending_notes(self):
        path = self.root / "CHANGELOG.md"
        original = "# Changelog\n\n## [Unreleased]\n\n### Added\n\n- Preserve UTF-8: 测试.\n\n## 0.0.1 (2026-01-01)\n\n- Original history.\n"
        path.write_bytes(original.encode("utf-8"))
        return path, original

    def test_finalize_notes_preserves_history_and_is_idempotent_across_dates(self):
        _, original = self.pending_notes()
        for newline in ("\n", "\r\n"):
            with self.subTest(newline=repr(newline)):
                source = original.replace("\n", newline)
                result = metadata.finalized_changelog(source, self.version, "2026-11-01")
                expected = source.replace("## [Unreleased]", f"## [Unreleased]{newline}{newline}## {self.version} (2026-11-01)", 1)
                self.assertEqual(result, expected)
                self.assertEqual(metadata.finalized_changelog(result, self.version, "2026-11-02"), result)
                self.assertEqual(metadata.changelog_notes(result, self.version).replace("\r\n", "\n"), "### Added\n\n- Preserve UTF-8: 测试.\n")

    def test_finalize_notes_refuses_ambiguous_empty_or_unfinished_sections(self):
        _, original = self.pending_notes()
        cases = [
            original.replace("## [Unreleased]", "## [Unreleased]\n\n## [Unreleased]"),
            original.replace("## [Unreleased]", "## [Future]"),
            original.replace("- Preserve UTF-8: 测试.", ""),
            original.replace("- Preserve UTF-8: 测试.", "- TODO finish notes."),
            original.replace("## 0.0.1 (2026-01-01)", f"## {self.version} (2026-01-01)"),
            original.replace("# Changelog", "# Changelog\n\n## 0.0.2 (2026-01-02)\n- Earlier section."),
        ]
        for text in cases:
            with self.subTest(text=text), self.assertRaises(ValueError):
                metadata.finalized_changelog(text, self.version, "2026-11-01")
        for day in ("2026-02-30", "20261101", "not-a-date"):
            with self.subTest(day=day), self.assertRaises(ValueError):
                metadata.finalized_changelog(original, self.version, day)

    def test_finalize_runs_checks_before_writing_and_rechecks_availability(self):
        path, original = self.pending_notes()
        events = []

        def available(selected, root):
            self.assertEqual((selected, root), (self.version, self.root))
            self.assertEqual(path.read_text(), original)
            events.append("available")

        def checks(root):
            self.assertEqual(root, self.root)
            self.assertEqual(path.read_text(), original)
            events.append("checks")

        with patch.object(finalizer, "check_available", side_effect=available), patch.object(finalizer, "source_snapshot", return_value=b"same"), patch.object(finalizer, "run_checks", side_effect=checks), patch("builtins.print"):
            finalizer.finalize(self.root, "2026-11-01")
        self.assertEqual(events, ["available", "checks", "available"])
        self.assertEqual(metadata.source_metadata(self.root)["version"], self.version)
        self.assertEqual(path.read_text(), metadata.finalized_changelog(original, self.version, "2026-11-01"))

    def test_failed_checks_or_late_publication_leave_notes_unchanged(self):
        for phase in ("checks", "publication"):
            path, original = self.pending_notes()
            with self.subTest(phase=phase), patch.object(finalizer, "check_available", side_effect=[None, ValueError("already published")] if phase == "publication" else None), patch.object(finalizer, "source_snapshot", return_value=b"same"), patch.object(finalizer, "run_checks", side_effect=subprocess.CalledProcessError(1, ["cargo", "test"]) if phase == "checks" else None):
                with self.assertRaises((ValueError, subprocess.CalledProcessError)):
                    finalizer.finalize(self.root, "2026-11-01")
            self.assertEqual(path.read_bytes(), original.encode())

    def test_finalized_retry_keeps_existing_date_and_does_not_replace_file(self):
        path = self.root / "CHANGELOG.md"
        original = path.read_bytes()
        with patch.object(finalizer, "check_available"), patch.object(finalizer, "source_snapshot", return_value=b"same"), patch.object(finalizer, "run_checks") as checks, patch.object(finalizer.os, "replace") as replace, patch("builtins.print"):
            finalizer.finalize(self.root, "2026-11-01")
        checks.assert_called_once_with(self.root)
        replace.assert_not_called()
        self.assertEqual(path.read_bytes(), original)

    def test_explicit_version_synchronizes_release_inputs_before_gates_and_notes_after(self):
        path, original = self.pending_notes()
        selected = "98.7.6"
        lock = (self.root / "Cargo.lock").read_text()
        launcher = self.root / "plugins/chatgpt/relay"
        launcher.chmod(0o755)
        runtime = self.root / "packages/runtime/package.json"
        doc = json.loads(runtime.read_text())
        doc["custom"] = {"version": self.version, "label": "保留用户字段"}
        runtime.write_text(json.dumps(doc, ensure_ascii=False) + "\n", encoding="utf-8")
        windows = self.root / "plugins/chatgpt/relay.cmd"
        windows.write_bytes(windows.read_bytes().replace(b"\r\n", b"\n").replace(b"\n", b"\r\n"))
        web = self.root / "web/package.json"
        web.parent.mkdir()
        web.write_text('{"name":"private-web","private":true,"version":"0.1.0"}\n')
        before_web = web.read_bytes()
        subprocess.run(["git", "init", "--quiet", self.root], check=True, capture_output=True)
        subprocess.run(["git", "add", "."], cwd=self.root, check=True, capture_output=True)
        subprocess.run(["git", "-c", "user.name=Release fixture", "-c", "user.email=fixture@example.invalid", "commit", "--quiet", "-m", "test: version synchronization"], cwd=self.root, check=True, capture_output=True)
        events = []

        def available(value, root):
            self.assertEqual((value, root), (selected, self.root))
            self.assertEqual(path.read_text(), original)
            events.append("available")

        def checks(root):
            self.assertEqual(metadata.source_metadata(root, allow_unreleased=True)["version"], selected)
            self.assertEqual(path.read_text(), original)
            events.append("checks")

        with patch.object(finalizer, "check_available", side_effect=available), patch.object(finalizer, "run_checks", side_effect=checks), patch("builtins.print"):
            finalizer.finalize(self.root, "2026-11-02", selected)
        self.assertEqual(events, ["available", "checks", "available"])
        self.assertEqual(metadata.source_metadata(self.root)["version"], selected)
        self.assertEqual(path.read_text(), metadata.finalized_changelog(original, selected, "2026-11-02"))
        self.assertEqual((self.root / "Cargo.lock").read_text(), lock.replace(f'name = "agent-job-relay"\nversion = "{self.version}"', f'name = "agent-job-relay"\nversion = "{selected}"', 1))
        self.assertEqual(web.read_bytes(), before_web)
        self.assertEqual(json.loads(runtime.read_text(encoding="utf-8"))["custom"], doc["custom"])
        self.assertNotIn(b"\n", windows.read_bytes().replace(b"\r\n", b""))
        if os.name != "nt":
            self.assertEqual(launcher.stat().st_mode & 0o777, 0o755)

    def test_version_preflight_refuses_invalid_inputs_and_publication_before_any_write(self):
        self.pending_notes()
        baseline = {p.relative_to(self.root): p.read_bytes() for p in self.root.rglob("*") if p.is_file()}
        for failure in ("format", "missing-pin", "destination", "history", "publication", "source"):
            for relative, content in baseline.items():
                (self.root / relative).write_bytes(content)
            if failure == "missing-pin":
                (self.root / "plugins/chatgpt/relay.cmd").write_text("@echo off\n")
            if failure == "destination":
                package = self.root / "packages/runtime/package.json"
                package.write_text(package.read_text().replace("https://registry.npmjs.org", "https://invalid.example"))
            before = {p: (self.root / p).read_bytes() for p in baseline}
            selected = "v98.7.6" if failure == "format" else "0.0.1" if failure == "history" else "98.7.6"
            with self.subTest(failure=failure), patch.object(finalizer, "check_available", side_effect=ValueError("already published") if failure == "publication" else None), patch.object(finalizer, "source_snapshot", side_effect=[b"before", b"after"] if failure == "source" else lambda _: b"same"), patch.object(finalizer, "run_checks") as checks:
                with self.assertRaises(ValueError):
                    finalizer.finalize(self.root, "2026-11-02", selected)
                checks.assert_not_called()
            self.assertEqual({p: (self.root / p).read_bytes() for p in baseline}, before)

    def test_failed_versioned_gates_keep_pending_notes_and_allow_same_version_retry(self):
        path, original = self.pending_notes()
        selected = "98.7.6"
        with patch.object(finalizer, "check_available"), patch.object(finalizer, "source_snapshot", return_value=b"same"), patch.object(finalizer, "run_checks", side_effect=subprocess.CalledProcessError(1, ["cargo", "test"])), patch("builtins.print"):
            with self.assertRaises(subprocess.CalledProcessError):
                finalizer.finalize(self.root, "2026-11-01", selected)
        self.assertEqual(metadata.source_metadata(self.root, allow_unreleased=True)["version"], selected)
        self.assertEqual(path.read_text(), original)
        with patch.object(finalizer, "check_available"), patch.object(finalizer, "source_snapshot", return_value=b"same"), patch.object(finalizer, "run_checks"), patch("builtins.print"):
            finalizer.finalize(self.root, "2026-11-02", selected)
        finalized = path.read_bytes()
        self.assertIn(b"## 98.7.6 (2026-11-02)", finalized)
        with patch.object(finalizer, "check_available"), patch.object(finalizer, "source_snapshot", return_value=b"same"), patch.object(finalizer, "run_checks"), patch.object(finalizer.os, "replace") as replace, patch("builtins.print"):
            finalizer.finalize(self.root, "2026-11-03", selected)
        replace.assert_not_called()
        self.assertEqual(path.read_bytes(), finalized)

    def test_interrupted_multi_file_version_update_finishes_on_explicit_retry(self):
        path, original = self.pending_notes()
        replace = os.replace
        calls = 0

        def interrupt(staged, target):
            nonlocal calls
            calls += 1
            if calls == 3:
                raise OSError("injected interrupted metadata replacement")
            replace(staged, target)

        with patch.object(finalizer, "check_available"), patch.object(finalizer, "source_snapshot", return_value=b"same"), patch.object(finalizer.os, "replace", side_effect=interrupt), patch.object(finalizer, "run_checks") as checks:
            with self.assertRaises(OSError):
                finalizer.finalize(self.root, "2026-11-02", "98.7.6")
            checks.assert_not_called()
        self.assertEqual(path.read_text(), original)
        with self.assertRaisesRegex(ValueError, "mismatch"):
            metadata.source_metadata(self.root, allow_unreleased=True)
        with patch.object(finalizer, "check_available"), patch.object(finalizer, "source_snapshot", return_value=b"same"), patch.object(finalizer, "run_checks"), patch("builtins.print"):
            finalizer.finalize(self.root, "2026-11-02", "98.7.6")
        self.assertEqual(metadata.source_metadata(self.root)["version"], "98.7.6")

    def test_source_change_during_initial_inventory_cannot_finalize_stale_notes(self):
        path, original = self.pending_notes()
        cargo = self.root / "Cargo.toml"

        def available(*_):
            cargo.write_text(cargo.read_text().replace(self.version, "99.0.0"))

        with patch.object(finalizer, "source_snapshot", side_effect=lambda root: actions.hashlib.sha256(cargo.read_bytes()).digest()), patch.object(finalizer, "check_available", side_effect=available), patch.object(finalizer, "run_checks"):
            with self.assertRaisesRegex(ValueError, "Source changed"):
                finalizer.finalize(self.root, "2026-11-01")
        self.assertEqual(path.read_bytes(), original.encode())

    def test_changed_sources_or_version_pins_prevent_finalization(self):
        for change in ("source", "notes", "version"):
            path, original = self.pending_notes()

            def checks(root):
                if change == "notes":
                    path.write_text(original + "\n- Concurrent edit.\n")

            with self.subTest(change=change), patch.object(finalizer, "check_available") as available, patch.object(finalizer, "source_snapshot", side_effect=[b"before", b"after"] if change == "source" else [b"same", b"same"]), patch.object(finalizer, "run_checks", side_effect=checks):
                if change == "version":
                    package = self.root / "packages/runtime/package.json"
                    package.write_text(package.read_text().replace(self.version, "0.0.1"))
                with self.assertRaises(ValueError):
                    finalizer.finalize(self.root, "2026-11-01")
                if change == "version":
                    available.assert_not_called()
            self.assertNotIn(f"## {self.version} (", path.read_text())

    def test_finalize_gate_runner_stops_at_a_failure_after_frontend_build(self):
        calls = []

        def run(argv, **kwargs):
            self.assertEqual(kwargs, {"cwd": self.root, "check": True})
            calls.append(argv)
            if argv[:2] == ["cargo", "test"]:
                raise subprocess.CalledProcessError(1, argv)

        with patch.object(finalizer.subprocess, "run", side_effect=run), patch("builtins.print"), self.assertRaises(subprocess.CalledProcessError):
            finalizer.run_checks(self.root)
        self.assertLess(next(i for i, argv in enumerate(calls) if argv[1:3] == ["run", "build"]), next(i for i, argv in enumerate(calls) if argv[0] == "cargo"))
        self.assertEqual(calls[-1], ["cargo", "test", "--all-targets", "--locked"])
        self.assertFalse(any(argv[:2] == ["cargo", "build"] for argv in calls))

    def test_local_publication_inventory_refuses_tags_drafts_and_runtime(self):
        repo = {"full_name": actions.REPOSITORY, "permissions": {"push": True}}
        for conflict in ("local-tag", "remote-tag", "draft", "receipt", "runtime", "permission", "transport"):
            with self.subTest(conflict=conflict):
                responses = [repo, [{"ref": f"refs/tags/v{self.version}"}] if conflict == "remote-tag" else []]
                responses.append([{"tag_name": f"v{self.version}", "draft": conflict == "draft", "assets": [{"name": "npm-publish-receipt-123-1-runtime.json"}] if conflict == "receipt" else []}] if conflict in ("draft", "receipt") else [])
                if conflict == "permission":
                    responses[0] = {"full_name": actions.REPOSITORY}
                published = lambda entry: {} if entry["name"] == metadata.PACKAGES.get(conflict) else None
                with patch.object(finalizer, "capture", return_value=f"v{self.version}\n".encode() if conflict == "local-tag" else b""), patch.object(finalizer, "github", side_effect=RuntimeError("transport failed") if conflict == "transport" else responses), patch.object(finalizer, "registry_version", side_effect=published):
                    with self.assertRaises((ValueError, RuntimeError)):
                        finalizer.check_available(self.version, self.root)
        with patch.object(finalizer, "capture", return_value=b""), patch.object(finalizer, "github", side_effect=[repo, [{"ref": f"refs/tags/v{self.version}0"}], []]), patch.object(finalizer, "registry_version", return_value=None) as registry:
            finalizer.check_available(self.version, self.root)
        self.assertEqual(registry.call_count, 1)

    def test_source_snapshot_covers_edits_untracked_deletions_and_ignored_outputs(self):
        root = self.root / "snapshot"
        root.mkdir()
        subprocess.run(["git", "init", "--quiet", root], check=True, capture_output=True)
        tracked = root / "tracked"
        tracked.write_text("one")
        (root / ".gitignore").write_text(".tmp/\n")
        subprocess.run(["git", "add", "."], cwd=root, check=True)
        subprocess.run(["git", "-c", "user.name=Release fixture", "-c", "user.email=fixture@example.invalid", "commit", "--quiet", "-m", "test: snapshot"], cwd=root, check=True)
        initial = finalizer.source_snapshot(root)
        ignored = root / ".tmp"
        ignored.mkdir()
        (ignored / "log").write_text("generated")
        self.assertEqual(finalizer.source_snapshot(root), initial)
        if os.name != "nt":
            link = root / "linked"
            link.symlink_to(tracked.name)
            with self.assertRaisesRegex(ValueError, "symlinks"):
                finalizer.source_snapshot(root)
            link.unlink()
        tracked.write_text("changed")
        self.assertNotEqual(finalizer.source_snapshot(root), initial)
        tracked.unlink()
        self.assertNotEqual(finalizer.source_snapshot(root), initial)
        tracked.write_text("one")
        self.assertEqual(finalizer.source_snapshot(root), initial)
        (root / "untracked").write_text("new source")
        self.assertNotEqual(finalizer.source_snapshot(root), initial)
        (root / "untracked").unlink()
        subprocess.run(["git", "-c", "user.name=Release fixture", "-c", "user.email=fixture@example.invalid", "commit", "--quiet", "--allow-empty", "-m", "test: changed revision"], cwd=root, check=True)
        self.assertNotEqual(finalizer.source_snapshot(root), initial)

    def test_unreleased_notes_allow_development_checks_but_never_release_promotion(self):
        path = self.root / "CHANGELOG.md"
        finalized = path.read_text()
        path.write_text("# Changelog\n\n## [Unreleased]\n\n- Development change\n")
        self.assertEqual(metadata.source_metadata(self.root, allow_unreleased=True)["notes"], "- Development change\n")
        with self.assertRaisesRegex(ValueError, "exactly one section"):
            metadata.source_metadata(self.root)
        with self.assertRaisesRegex(ValueError, "exactly one section"):
            metadata.seal_candidate(self.directory, self.channel, actions.REPOSITORY, self.revision, "123", self.root)
        path.write_text(finalized)
        self.meta["development"] = True
        (self.directory / "release.json").write_text(json.dumps(self.meta))
        metadata.write_checksums(self.directory)
        with self.assertRaisesRegex(ValueError, "Development-only packages"):
            self.validate()
        with patch.object(sys, "argv", ["release_actions.py", "publish", "--allow-unreleased"]), patch.object(actions, "publish_npm") as publish, self.assertRaises(SystemExit) as stopped, patch("sys.stderr", new=io.StringIO()):
            actions.main()
        self.assertEqual(stopped.exception.code, 1)
        publish.assert_not_called()

    def test_promotion_fences_run_identity_and_source(self):
        self.assertEqual(self.validate()["channel"], self.channel)
        for field, value in [("head_sha", "b" * 40), ("event", "pull_request"), ("head_branch", "foreign"), ("conclusion", "failure"), ("path", ".github/workflows/ci.yml")]:
            run = {**self.run, field: value}
            with self.subTest(field=field), self.assertRaises(ValueError):
                self.validate(run)
        run = {**self.run, "head_repository": {"full_name": "foreign/repo"}}
        with self.assertRaisesRegex(ValueError, "repository"):
            self.validate(run)

    def test_candidate_download_selects_only_the_successful_original_run_artifact(self):
        artifact = {"name": "release-candidate-bundle", "id": 456, "expired": False}
        runs = [(self.run, [artifact], True),
                (self.run, [{**artifact, "name": "release-candidate"}], True),
                ({**self.run, "id": 321}, [artifact], False),
                ({**self.run, "conclusion": "failure"}, [artifact], False),
                (self.run, [{**artifact, "expired": True}], False),
                (self.run, [artifact, {**artifact, "name": "release-candidate"}], False),
                (self.run, [{**artifact, "name": "ci-packages"}], False)]
        for run, artifacts, accepted in runs:
            with self.subTest(run=run["id"], artifacts=artifacts), patch.dict(os.environ, {"GITHUB_SHA": self.revision}), patch.object(actions, "github", side_effect=[run, {"artifacts": artifacts}]):
                if accepted:
                    self.assertEqual(actions.candidate_run("123")["candidate_artifact"], artifacts[0])
                else:
                    with self.assertRaises(ValueError):
                        actions.candidate_run("123")

    def test_candidate_rejects_additional_checksummed_npm_package(self):
        (self.directory / "extra.tgz").write_bytes(b"extra package")
        metadata.write_checksums(self.directory)
        with self.assertRaisesRegex(ValueError, "only the runtime"):
            metadata.check_candidate(self.directory, self.root)

    def test_changed_assets_and_rewritten_checksums_are_refused(self):
        notes = self.directory / "release-notes.md"
        notes.write_text("changed")
        with self.assertRaisesRegex(ValueError, "Checksum mismatch"):
            self.validate()
        metadata.write_checksums(self.directory)
        with self.assertRaisesRegex(ValueError, "Sealed candidate"):
            self.validate()

    def test_checksum_inventory_rejects_symlink_extra_and_path_escape(self):
        checksums = self.directory / "SHA256SUMS"
        original = checksums.read_text()
        checksums.write_text(original + "0" * 64 + "  ../foreign\n")
        with self.assertRaisesRegex(ValueError, "checksum"):
            metadata.check_checksums(self.directory)
        checksums.write_text(original)
        extra = self.directory / "unexpected.txt"
        extra.write_text("extra")
        with self.assertRaisesRegex(ValueError, "inventory"):
            metadata.check_checksums(self.directory)
        extra.unlink()
        notes = self.directory / "release-notes.md"
        original_notes = notes.read_text()
        notes.unlink()
        outside = Path(self.temp.name) / "notes"
        outside.write_text(original_notes)
        notes.symlink_to(outside)
        with self.assertRaisesRegex(ValueError, "Checksum mismatch"):
            metadata.check_checksums(self.directory)

    def test_preview_checks_sealed_channel_without_credentials_or_writes(self):
        with patch.object(actions, "validate", return_value=self.candidate), patch.object(actions, "find_release", return_value=None), patch.object(actions, "public_package", return_value=None), patch.object(actions, "check_channel") as channel, patch.object(actions, "command") as command, patch.object(actions, "npm_environment") as credentials, patch.object(actions, "github") as github, patch.object(actions, "summary"):
            actions.preview(self.directory, "123")
        self.assertEqual([call.args for call in channel.call_args_list],
                         [(name, self.channel, self.version) for name in metadata.PACKAGES.values()])
        command.assert_not_called()
        credentials.assert_not_called()
        github.assert_not_called()

    def test_only_npm_publisher_receives_github_oidc_request_environment(self):
        oidc = {"ACTIONS_ID_TOKEN_REQUEST_URL": "https://example.invalid",
                "ACTIONS_ID_TOKEN_REQUEST_TOKEN": "fake-oidc-request-token"}
        inherited = {"NPM_STAGE_TOKEN": "stage-token", "NPM_TOKEN": "other-token",
                     "NODE_AUTH_TOKEN": "inherited", "NPM_ID_TOKEN": "fake-npm-id-token",
                     "GH_TOKEN": "github", "NPM_CONFIG_REGISTRY": "https://foreign.invalid"}
        with patch.dict(os.environ, {**oidc, **inherited}):
            for mode in ("public", "publish"):
                with actions.npm_environment(mode) as env:
                    for name, value in oidc.items():
                        self.assertEqual(env.get(name), value if mode == "publish" else None)
                    self.assertTrue(inherited.keys().isdisjoint(env))
                    config = Path(env["npm_config_userconfig"]).read_text()
                    self.assertIn(actions.REGISTRY, config)
                    for secret in (*oidc.values(), *inherited.values()):
                        self.assertNotIn(secret, config)

    def test_legacy_secret_cannot_replace_missing_oidc(self):
        with patch.dict(os.environ, {"NPM_STAGE_TOKEN": "unused",
                                     "ACTIONS_ID_TOKEN_REQUEST_TOKEN": "",
                                     "ACTIONS_ID_TOKEN_REQUEST_URL": "https://example.invalid"}):
            with self.assertRaisesRegex(ValueError, "id-token: write"), actions.npm_environment("publish"):
                self.fail("Publishing started without OIDC")

    def test_selected_release_operation_is_bound_to_the_actual_event_and_checkout(self):
        event = self.root / "event.json"
        event.write_text(json.dumps({"inputs": {"operation": "publish", "candidate_run_id": "123"}}))
        env = {"GITHUB_ACTIONS": "true", "GITHUB_EVENT_NAME": "workflow_dispatch",
               "GITHUB_REPOSITORY": actions.REPOSITORY, "GITHUB_REF": "refs/heads/main",
               "GITHUB_SHA": self.revision, "EXPECTED_RELEASE_REVISION": "",
               "GITHUB_WORKFLOW_REF": f"{actions.REPOSITORY}/.github/workflows/release-publish.yml@refs/heads/main",
               "GITHUB_EVENT_PATH": str(event)}
        with patch.dict(os.environ, env), patch.object(actions, "command", return_value=self.revision):
            self.assertEqual(actions.verify_workflow("publish", "123"), self.revision)
            for operation, selected, error in (("finalize", "123", "dispatch selection"),
                                               ("publish", "456", "candidate differs"),
                                               ("prepare", "", "outside its selected workflow")):
                with self.subTest(operation=operation, selected=selected), self.assertRaisesRegex(ValueError, error):
                    actions.verify_workflow(operation, selected)
        with patch.dict(os.environ, env), patch.object(actions, "command", return_value="b" * 40):
            with self.assertRaisesRegex(ValueError, "Checkout differs"):
                actions.verify_workflow("publish", "123")

    def test_prepare_checks_source_without_publishing_credentials(self):
        def fake_github(path, *, missing=False):
            if path == "":
                return {"full_name": actions.REPOSITORY}
            if missing and path.startswith("git/ref/tags/"):
                return None
            raise AssertionError(f"Unexpected GitHub call: {path}")

        with patch.object(actions, "actions_context", return_value=self.revision), patch.object(actions, "github", side_effect=fake_github), patch.object(actions, "check_tag", return_value=False) as tag, patch.object(actions, "github_list", return_value=[]), patch.object(actions, "registry_version", return_value=None), patch.object(actions, "command") as npm, patch.object(actions, "request") as exchange, patch.object(actions, "output"), patch.object(actions, "summary"):
            actions.prepare(pre_release=self.prerelease)
            tag.assert_called_once_with("v" + self.version, self.revision)
            npm.assert_not_called()
            exchange.assert_not_called()

    def test_check_rejects_conflicting_public_bytes_without_mutation(self):
        entry = self.meta["runtime"]
        foreign = {"name": entry["name"], "version": self.version, "dist": {"integrity": "foreign"}}
        with self.registry_clock() as sleep, patch.object(actions, "validate", return_value=self.candidate), patch.object(actions, "check_candidate", return_value=self.meta), patch.object(actions, "registry_version", return_value=foreign), patch.object(actions, "verify_public") as install, patch.object(actions, "github") as github, patch.object(actions, "command") as command:
            with self.assertRaisesRegex(ValueError, "conflict"):
                actions.check_publication(self.directory, "123")
        sleep.assert_not_called()
        install.assert_not_called()
        github.assert_not_called()
        command.assert_not_called()

    def test_trusted_publish_uploads_the_exact_tarball_once(self):
        entry = self.meta["runtime"]
        tarball = self.directory / entry["tarball"]
        receipt = self.publish_receipt()
        env = {"npm_config_userconfig": str(self.root / "npmrc")}
        reply = json.dumps({entry["name"]: receipt})
        with patch.object(actions, "command", return_value=reply) as npm, patch.object(actions, "summary") as summary:
            actions.publish_package(entry, tarball, "next", env)
        npm.assert_called_once_with(
            ["npm", "publish", tarball, "--ignore-scripts", "--access=public",
             "--tag=next", "--json", f"--registry={actions.REGISTRY}"],
            env=env, cwd=self.root,
        )
        messages = [call.args[0] for call in summary.call_args_list]
        self.assertIn(metadata.sha256(tarball), messages[0])
        self.assertIn(entry["name"], messages[1])

    def test_trusted_publish_refuses_malformed_or_conflicting_acknowledgements(self):
        entry = self.meta["runtime"]
        env = {"npm_config_userconfig": str(self.root / "npmrc")}
        for field, value in (("name", "foreign"), ("version", "9.9.9"),
                             ("integrity", "foreign")):
            reply = json.dumps({**self.publish_receipt(), field: value})
            with self.subTest(field=field), patch.object(actions, "command", return_value=reply) as npm, patch.object(actions, "summary") as summary:
                with self.assertRaisesRegex(ValueError, "Check Trusted Publisher settings"):
                    actions.publish_package(entry, self.directory / entry["tarball"], "next", env)
                npm.assert_called_once()
                summary.assert_called_once()

    def test_publish_does_not_repeat_uncertain_upload(self):
        failed = actions.CommandError(["npm", "publish"], 1, "E409")
        env = {"npm_config_userconfig": str(self.root / "npmrc")}
        with patch.object(actions, "validate", return_value=self.candidate), patch.object(actions, "check_registry_selection", return_value=dict.fromkeys(metadata.PACKAGES)), patch.object(actions, "find_release", return_value=None), patch.object(actions, "npm_environment") as credentials, patch.object(actions, "command", side_effect=failed) as npm, patch.object(actions, "summary"), patch.object(actions, "draft_release") as draft:
            credentials.return_value.__enter__.return_value = env
            with self.assertRaisesRegex(ValueError, "E409.*Check Trusted Publisher settings"):
                actions.publish_npm(self.directory, "123")
        self.assertEqual([call.args[0][2].name for call in npm.call_args_list],
                         [self.meta[key]["tarball"] for key in metadata.PACKAGES])
        draft.assert_not_called()

    def test_conflicting_public_version_stops_before_draft_or_upload(self):
        with patch.object(actions, "validate", return_value=self.candidate), patch.object(actions, "check_candidate", return_value=self.meta), patch.object(actions, "registry_version", return_value={"name": metadata.PACKAGES["runtime"], "version": self.version, "dist": {"integrity": "foreign"}}), patch.object(actions, "draft_release") as draft:
            with self.assertRaisesRegex(ValueError, "conflict"):
                actions.publish_npm(self.directory, "123")
            draft.assert_not_called()

    def test_publish_skips_public_versions_and_preserves_legacy_receipts(self):
        for public, receipt in (({}, set()), (None, {"runtime"})):
            with self.subTest(public=public, receipt=receipt), patch.object(actions, "validate", return_value=self.candidate), patch.object(actions, "check_registry_selection", return_value={"runtime": public}), patch.object(actions, "find_release", return_value={"draft": True, "_accepted_npm_packages": receipt}), patch.object(actions, "npm_environment"), patch.object(actions, "publish_package") as publish, patch.object(actions, "summary"):
                actions.publish_npm(self.directory, "123")
            publish.assert_not_called()

    def test_foreign_release_and_assets_are_preserved(self):
        with patch.object(actions, "check_tag"), patch.object(actions, "github", return_value=[{**self.draft(), "body": "foreign"}]), patch.object(actions, "upload_release_asset") as mutation:
            with self.assertRaisesRegex(ValueError, "foreign/modified"):
                actions.draft_release(self.directory, self.candidate)
            mutation.assert_not_called()
        release = self.draft()
        with patch.object(actions, "check_tag"), patch.object(actions, "github", side_effect=[[release], [{"name": "foreign.txt"}]]), patch.object(actions, "upload_release_asset") as mutation:
            with self.assertRaisesRegex(ValueError, "foreign/duplicate"):
                actions.draft_release(self.directory, self.candidate)
            mutation.assert_not_called()

    def test_local_process_cannot_select_a_write_operation(self):
        with patch.dict(os.environ, {"GITHUB_ACTIONS": "false"}):
            with self.assertRaisesRegex(ValueError, "manual GitHub"):
                actions.verify_workflow("publish", "123")

    def test_repository_api_uses_the_canonical_path(self):
        with patch.dict(os.environ, {"GH_TOKEN": "fake"}), patch.object(actions, "request", return_value={}) as api:
            actions.github("")
            self.assertEqual(api.call_args.args[0], f"https://api.github.com/repos/{actions.REPOSITORY}")

    def test_newer_npm_channel_stops_before_draft_or_upload(self):
        with patch.object(actions, "validate", return_value=self.candidate), patch.object(actions, "check_candidate", return_value=self.meta), patch.object(actions, "public_package", return_value=None), patch.object(actions, "request", return_value={self.channel: "99.0.0-beta.1"}), patch.object(actions, "draft_release") as draft, patch.object(actions, "command") as mutation:
            with self.assertRaisesRegex(ValueError, "backwards"):
                actions.publish_npm(self.directory, "123")
            draft.assert_not_called()
            mutation.assert_not_called()

    def test_existing_tag_is_revalidated_by_commit_including_annotated_tags(self):
        with patch.object(actions, "github", side_effect=[{"object": {"type": "tag", "sha": "c" * 40}}, {"object": {"type": "commit", "sha": self.revision}}]):
            actions.check_tag("v" + self.version, self.revision)
        with patch.object(actions, "github", return_value={"object": {"type": "commit", "sha": "b" * 40}}):
            with self.assertRaisesRegex(ValueError, "not be moved"):
                actions.check_tag("v" + self.version, self.revision)

    def test_matching_draft_assets_are_not_uploaded_again(self):
        release = self.draft()
        assets = [{"name": p.name, "digest": "sha256:" + metadata.sha256(p)} for p in self.directory.iterdir()]
        with patch.object(actions, "check_tag"), patch.object(actions, "github", side_effect=[[release], assets]) as api, patch.object(actions, "upload_release_asset") as mutation:
            actions.draft_release(self.directory, self.candidate)
            mutation.assert_not_called()
            self.assertEqual(api.call_args_list[0].args[0], "releases?per_page=100&page=1")
        assets[0]["digest"] = "sha256:" + "0" * 64
        with patch.object(actions, "check_tag"), patch.object(actions, "github", side_effect=[[release], assets]), patch.object(actions, "upload_release_asset") as mutation:
            with self.assertRaisesRegex(ValueError, "differs"):
                actions.draft_release(self.directory, self.candidate)
            mutation.assert_not_called()

    def test_empty_retry_draft_is_preserved_and_populated_original_is_reused(self):
        original, duplicate = self.draft(1), self.draft(2)
        assets = [{"name": p.name, "digest": "sha256:" + metadata.sha256(p)} for p in self.directory.iterdir()]
        with patch.object(actions, "check_tag"), patch.object(actions, "github", side_effect=[[duplicate, original], [], assets]) as api, patch.object(actions, "upload_release_asset") as upload, patch.object(actions, "summary"):
            self.assertEqual(actions.draft_release(self.directory, self.candidate)["id"], 1)
            upload.assert_not_called()
            self.assertTrue(all(not c.kwargs.get("method") for c in api.call_args_list))

    def test_partial_draft_uploads_missing_assets_only_to_its_exact_id(self):
        release = self.draft(17)
        present = self.directory / "release.json"
        assets = [{"name": present.name, "digest": "sha256:" + metadata.sha256(present)}]
        with patch.object(actions, "check_tag"), patch.object(actions, "github", side_effect=[[release], assets]), patch.object(actions, "upload_release_asset") as upload:
            actions.draft_release(self.directory, self.candidate)
        self.assertEqual({c.args[1].name for c in upload.call_args_list}, {p.name for p in self.directory.iterdir()} - {present.name})
        self.assertTrue(all(c.args[0] == 17 for c in upload.call_args_list))

    def test_multiple_populated_drafts_are_preserved_without_any_write(self):
        asset = {"name": "release.json", "digest": "sha256:" + metadata.sha256(self.directory / "release.json")}
        with patch.object(actions, "check_tag"), patch.object(actions, "github", side_effect=[[self.draft(1), self.draft(2)], [asset], [asset]]) as api, patch.object(actions, "upload_release_asset") as upload:
            with self.assertRaisesRegex(ValueError, "Multiple populated"):
                actions.draft_release(self.directory, self.candidate)
            upload.assert_not_called()
            self.assertTrue(all(not c.kwargs.get("method") for c in api.call_args_list))

    def test_release_listing_paginates_before_creating_any_draft(self):
        others = [{"tag_name": f"other-{i}"} for i in range(100)]
        release = self.draft()
        assets = [{"name": p.name, "digest": "sha256:" + metadata.sha256(p)} for p in self.directory.iterdir()]
        with patch.object(actions, "check_tag"), patch.object(actions, "github", side_effect=[others, [release], assets]) as api, patch.object(actions, "upload_release_asset") as upload:
            actions.draft_release(self.directory, self.candidate)
            upload.assert_not_called()
            self.assertEqual(api.call_args_list[1].args[0], "releases?per_page=100&page=2")

    def test_asset_upload_uses_binary_bytes_and_verifies_returned_digest(self):
        path = self.directory / "release.json"
        asset = {"name": path.name, "digest": "sha256:" + metadata.sha256(path)}
        with patch.dict(os.environ, {"GH_TOKEN": "fake"}), patch.object(actions, "request", return_value=asset) as api:
            actions.upload_release_asset(17, path)
        self.assertEqual(api.call_args.args[0], f"https://uploads.github.com/repos/{actions.REPOSITORY}/releases/17/assets?name=release.json")
        self.assertEqual(api.call_args.kwargs["payload"], path.read_bytes())

    def test_recovery_is_always_enabled_for_an_older_source(self):
        newer = "b" * 40
        artifact = {"artifacts": [{"name": "release-candidate", "expired": False}]}
        with patch.dict(os.environ, {"GITHUB_SHA": newer}), patch.object(actions, "github", side_effect=[self.run, artifact]), patch.object(actions, "check_recovery_source") as check:
            self.assertEqual(actions.candidate_run("123")["head_sha"], self.revision)
            check.assert_called_once_with(self.revision, newer)
        with patch.dict(os.environ, {"GITHUB_SHA": newer}), patch.object(actions, "github", return_value=self.run), patch.object(actions, "check_recovery_source", side_effect=ValueError("allowlisted")) as check:
            with self.assertRaisesRegex(ValueError, "allowlisted"):
                actions.candidate_run("123")
            check.assert_called_once_with(self.revision, newer)

    def test_candidate_run_accepts_release_all_run_id_and_resolves_prepare_child(self):
        parent = {**self.run, "id": 999, "path": ".github/workflows/release-all.yml", "conclusion": "failure"}
        child = {**self.run, "id": 123, "display_title": "Prepare Release [release-999-prepare]"}
        artifact = {"name": "release-candidate-bundle", "id": 456, "expired": False}
        with patch.dict(os.environ, {"GITHUB_SHA": self.revision}), patch.object(actions, "github", side_effect=[parent, {"workflow_runs": [child]}, {"artifacts": [artifact]}]):
            resolved = actions.candidate_run("999")
        self.assertEqual(resolved["id"], 123)
        self.assertEqual(resolved["resolved_from_run_id"], "999")
        self.assertEqual(resolved["candidate_artifact"], artifact)
        # Release All runs that did not prepare a candidate or whose child failed are refused.
        for children, pattern in [
            ([], "did not prepare a candidate"),
            ([child, {**child, "id": 124}], "Multiple Prepare Release runs"),
            ([{**child, "conclusion": "failure"}], "successful manual"),
        ]:
            with self.subTest(pattern=pattern), patch.dict(os.environ, {"GITHUB_SHA": self.revision}), patch.object(actions, "github", side_effect=[parent, {"workflow_runs": children}]):
                with self.assertRaisesRegex(ValueError, pattern):
                    actions.candidate_run("999")
        # validate() accepts the Release All ID and validates against the resolved Prepare Release ID.
        with patch.object(actions, "actions_context", return_value=self.revision), patch.object(actions, "candidate_run", return_value={**child, "resolved_from_run_id": "999"}), patch.object(actions, "validate_promotion", side_effect=lambda *args: metadata.validate_promotion(*args, root=self.root)):
            self.assertEqual(actions.validate(self.directory, "999")["run_id"], "123")

    def test_recovery_allows_only_unchanged_payloads_in_a_descendant_checkout(self):
        def git(*args):
            return subprocess.check_output(["git", *args], cwd=self.root, stderr=subprocess.PIPE, text=True).strip()

        git("init", "-q")
        git("config", "user.name", "Release fixture")
        git("config", "user.email", "fixture@example.invalid")
        git("add", ".")
        git("commit", "-qm", "fixture: candidate")
        original = git("rev-parse", "HEAD")
        path = self.root / "docs/release.md"
        path.parent.mkdir(exist_ok=True)
        path.write_text("release repair\n")
        fixture = self.root / "tests/integration.rs"
        fixture.parent.mkdir(exist_ok=True)
        fixture.write_text("// isolated integration fixture\n")
        git("add", ".")
        git("commit", "-qm", "fixture: tooling repair")
        tooling = git("rev-parse", "HEAD")
        with patch.object(actions, "REPO", self.root), patch.object(actions, "command", wraps=lambda argv, **kw: subprocess.check_output(argv, cwd=self.root, text=not kw.get("binary", False), stderr=subprocess.PIPE)), patch.object(actions, "summary"):
            actions.check_recovery_source(original, tooling)
            for relative in ["Cargo.toml", "packages/runtime/README.md", "plugins/chatgpt/mcp.json", "CHANGELOG.md", "src/main.rs", "tests/runtime.rs"]:
                with self.subTest(path=relative):
                    target = self.root / relative
                    target.parent.mkdir(parents=True, exist_ok=True)
                    original_bytes = target.read_bytes() if target.exists() else None
                    target.write_bytes((original_bytes or b"") + b"\nchanged\n")
                    git("add", ".")
                    git("commit", "-qm", "fixture: changed payload")
                    with self.assertRaisesRegex(ValueError, "allowlisted"):
                        actions.check_recovery_source(original, git("rev-parse", "HEAD"))
                    if original_bytes is None:
                        target.unlink()
                    else:
                        target.write_bytes(original_bytes)
                    git("add", ".")
                    git("commit", "-qm", "fixture: restore payload")
            with self.assertRaisesRegex(ValueError, "checkout differs"):
                actions.check_recovery_source(original, tooling)

    def test_http_binary_upload_and_sanitized_failure_context(self):
        received = {}

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *_args):
                pass

            def do_POST(self):
                if self.path.endswith("/empty"):
                    self.send_response(204)
                    self.end_headers()
                    return
                received["content_type"] = self.headers["Content-Type"]
                received["body"] = self.rfile.read(int(self.headers["Content-Length"]))
                self.send_response(200)
                self.end_headers()
                self.wfile.write(b'{"uploaded":true}')

            def do_GET(self):
                self.send_response(404)
                self.end_headers()
                self.wfile.write(b'fake-private-server-response')

        server = HTTPServer(("127.0.0.1", 0), Handler)
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            url = f"http://127.0.0.1:{server.server_port}/fixture"
            payload = b"\x00binary\xff\x00"
            self.assertEqual(self.real_request(url, token="fake-fixture-token", method="POST", payload=payload), {"uploaded": True})
            self.assertEqual(received, {"content_type": "application/octet-stream", "body": payload})
            self.assertIsNone(self.real_request(url + "/empty", token="fake-fixture-token", method="POST"))
            with self.assertRaisesRegex(RuntimeError, "Release asset download failed with HTTP 404") as error:
                self.real_request(url, token="fake-fixture-token", context="Release asset download")
            self.assertNotIn("fake-private", str(error.exception))
            self.assertNotIn("fake-fixture-token", str(error.exception))
            with patch.object(actions, "urlopen", side_effect=actions.URLError("fake-private-signed-url")):
                with self.assertRaisesRegex(RuntimeError, "transport failed") as error:
                    self.real_request(url)
            self.assertNotIn("fake-private", str(error.exception))
        finally:
            server.shutdown()
            server.server_close()
            thread.join()

    def test_finalization_requires_public_tarball_and_channel_before_any_write(self):
        with patch.object(actions, "validate", return_value=self.candidate), patch.object(actions, "wait_for_public_versions"), patch.object(actions, "verify_public_bytes", side_effect=ValueError("conflicting bytes")), patch.object(actions, "github") as mutation, patch.object(actions, "command") as commands:
            with self.assertRaisesRegex(ValueError, "conflicting bytes"):
                actions.finalize(self.directory, "123")
            mutation.assert_not_called()
            commands.assert_not_called()
        with patch.object(actions, "validate", return_value=self.candidate), patch.object(actions, "wait_for_public_versions"), patch.object(actions, "verify_public_bytes") as verify, patch.object(actions, "draft_release", return_value={"id": 1, "draft": True}), patch.object(actions, "check_tag", return_value=True), patch.object(actions, "github") as mutation, patch.object(actions, "command") as commands, patch.object(actions, "summary"):
            actions.finalize(self.directory, "123")
        verify.assert_called_once_with(self.directory, self.meta, channel=self.channel)
        commands.assert_not_called()
        mutation.assert_called_once_with("releases/1", method="PATCH", payload={"draft": False, "make_latest": "false" if self.prerelease else "true"})

    def test_authenticated_redirect_cannot_forward_a_token(self):
        with self.assertRaisesRegex(RuntimeError, "redirects"):
            actions.NoCredentialRedirect().redirect_request(None, None, 302, "redirect", {}, "https://foreign.invalid")

    def test_check_waits_read_only_and_verifies_the_published_release(self):
        pending = {name: 2 for name in metadata.PACKAGES.values()}

        def lookup(entry):
            if pending[entry["name"]]:
                pending[entry["name"]] -= 1
                return None
            return {"dist": {"integrity": entry["integrity"]}}

        release = {**self.draft(), "draft": False, "_assets": [{"name": p.name} for p in self.directory.iterdir()]}
        with self.registry_clock() as sleep, patch.object(actions, "validate", return_value=self.candidate), patch.object(actions, "check_candidate", return_value=self.meta), patch.object(actions, "public_package", side_effect=lookup), patch.object(actions, "check_channel", return_value={self.channel: self.version}), patch.object(actions, "verify_public") as install, patch.object(actions, "find_release", return_value=release), patch.object(actions, "check_tag", return_value=True), patch.object(actions, "github") as mutation, patch.object(actions, "command") as command, patch.object(actions, "summary") as summary:
            actions.check_publication(self.directory, "123")
        self.assertEqual(sleep.call_count, 2)
        install.assert_called_once_with(self.directory, channel=self.channel)
        mutation.assert_not_called()
        command.assert_not_called()
        self.assertIn("Public verification passed", summary.call_args.args[0])

    def test_check_timeout_never_republishes_or_completes_github(self):
        with self.registry_clock() as sleep, patch.object(actions, "validate", return_value=self.candidate), patch.object(actions, "check_candidate", return_value=self.meta), patch.object(actions, "public_package", return_value=None), patch.object(actions, "check_channel", return_value={}), patch.object(actions, "verify_public") as install, patch.object(actions, "find_release") as release, patch.object(actions, "github") as mutation, patch.object(actions, "command") as command, patch.object(actions, "summary"):
            with self.assertRaisesRegex(ValueError, "rerun Check Release only"):
                actions.check_publication(self.directory, "123")
        self.assertEqual(sum(call.args[0] for call in sleep.call_args_list), actions.REGISTRY_METADATA_TIMEOUT)
        install.assert_not_called()
        release.assert_not_called()
        mutation.assert_not_called()
        command.assert_not_called()

    def public_download(self, url, **_kwargs):
        for entry in self.meta.values():
            if not isinstance(entry, dict):
                continue
            tarball = f"{actions.REGISTRY}/{entry['name']}/-/{entry['tarball']}"
            if url == f"{actions.REGISTRY}/{entry['name']}/{self.version}":
                return {**entry, "dist": {"integrity": entry["integrity"], "tarball": tarball}}
            if url == tarball:
                return (self.directory / entry["tarball"]).read_bytes()
        raise AssertionError("Unexpected public request")

    def test_public_install_retries_etarget_with_fresh_state_and_no_credentials(self):
        installs, commands = [], []
        before = {p.name: p.read_bytes() for p in self.directory.iterdir()}
        credentials = {key: "fake-private-value" for key in ("GH_TOKEN", "GITHUB_TOKEN", "NODE_AUTH_TOKEN", "NPM_TOKEN", "NPM_STAGE_TOKEN", "NPM_ID_TOKEN", "ACTIONS_ID_TOKEN_REQUEST_TOKEN", "ACTIONS_ID_TOKEN_REQUEST_URL")}

        def run(argv, **kwargs):
            commands.append(argv)
            env, root = kwargs["env"], Path(kwargs["cwd"])
            self.assertTrue(all(key not in env for key in credentials))
            self.assertEqual(env["HOME"], str(root))
            for key in ("AJR_STATE_DIR", "CODEX_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME"):
                self.assertTrue(Path(env[key]).is_relative_to(root))
            if argv[:2] == ["npm", "install"]:
                cache = Path(env["npm_config_cache"])
                for old_root, old_cache in installs:
                    self.assertNotEqual((root, cache), (old_root, old_cache))
                    self.assertFalse(old_root.exists())
                    self.assertFalse(old_cache.exists())
                self.assertIn("--prefer-online", argv)
                self.assertIn("--ignore-scripts", argv)
                self.assertEqual(argv[-1:], [f"{name}@{self.version}" for name in metadata.PACKAGES.values()])
                installs.append((root, cache))
                (root / "partial-install").touch()
                cache.mkdir(parents=True)
                (cache / "stale-metadata").touch()
                if len(installs) == 1:
                    return subprocess.CompletedProcess(argv, 1, "", "npm error code ETARGET\nfake-private-value")
            return subprocess.CompletedProcess(argv, 0, f"agent-job-relay {self.version}\n" if "--version" in argv else "", "")

        with self.registry_clock() as sleep, patch.dict(os.environ, credentials), patch.object(actions, "request", side_effect=self.public_download), patch.object(actions.subprocess, "run", side_effect=run), patch.object(actions, "github") as github, patch.object(actions, "summary"):
            actions.verify_public(self.directory)
        self.assertEqual(len(installs), 2)
        self.assertEqual(len(commands), 3)
        self.assertEqual(sleep.call_count, 1)
        self.assertTrue(all(not path.exists() for pair in installs for path in pair))
        github.assert_not_called()
        self.assertEqual(before, {p.name: p.read_bytes() for p in self.directory.iterdir()})

    def test_public_install_etarget_timeout_never_mutates_publication(self):
        def run(argv, **_kwargs):
            self.assertEqual(argv[:2], ["npm", "install"])
            return subprocess.CompletedProcess(argv, 1, "", "npm error code ETARGET")

        with self.registry_clock() as sleep, patch.object(actions, "request", side_effect=self.public_download), patch.object(actions.subprocess, "run", side_effect=run), patch.object(actions, "github") as github, patch.object(actions, "summary"):
            with self.assertRaisesRegex(ValueError, "clean npm installation.*ETARGET.*rerun Check Release only"):
                actions.verify_public(self.directory)
        self.assertEqual(sum(call.args[0] for call in sleep.call_args_list), 120)
        github.assert_not_called()

    def test_public_install_permanent_errors_stop_immediately_without_logging_output(self):
        for code in ("E401", "E403", "EINTEGRITY", None):
            error = f"npm error code {code}\n" if code else ""
            result = subprocess.CompletedProcess([], 1, "fake-private-stdout", error + "fake-private-stderr")
            with self.subTest(code=code), self.registry_clock() as sleep, patch.object(actions, "request", side_effect=self.public_download), patch.object(actions.subprocess, "run", return_value=result) as run, patch.object(actions, "summary"):
                with self.assertRaises(actions.CommandError) as failure:
                    actions.verify_public(self.directory)
                self.assertEqual(failure.exception.npm_code, code)
                self.assertNotIn("fake-private", str(failure.exception))
                run.assert_called_once()
                sleep.assert_not_called()

    def test_public_native_version_failure_is_not_retried(self):
        def run(argv, **_kwargs):
            if "--version" in argv:
                return subprocess.CompletedProcess(argv, 0, "wrong version", "")
            return subprocess.CompletedProcess(argv, 0, "", "")

        with self.registry_clock() as sleep, patch.object(actions, "request", side_effect=self.public_download), patch.object(actions.subprocess, "run", side_effect=run) as commands, patch.object(actions, "summary"):
            with self.assertRaises((ValueError, actions.CommandError)):
                actions.verify_public(self.directory)
            self.assertEqual(sum(call.args[0][:2] == ["npm", "install"] for call in commands.call_args_list), 1)
            sleep.assert_not_called()

    def test_public_tarball_conflict_stops_before_install_without_retry(self):
        def download(url, **kwargs):
            return b"foreign bytes" if kwargs.get("binary") else self.public_download(url)

        with self.registry_clock() as sleep, patch.object(actions, "request", side_effect=download), patch.object(actions, "command") as command:
            with self.assertRaisesRegex(ValueError, "Public tarball bytes differ"):
                actions.verify_public(self.directory)
            sleep.assert_not_called()
            command.assert_not_called()

    def test_tarball_propagation_retries_only_the_missing_download(self):
        delayed = self.meta["runtime"]["tarball"]
        attempts = {self.meta[key]["tarball"]: 0 for key in metadata.PACKAGES}

        def download(url, **kwargs):
            if kwargs.get("binary"):
                name = url.rsplit("/", 1)[1]
                attempts[name] += 1
                if name == delayed and attempts[name] == 1:
                    self.assertTrue(kwargs["missing"])
                    return None
            return self.public_download(url)

        def channel(*_args):
            self.assertEqual(attempts[delayed], 2)
            return {self.channel: self.version}

        with self.registry_clock() as sleep, patch.object(actions, "request", side_effect=download), patch.object(actions, "check_channel", side_effect=channel) as tags, patch.object(actions, "summary"):
            actions.verify_public_bytes(self.directory, self.meta, channel=self.channel)
        sleep.assert_called_once_with(5)
        self.assertEqual(tags.call_count, 1)

    def test_missing_tarball_times_out_before_creating_a_github_release(self):
        def download(url, **kwargs):
            if kwargs.get("binary") and url.endswith(self.meta["runtime"]["tarball"]):
                self.assertTrue(kwargs["missing"])
                return None
            return self.public_download(url)

        with self.registry_clock() as sleep, patch.object(actions, "request", side_effect=download), patch.object(actions, "validate", return_value=self.candidate), patch.object(actions, "wait_for_public_versions"), patch.object(actions, "draft_release") as draft, patch.object(actions, "summary"):
            with self.assertRaisesRegex(ValueError, "Timed out waiting for public npm tarball for agent-job-relay-runtime"):
                actions.finalize(self.directory, "123")
        self.assertEqual(sum(call.args[0] for call in sleep.call_args_list), 120)
        draft.assert_not_called()

    def test_receipt_is_bound_to_candidate_bytes_and_actual_publisher_run(self):
        receipt = {**actions.receipt_fields(self.candidate, "runtime"), "publisher_run_id": "456", "publisher_run_attempt": "1", "publisher_revision": self.revision}
        run = {**self.run, "id": 456, "path": ".github/workflows/release-publish.yml", "run_attempt": 1, "conclusion": "failure"}
        name = "npm-publish-receipt-456-1-runtime.json"
        match = actions.RECEIPT_NAME.fullmatch(name)

        def asset(data):
            return {"name": name, "id": 7, "size": len(data), "digest": "sha256:" + actions.hashlib.sha256(data).hexdigest()}

        data = json.dumps(receipt).encode()
        with patch.object(actions, "command", return_value=data), patch.object(actions, "github", return_value=run):
            self.assertEqual(actions.verify_release_assets(self.directory, [asset(data)], self.candidate), {"runtime"})
        other_channel = "latest" if self.channel == "next" else "next"
        for field, value in [("candidate_run_id", "999"), ("tarball_sha256", "0" * 64), ("channel", other_channel), ("package_name", "foreign")]:
            foreign = json.dumps({**receipt, field: value}).encode()
            with self.subTest(field=field), patch.object(actions, "command", return_value=foreign), patch.object(actions, "github") as github:
                with self.assertRaisesRegex(ValueError, "sealed candidate"):
                    actions.read_receipt(asset(foreign), self.candidate, match)
                github.assert_not_called()
        with patch.object(actions, "command", return_value=data), patch.object(actions, "github", return_value={**run, "path": ".github/workflows/release-all.yml"}):
            with self.assertRaisesRegex(ValueError, "publishing workflow"):
                actions.read_receipt(asset(data), self.candidate, match)

    def test_completed_publication_is_idempotent_without_any_remote_write(self):
        with patch.object(actions, "validate", return_value=self.candidate), patch.object(actions, "wait_for_public_versions"), patch.object(actions, "verify_public_bytes"), patch.object(actions, "draft_release", return_value={**self.draft(), "draft": False}), patch.object(actions, "check_tag", return_value=True), patch.object(actions, "command") as command, patch.object(actions, "github") as github, patch.object(actions, "summary"):
            actions.finalize(self.directory, "123")
        command.assert_not_called()
        github.assert_not_called()

    def child(self, step="preview", **overrides):
        filename, name = pipeline.WORKFLOWS[step]
        return {**self.run, "id": 456, "path": ".github/workflows/" + filename, "display_title": f"{name} [release-789-{step}]", "run_attempt": 1, **overrides}

    def test_pipeline_lost_dispatch_response_recovers_exact_child_without_second_post(self):
        posts = []
        created = False
        child = self.child()

        def api(path, **kwargs):
            nonlocal created
            if path == "git/ref/heads/main":
                return {"object": {"sha": self.revision}}
            if "/dispatches" in path:
                posts.append((path, kwargs["payload"]))
                created = True
                raise RuntimeError("dispatch response lost")
            if "/runs?" in path:
                return {"workflow_runs": [child] if created else []}
            self.assertEqual(path, "actions/runs/456")
            return child

        with patch.dict(os.environ, {"GITHUB_RUN_ID": "789"}), patch.object(pipeline, "github", side_effect=api), patch.object(pipeline, "output"), patch.object(pipeline, "summary"):
            self.assertEqual(pipeline.dispatch_and_wait("preview", {"candidate_run_id": "123", "operation": "preview"}, self.revision), "456")
        self.assertEqual(len(posts), 1)
        self.assertEqual(posts[0][0], "actions/workflows/release-publish.yml/dispatches")
        self.assertEqual(posts[0][1]["inputs"]["expected_revision"], self.revision)
        self.assertEqual(posts[0][1]["inputs"]["pipeline_key"], "release-789-preview")

    def test_pipeline_initial_metadata_settles_without_dispatching_twice(self):
        posts = []
        snapshots = iter([
            None,  # The dispatched ID is temporarily absent (HTTP 404).
            self.child("preview", display_title="Publish Release", status="queued", conclusion=None),
            self.child("preview", head_repository=None, status="queued", conclusion=None),
            self.child("preview", status="in_progress", conclusion=None),
            self.child("preview"),
        ])

        def api(path, **kwargs):
            if path == "git/ref/heads/main":
                return {"object": {"sha": self.revision}}
            if "/runs?" in path:
                return {"workflow_runs": []}
            if kwargs.get("method") == "POST":
                posts.append(path)
                return {"workflow_run_id": 456}
            self.assertEqual(path, "actions/runs/456")
            self.assertTrue(kwargs.get("missing"))
            return next(snapshots)

        with self.registry_clock() as sleep, patch.dict(os.environ, {"GITHUB_RUN_ID": "789"}), patch.object(pipeline, "github", side_effect=api), patch.object(pipeline, "output"), patch.object(pipeline, "summary"):
            self.assertEqual(pipeline.dispatch_and_wait("preview", {"candidate_run_id": "123", "operation": "preview"}, self.revision), "456")
        self.assertEqual(posts, ["actions/workflows/release-publish.yml/dispatches"])
        self.assertGreater(sum(call.args[0] for call in sleep.call_args_list), 0)

    def test_pipeline_missing_child_wait_is_bounded_without_redispatch(self):
        posts = []

        def api(path, **kwargs):
            if path == "git/ref/heads/main":
                return {"object": {"sha": self.revision}}
            if "/runs?" in path:
                return {"workflow_runs": []}
            if kwargs.get("method") == "POST":
                posts.append(path)
                return {"workflow_run_id": 456}
            self.assertEqual(path, "actions/runs/456")
            self.assertTrue(kwargs.get("missing"))
            return None

        with self.registry_clock() as sleep, patch.dict(os.environ, {"GITHUB_RUN_ID": "789"}), patch.object(pipeline, "github", side_effect=api), patch.object(pipeline, "output"), patch.object(pipeline, "summary"):
            with self.assertRaisesRegex(ValueError, "did not initialize"):
                pipeline.dispatch_and_wait("preview", {"candidate_run_id": "123", "operation": "preview"}, self.revision)
        self.assertEqual(posts, ["actions/workflows/release-publish.yml/dispatches"])
        self.assertEqual(sum(call.args[0] for call in sleep.call_args_list), 60)

    def test_pipeline_populated_child_identity_mismatch_is_never_treated_as_initialization(self):
        for field, value in [("head_sha", "b" * 40), ("head_repository", {"full_name": "foreign/repo"}), ("display_title", "Publish Release [foreign-key]"), ("id", 457)]:
            posts = []

            def api(path, **kwargs):
                if path == "git/ref/heads/main":
                    return {"object": {"sha": self.revision}}
                if "/runs?" in path:
                    return {"workflow_runs": []}
                if kwargs.get("method") == "POST":
                    posts.append(path)
                    return {"workflow_run_id": 456}
                return self.child("preview", status="queued", conclusion=None, **{field: value})

            with self.subTest(field=field), self.registry_clock() as sleep, patch.dict(os.environ, {"GITHUB_RUN_ID": "789"}), patch.object(pipeline, "github", side_effect=api), patch.object(pipeline, "output"), patch.object(pipeline, "summary"):
                with self.assertRaisesRegex(ValueError, field):
                    pipeline.dispatch_and_wait("preview", {"candidate_run_id": "123", "operation": "preview"}, self.revision)
            sleep.assert_not_called()
            self.assertEqual(posts, ["actions/workflows/release-publish.yml/dispatches"])

    def test_pipeline_retries_failed_preview_using_its_original_run_id(self):
        failed = self.child("preview", conclusion="failure")
        runs = iter([failed, self.child("preview", status="in_progress", conclusion=None, run_attempt=2), self.child("preview", run_attempt=2)])
        posts = []

        def api(path, **kwargs):
            if path == "git/ref/heads/main":
                return {"object": {"sha": self.revision}}
            if "/runs?" in path:
                return {"workflow_runs": [failed]}
            if kwargs.get("method") == "POST":
                posts.append(path)
                return None
            self.assertEqual(path, "actions/runs/456")
            return next(runs)

        with self.registry_clock(), patch.dict(os.environ, {"GITHUB_RUN_ID": "789"}), patch.object(pipeline, "github", side_effect=api), patch.object(pipeline, "output"), patch.object(pipeline, "summary"):
            self.assertEqual(pipeline.dispatch_and_wait("preview", {"candidate_run_id": "123"}, self.revision), "456")
        self.assertEqual(posts, ["actions/runs/456/rerun-failed-jobs"])

    def test_pipeline_reuses_selected_candidate_without_preparing_again(self):
        with patch.dict(os.environ, {"GITHUB_WORKFLOW_REF": f"{actions.REPOSITORY}/.github/workflows/release-all.yml@refs/heads/main"}), patch.object(pipeline, "actions_context", return_value=self.revision), patch.object(pipeline, "candidate_run", return_value={"id": 123}) as candidate, patch.object(pipeline, "dispatch_and_wait") as dispatch, patch.object(pipeline, "output") as output, patch.object(pipeline, "summary"):
            self.assertEqual(pipeline.run_step("prepare", "999", False), "123")
        candidate.assert_called_once_with("999")
        dispatch.assert_not_called()
        output.assert_called_once_with("candidate_run_id", "123")

    def test_pipeline_prepare_forwards_pre_release_flag(self):
        with patch.dict(os.environ, {"GITHUB_WORKFLOW_REF": actions.RELEASE_ALL_REF}), patch.object(pipeline, "actions_context", return_value=self.revision), patch.object(pipeline, "dispatch_and_wait", return_value="123") as dispatch, patch.object(pipeline, "output") as output:
            self.assertEqual(pipeline.run_step("prepare", "", True), "123")
        dispatch.assert_called_once_with("prepare", {"pre_release": "true"}, self.revision)
        output.assert_called_once_with("candidate_run_id", "123")

    def test_pipeline_source_change_and_ambiguous_children_stop_without_dispatch(self):
        for changed in (False, True):
            writes = []

            def api(path, **kwargs):
                if kwargs.get("method") == "POST":
                    writes.append(path)
                if path == "git/ref/heads/main":
                    return {"object": {"sha": "b" * 40 if changed else self.revision}}
                return {"workflow_runs": [self.child(), self.child(id=457)]}

            with self.subTest(main_changed=changed), patch.dict(os.environ, {"GITHUB_RUN_ID": "789"}), patch.object(pipeline, "github", side_effect=api):
                with self.assertRaises(ValueError):
                    pipeline.dispatch_and_wait("preview", {"candidate_run_id": "123"}, self.revision)
            self.assertEqual(writes, [])

    def test_pipeline_child_ref_race_is_rejected_by_the_child_context(self):
        env = {"GITHUB_ACTIONS": "true", "GITHUB_EVENT_NAME": "workflow_dispatch", "GITHUB_REPOSITORY": actions.REPOSITORY, "GITHUB_REF": "refs/heads/main", "GITHUB_SHA": "b" * 40, "EXPECTED_RELEASE_REVISION": self.revision}
        with patch.dict(os.environ, env), patch.object(actions, "request") as request:
            with self.assertRaisesRegex(ValueError, "main changed"):
                actions.actions_context()
        request.assert_not_called()

    def test_pipeline_preview_dispatches_only_the_read_only_operation(self):
        env = {"GITHUB_WORKFLOW_REF": f"{actions.REPOSITORY}/.github/workflows/release-all.yml@refs/heads/main"}
        with patch.dict(os.environ, env), patch.object(pipeline, "actions_context", return_value=self.revision), patch.object(pipeline, "candidate_run", return_value={"id": 123}) as candidate, patch.object(pipeline, "dispatch_and_wait", return_value="456") as dispatch:
            self.assertEqual(pipeline.run_step("preview", "123", True), "456")
        candidate.assert_called_once_with("123")
        dispatch.assert_called_once_with("preview", {"candidate_run_id": "123", "operation": "preview"}, self.revision)

    def test_pipeline_requires_explicit_publish_mode_before_dispatching_formal_steps(self):
        event = self.root / "event.json"
        env = {"GITHUB_WORKFLOW_REF": actions.RELEASE_ALL_REF, "GITHUB_EVENT_PATH": str(event)}
        for inputs in ({}, {"dry_run": "true"}, {"dry_run": True}, {"dry_run": 0}):
            event.write_text(json.dumps({"inputs": inputs}))
            for step in ("publish", "finalize", "check"):
                with self.subTest(inputs=inputs, step=step), patch.dict(os.environ, env), patch.object(pipeline, "actions_context", return_value=self.revision), patch.object(pipeline, "candidate_run") as candidate, patch.object(pipeline, "dispatch_and_wait") as dispatch:
                    with self.assertRaisesRegex(ValueError, "explicitly unchecking"):
                        pipeline.run_step(step, "123", False)
                    candidate.assert_not_called()
                    dispatch.assert_not_called()

    def test_pipeline_passes_the_same_original_candidate_to_each_formal_child(self):
        event = self.root / "event.json"
        event.write_text(json.dumps({"inputs": {"dry_run": "false", "candidate_run_id": "999"}}))
        env = {"GITHUB_WORKFLOW_REF": actions.RELEASE_ALL_REF, "GITHUB_EVENT_PATH": str(event), "GITHUB_RUN_ID": "789"}
        posts = []
        children = {}

        def api(path, **kwargs):
            if path == "git/ref/heads/main":
                return {"object": {"sha": self.revision}}
            if "/runs?" in path:
                return {"workflow_runs": []}
            if path.endswith("/dispatches"):
                posts.append((path, kwargs["payload"]))
                step = kwargs["payload"]["inputs"]["pipeline_key"].rsplit("-", 1)[-1]
                run_id = 456 + len(posts)
                children[f"actions/runs/{run_id}"] = self.child(step, id=run_id)
                return {"workflow_run_id": run_id}
            return children[path]

        def resolve(run_id):
            if str(run_id) in ("123", "999"):
                return {"id": 123}
            return {"id": int(run_id)}

        with patch.dict(os.environ, env), patch.object(pipeline, "actions_context", return_value=self.revision), patch.object(pipeline, "candidate_run", side_effect=resolve), patch.object(pipeline, "github", side_effect=api), patch.object(pipeline, "summary"):
            for index, step in enumerate(("preview", "publish", "finalize", "check"), start=457):
                self.assertEqual(pipeline.run_step(step, "123", False), str(index))
            with self.assertRaisesRegex(ValueError, "candidate differs"):
                pipeline.run_step("finalize", "888", False)
        expected = {"candidate_run_id": "123", "expected_revision": self.revision}
        self.assertEqual(posts, [
            ("actions/workflows/release-publish.yml/dispatches", {"ref": "main", "inputs": {**expected, "pipeline_key": f"release-789-{step}", "operation": step}})
            for step in ("preview", "publish", "finalize")
        ] + [
            ("actions/workflows/release-check.yml/dispatches", {"ref": "main", "inputs": {**expected, "pipeline_key": "release-789-check"}})
        ])

    def test_finalization_waits_for_registry_propagation_before_verifying_bytes(self):
        draft = {**self.draft(), "draft": False}

        def package(entry):
            if entry["name"] == self.meta["runtime"]["name"] and actions.time.monotonic() < 300:
                return None
            return True

        def channel(name, *_args):
            if name == self.meta["runtime"]["name"] and actions.time.monotonic() < 305:
                return {}
            return {self.channel: self.version}

        with self.registry_clock() as sleep, patch.object(actions, "validate", return_value=self.candidate), patch.object(actions, "public_package", side_effect=package), patch.object(actions, "check_channel", side_effect=channel), patch.object(actions, "verify_public_bytes") as verify, patch.object(actions, "draft_release", return_value=draft), patch.object(actions, "check_tag", return_value=True), patch.object(actions, "summary"):
            actions.finalize(self.directory, "123")
        self.assertEqual(sum(call.args[0] for call in sleep.call_args_list), 305)
        verify.assert_called_once_with(self.directory, self.meta, channel=self.channel)

    def test_finalization_times_out_without_publishing_github(self):
        runtime = self.meta["runtime"]["name"]
        with self.registry_clock() as sleep, patch.object(actions, "validate", return_value=self.candidate), patch.object(actions, "public_package", side_effect=lambda entry: None if entry["name"] == runtime else True), patch.object(actions, "check_channel", side_effect=lambda name, *_: {self.channel: self.version} if name == runtime else {}), patch.object(actions, "draft_release") as draft, patch.object(actions, "summary"):
            with self.assertRaisesRegex(ValueError, r"agent-job-relay-runtime@.*metadata unavailable"):
                actions.finalize(self.directory, "123")
        self.assertEqual(sum(call.args[0] for call in sleep.call_args_list), actions.REGISTRY_METADATA_TIMEOUT)
        draft.assert_not_called()

    def test_published_github_release_fences_new_npm_writes(self):
        with patch.object(actions, "validate", return_value=self.candidate), patch.object(actions, "check_registry_selection", return_value=dict.fromkeys(metadata.PACKAGES)), patch.object(actions, "find_release", return_value={**self.draft(), "draft": False}), patch.object(actions, "npm_environment") as credentials, patch.object(actions, "summary"):
            actions.publish_npm(self.directory, "123")
        credentials.assert_not_called()

    def test_prepare_refuses_a_partially_published_version_before_any_build(self):
        with patch.object(actions, "actions_context", return_value=self.revision), patch.object(actions, "github", return_value={"full_name": actions.REPOSITORY}), patch.object(actions, "check_tag", return_value=False), patch.object(actions, "github_list", return_value=[]), patch.object(actions, "registry_version", return_value={}), patch.object(actions, "command") as command:
            with self.assertRaisesRegex(ValueError, "original candidate_run_id"):
                actions.prepare(pre_release=self.prerelease)
        command.assert_not_called()

    def test_prerelease_auto_increment_and_finalizer_workflow(self):
        repo = {"full_name": actions.REPOSITORY, "permissions": {"push": True}}
        # 1. No existing RC -> 0.7.0-rc1.
        with patch.object(finalizer, "capture", side_effect=[b"", b""]), patch.object(finalizer, "github", side_effect=[repo, [], []]), patch.object(finalizer, "registry_versions", return_value={"0.6.0"}):
            self.assertEqual(finalizer.next_prerelease_version("0.7.0", self.root), "0.7.0-rc1")
        # 2. Existing rc1..rc10 across local/remote/releases/npm -> numeric increment to rc11.
        with patch.object(finalizer, "capture", side_effect=[b"", b"v0.7.0-rc2\n"]), patch.object(finalizer, "github", side_effect=[repo, [{"ref": "refs/tags/v0.7.0-rc9"}], [{"tag_name": "v0.7.0-rc10"}]]), patch.object(finalizer, "registry_versions", return_value={"0.7.0-rc3"}):
            self.assertEqual(finalizer.next_prerelease_version("0.7.0", self.root), "0.7.0-rc11")
        # 3. Existing stable base version in any inventory refuses pre-release.
        for source in ("local", "remote", "release", "npm"):
            with self.subTest(source=source):
                local = [b"v0.7.0\n"] if source == "local" else [b"", b""]
                gh = [repo, [{"ref": "refs/tags/v0.7.0"}] if source == "remote" else [], [{"tag_name": "v0.7.0"}] if source == "release" else []]
                npm = {"0.7.0"} if source == "npm" else set()
                with patch.object(finalizer, "capture", side_effect=local), patch.object(finalizer, "github", side_effect=gh), patch.object(finalizer, "registry_versions", return_value=npm):
                    with self.assertRaisesRegex(ValueError, "already"):
                        finalizer.next_prerelease_version("0.7.0", self.root)
        # 4. Passing -rcN together with --pre-release is refused.
        with self.assertRaisesRegex(ValueError, "base x.y.z"):
            finalizer.next_prerelease_version("0.7.0-rc1", self.root)
        # 5. End-to-end finalize(--version 98.7.6, pre_release=True) writes 98.7.6-rc1 and ## 98.7.6-rc1 (date),
        #    then rerunning finalize(pre_release=True) without --version after rc1 is published advances to 98.7.6-rc2.
        path, _ = self.pending_notes()
        with patch.object(finalizer, "next_prerelease_version", return_value="98.7.6-rc1"), patch.object(finalizer, "check_available"), patch.object(finalizer, "source_snapshot", return_value=b"same"), patch.object(finalizer, "run_checks"), patch("builtins.print"):
            finalizer.finalize(self.root, "2026-12-29", "98.7.6", pre_release=True)
        self.assertEqual(metadata.source_metadata(self.root)["version"], "98.7.6-rc1")
        self.assertIn("## 98.7.6-rc1 (2026-12-29)", path.read_text())
        path.write_text(path.read_text().replace("## [Unreleased]\n", "## [Unreleased]\n\n### Fixed\n\n- Second RC fix.\n", 1))
        with patch.object(finalizer, "next_prerelease_version", return_value="98.7.6-rc2") as next_rc, patch.object(finalizer, "check_available"), patch.object(finalizer, "source_snapshot", return_value=b"same"), patch.object(finalizer, "run_checks"), patch("builtins.print"):
            finalizer.finalize(self.root, "2026-12-29", None, pre_release=True)
        next_rc.assert_called_with("98.7.6", self.root)
        self.assertEqual(metadata.source_metadata(self.root)["version"], "98.7.6-rc2")
        self.assertIn("## 98.7.6-rc2 (2026-12-29)", path.read_text())
        self.assertNotIn("## 98.7.6-rc1", path.read_text())
        self.assertEqual(metadata.source_metadata(self.root)["notes"],
                         "### Added\n\n- Preserve UTF-8: 测试.\n\n---\n\n### rc2\n\n#### Fixed\n\n- Second RC fix.\n")

        # A stable promotion can use just the reviewed RC series, with no new changes.
        with patch.object(finalizer, "check_available"), patch.object(finalizer, "source_snapshot", return_value=b"same"), patch.object(finalizer, "run_checks"), patch("builtins.print"):
            finalizer.finalize(self.root, "2027-01-01", "98.7.6")
        self.assertEqual(metadata.source_metadata(self.root)["notes"],
                         "### Added\n\n- Preserve UTF-8: 测试.\n\n### Fixed\n\n- Second RC fix.\n")
        self.assertNotIn("98.7.6-rc", path.read_text())

    def test_rc_series_accumulates_deltas_and_preserves_other_versions(self):
        history = "## 1.1.0 (2026-09-01)\n\n- History.\n"
        source = "## [Unreleased]\n\n### Fixed\n\n- First.\n\n" + history
        for newline in ("\n", "\r\n"):
            text = metadata.finalized_changelog(source.replace("\n", newline), "1.2.0-rc1", "2026-10-01")
            for number in (2, 3, 10):
                selected = f"1.2.0-rc{number}"
                pending = f"## [Unreleased]\n\n### Fixed\n\n- Fix {number}."
                text = text.replace("## [Unreleased]", pending.replace("\n", newline))
                text = metadata.finalized_changelog(text, selected, "2026-10-02")
                self.assertEqual(metadata.finalized_changelog(text, selected, "2026-10-03"), text)
                self.assertTrue(text.endswith(history.replace("\n", newline)))
            self.assertEqual(re.findall(r"^### rc(\d+)", text, re.M), ["2", "3", "10"])
            if newline == "\r\n":
                self.assertNotIn("\n", text.replace(newline, ""))
            pending = "## [Unreleased]\n\n### Changed\n\n- Last change."
            text = text.replace("## [Unreleased]", pending.replace("\n", newline))
            stable = metadata.finalized_changelog(text, "1.2.0", "2026-11-01")
            self.assertEqual(metadata.changelog_notes(stable, "1.2.0").replace("\r\n", "\n"),
                             "### Fixed\n\n- First.\n- Fix 2.\n- Fix 3.\n- Fix 10.\n\n### Changed\n\n- Last change.\n")

    def test_rc_series_preserves_intervening_patch_release(self):
        patch_notes = "## 1.1.1 (2026-10-02)\n\n- Patch.\n\n"
        current = "## 1.2.0-rc1 (2026-10-01)\n\n- First.\n\n"
        history = "## 1.1.0 (2026-09-01)\n\n- History.\n"
        source = "## [Unreleased]\n\n- Second.\n\n" + patch_notes + current + history
        result = metadata.finalized_changelog(source, "1.2.0-rc2", "2026-10-03")
        self.assertTrue(result.endswith(patch_notes + history))
        self.assertEqual(metadata.changelog_notes(result, "1.2.0-rc2"), "- First.\n\n---\n\n### rc2\n\n- Second.\n")

    def test_rc_series_rejects_ambiguous_history_or_empty_deltas(self):
        current = "## 1.2.0-rc3 (2026-10-01)\n\n- First.\n\n---\n\n### rc3\n\n- Third.\n"
        for change, selected in (("", "1.2.0-rc4"), ("### Fixed", "1.2.0-rc4"), ("- Backwards.", "1.2.0-rc2")):
            with self.assertRaises(ValueError):
                metadata.finalized_changelog(f"## [Unreleased]\n\n{change}\n\n{current}", selected, "2026-10-02")
        for broken in (current.replace("### rc3", "### rc2"), current.replace("---", ""),
                       current.replace("- Third.", "#### Fixed"), current + "\n---\n\n### rc3\n\n- Duplicate.",
                       current + "\n## 1.2.0-rc1 (2026-09-02)\n\n- Earlier."):
            with self.subTest(broken=broken), self.assertRaises(ValueError):
                metadata.changelog_notes(broken, "1.2.0-rc3")

    def test_prerelease_channel_alignment_and_semver_ordering(self):
        # Channel progression allows rc1 -> rc2 -> rc10 -> stable and refuses backwards moves.
        for current, selected, allowed in [
            ("0.7.0-rc1", "0.7.0-rc2", True),
            ("0.7.0-rc2", "0.7.0-rc10", True),
            ("0.7.0-rc10", "0.7.0", True),
            ("0.7.0-rc2", "0.7.0-rc1", False),
            ("0.7.0-rc10", "0.7.0-rc2", False),
            ("0.7.0", "0.7.0-rc1", False),
            ("99.0.0-beta.1", "0.7.0-rc1", False),
        ]:
            with self.subTest(current=current, selected=selected), patch.object(actions, "request", return_value={"next": current}):
                if allowed:
                    actions.check_channel("agent-job-relay-runtime", "next", selected)
                else:
                    with self.assertRaisesRegex(ValueError, "backwards"):
                        actions.check_channel("agent-job-relay-runtime", "next", selected)
        # Mismatched pre_release flag vs version is refused before any API/build work.
        with patch.object(actions, "actions_context", return_value=self.revision), patch.object(actions, "github") as gh:
            with self.assertRaisesRegex(ValueError, "pre_release"):
                actions.prepare(pre_release=not self.prerelease)
            gh.assert_not_called()
        # Preparing an RC is also refused when its stable base version is already published.
        with patch.object(actions, "actions_context", return_value=self.revision), patch.object(actions, "source_metadata", return_value={"version": "0.7.0-rc1", "tag": "v0.7.0-rc1", "notes": "- rc\n"}), patch.object(actions, "github", side_effect=[{"full_name": actions.REPOSITORY}, {"object": {"type": "commit", "sha": self.revision}}]), patch.object(actions, "check_tag", return_value=False), patch.object(actions, "github_list", return_value=[]), patch.object(actions, "registry_version", return_value=None):
            with self.assertRaisesRegex(ValueError, "Stable version 0.7.0"):
                actions.prepare(pre_release=True)


@unittest.skipUnless(sys.platform == "linux", "Linux executable mapping fixture")
class LinuxFixtureTests(unittest.TestCase):
    def test_loaded_native_fixture_replacement_keeps_the_original_process_and_mode(self):
        import errno
        import stat

        root = metadata.REPO / ".tmp"
        root.mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(prefix="loaded-fixture-", dir=root) as directory:
            image = Path(directory) / "sleep"
            shutil.copyfile(shutil.which("sleep"), image)
            image.chmod(0o750)
            original = image.stat()
            data = image.read_bytes() + b"fixture-replacement"
            child = subprocess.Popen([image, "30"], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            try:
                # Confirm the exact kernel refusal seen by the release checker.
                with self.assertRaises(OSError) as busy:
                    image.write_bytes(data)
                self.assertEqual(busy.exception.errno, errno.ETXTBSY)
                online_fixture.replace_fixture_image(image, data)
                self.assertIsNone(child.poll())
                loaded = Path(f"/proc/{child.pid}/exe").stat()
                self.assertEqual((loaded.st_dev, loaded.st_ino), (original.st_dev, original.st_ino))
                self.assertNotEqual(image.stat().st_ino, original.st_ino)
                self.assertEqual(stat.S_IMODE(image.stat().st_mode), 0o750)
                self.assertEqual(image.read_bytes(), data)
                subprocess.run([image, "0"], check=True, timeout=5)
            finally:
                child.terminate()
                child.wait(timeout=5)


if __name__ == "__main__":
    unittest.main()
