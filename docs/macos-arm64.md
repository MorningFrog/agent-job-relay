# Experimental macOS ARM64 development

[Documentation index](README.md) · [Published installation](installation.md) · [Implementation status](IMPLEMENTATION_STATUS.md)

The source tree includes an experimental Apple Silicon (`aarch64-apple-darwin`) native adapter and a Linux-to-macOS cross-build script. A user verified task continuation with AgentJobRelay **0.1.28** on macOS ARM64 ([verification record](live-e2e.md#macos-arm64-task-continuation)), but published packages remain Linux x86_64 and Windows x86_64 only. Intel macOS and other ARM targets are unsupported.

## Cross-build from Linux

**Prerequisites:** Rust/Cargo with the `aarch64-apple-darwin` target, Node.js 24/npm, Python 3.11+, Git, and a user-provided [osxcross](https://github.com/tpoechtrager/osxcross) toolchain (`oa64-clang` or `aarch64-apple-darwin*-clang` plus `ar`/`llvm-ar`) with an appropriately obtained macOS SDK (not bundled or committed here).

Match the SDK to your linker: SDK 27.x requires `ld64.lld` 23.1.3+; Ubuntu's LLVM/LLD 21 pairs with SDK 26.5. To build an isolated osxcross target from an SDK 26.5 archive:

```bash
UNATTENDED=1 BUILD_FLAVOR=llvm ENABLE_ARCHS=arm64 \
  SDK_VERSION=26.5 OSX_VERSION_MIN=11.0 ENABLE_REPLACEMENT_LIPO=0 \
  TARGET_DIR="$PWD/target-sdk26.5" ./build.sh
```

Then run the cross-build from the repository root:

```bash
python3 -B scripts/build_macos_arm64.py --osxcross "$OSXCROSS_ROOT" --sdk "$MACOS_SDK"
```

This builds embedded frontend assets and links the release binary for macOS 11.0+ (ad-hoc signed), writing `.tmp/macos-arm64/agent-job-relay` and `native.json` (marked `validation=untested`). Static checks verify ARM64 Mach-O metadata, UUID, signature blob, and system-only dynamic libraries, and refuse persistent source modifications during the build. Pass `--check` to type-check without linking.

## Local installation and development npm packaging

Transfer the cross-built executable to an Apple Silicon Mac into a stable directory with a dedicated development profile, then use its `plugin pack` / `plugin install` commands ([source install](source-install.md#3-build-and-export-a-local-bundle)). Do not run `ajr update` to fetch macOS support from published Linux/Windows packages.

To assemble local `development=true` npm tarballs that include the macOS payload alongside a matching Linux release build:

```bash
python3 -B scripts/prepare_release.py --allow-unreleased \
  --expected-revision "$(git rev-parse HEAD)" \
  --macos-binary .tmp/macos-arm64/agent-job-relay \
  --macos-metadata .tmp/macos-arm64/native.json \
  --output .tmp/macos-development-packages
```

Development packages cannot enter formal CI/release promotion.

## Runtime guarantees and limits

- **Identity & IPC:** Uses kernel boot-session UUID, PID, and `proc_pidinfo` start time with owner-checked Unix sockets.
- **Process cleanup:** Workloads run in their own process group; normal stops signal that group. Unlike Linux subreapers or Windows Job Objects, macOS does not guarantee cleanup of descendants that escape into another session/group or survive abrupt runner death.
- **Durability & binary checks:** SQLite connections request `synchronous=FULL` and `fullfsync=ON`; runner startup checks the on-disk Mach-O UUID against the loaded image (stop old processes before manually replacing executables).
- **Qualification gaps:** Native installation, updates/removal, Goal control, quota recovery, OpenCode/Codex loading, code-signature validity, and Apple notarization remain unqualified on macOS.
