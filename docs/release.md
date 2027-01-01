# Maintainer release guide

[Documentation index](README.md) · [Contributing](../CONTRIBUTING.md) · [Implementation status](IMPLEMENTATION_STATUS.md)

Only maintainers initiate releases. Release All and its standalone Prepare Release, Publish Release and Check Release workflows run on manual dispatch from `main`. Cargo.toml determines the version, CHANGELOG supplies the reviewed notes, and every subsequent step uses the original sealed candidate. Experimental macOS ARM64 packaging remains development-only.

## Current release handoff

The stable npm channel remains on [0.8.1](https://github.com/MorningFrog/agent-job-relay/releases/tag/v0.8.1). The `next` channel and [GitHub pre-release 0.9.0-rc1](https://github.com/MorningFrog/agent-job-relay/releases/tag/v0.9.0-rc1) use [Prepare Release run 52886836170](https://github.com/MorningFrog/agent-job-relay/actions/runs/52886836170). Use that candidate only for rc1 verification. For 0.9.0-rc2, prepare a new candidate with **Pre-release** checked and an empty `candidate_run_id`.

## Prepare and review

1. Run `python3 scripts/finalize_release.py --version <unused-x.y.z>` for a stable release, or add `--pre-release` to automatically pick the next `x.y.z-rcN` based on existing tags, GitHub releases/drafts, and npm versions. It verifies availability, synchronizes Cargo/npm/plugin versions, runs the delivery gates, and finalizes the dated `## <version> (YYYY-MM-DD)` CHANGELOG section. If gates fail, fix the failure and rerun the same command. Review and commit the result before submitting a workflow.
2. In GitHub Actions, run **Release All** on `main` with **Dry run** checked (the default). Leave `candidate_run_id` empty to build a new candidate. Leave **Pre-release** unchecked for a stable `x.y.z` release (`latest` npm channel and full GitHub Release) or check **Pre-release** for an `x.y.z-rcN` candidate (`next` npm channel and GitHub pre-release). To preview an existing candidate, enter either its original **Release All** Run ID (from the run that prepared it) or its **Prepare Release** Run ID. A reused candidate keeps its sealed channel.
3. Wait for preparation and the read-only preview to succeed. Record the **Release All** or **Prepare Release** Run ID and review the sealed notes and SHA-256 inventory in the Prepare Release artifact. Artifact expiry ends the normal promotion route, so retain the original reviewed artifact and its evidence. You can also run **Prepare Release** and **Publish Release** with `operation=preview` separately.

Preparation uses a repository Actions token for source/API reads. The local finalizer requires maintainer access to inspect draft Releases that the read-only workflow token may not see. Native and installed-package jobs get no npm publishing credentials. The `release-candidate-bundle` artifact contains a verified byte inventory and source/run seal. Earlier Actions candidates retain their original artifact format. Development packages cannot enter either route.

## Release candidate notes

Write only changes since the last candidate under `## [Unreleased]`, using ordinary categories such as `### Added`, `### Changed` and `### Fixed`. Run the [local finalizer](#prepare-and-review) with `--pre-release`. The first candidate starts a section. Each later candidate for the same x.y.z updates its heading and date, retains the first candidate’s categories and earlier deltas, and appends the new changes once. For example, after rc2 the section looks like this.

```markdown
## [Unreleased]

## 1.2.0-rc2 (2027-01-01)

### Added

- Read the end of a job log.

---

### rc2

#### Fixed

- Preserve the log cursor after reconnecting.
```

Check that each delta has a separator and an increasing RC number, and that the last one matches the heading. The entire section supplies the new candidate’s release notes. Use the original tag and sealed run to check a published RC. Its dated notes and assets remain frozen.

For the stable release, pass the same x.y.z without `--pre-release`. The finalizer groups the baseline, all deltas and any remaining Unreleased entries by category. An empty Unreleased section is valid when promoting the RC series. Review the result for repeated or superseded changes before committing.

## Publish and verify

Configure npm Trusted Publisher for `agent-job-relay-runtime` with repository `MorningFrog/agent-job-relay`, workflow `release-publish.yml` and environment `release`. Enable direct `npm publish` for the runtime. Replace a stage-only connection if npm requires recreating it to change permissions. The npm publish job exchanges its GitHub OIDC identity for short-lived npm access. Restrict the GitHub `release` environment to `main` and leave required reviewers and wait timers unset for unattended execution after dispatch. See [npm Trusted Publishing](https://docs.npmjs.com/trusted-publishers/) and [GitHub deployment environments](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments).

1. To authorize publication, run **Release All** on `main` and uncheck **Dry run**. Enter the reviewed **Release All** or **Prepare Release** Run ID to publish the same bytes. Leaving the field empty builds and previews a new candidate before publishing.
2. The npm publish job submits the exact runtime archive. Its summary records each submitted SHA-256 and the sealed channel. No per-release npm confirmation is required.
3. Finalize and **Check Release** allow up to six minutes for the runtime version and its sealed channel to become visible. A metadata timeout identifies the pending packages and channels. They retry missing tarball downloads for up to two minutes, verify the runtime tarball against the candidate and recheck its channel. A digest mismatch fails verification. **Check Release** also verifies clean npm installation, the tag, notes and assets.

The standalone workflows can run each phase separately for inspection or recovery.

| Operation | Authority | Expected result |
|---|---|---|
| **Publish Release**, `publish` | Read-only GitHub token and job-scoped OIDC in `release` | Publish the sealed tarballs to the recorded npm channel |
| **Publish Release**, `finalize` | GitHub `release` environment and repository token with contents write | Verify the public runtime tarball and its channel, then publish the matching GitHub Release and candidate assets |
| **Check Release** | Read-only repository token | Independently verify public tarballs, channel, clean npm installation, GitHub Tag, notes and assets. Any retained legacy upload receipts are checked against their original Actions runs |

## Recover the original candidate

Use **Re-run failed jobs** for failures on the same revision. The coordinator reuses matching child runs and retries failed children by their original Run ID. If a dispatched child is temporarily absent from the Actions API, it waits up to one minute for the exact Run ID to become visible. Keep `main` on the selected revision through publication because a change fences subsequent dispatch. After committing a source fix for a failed preparation, dispatch a fresh dry-run from the updated `main`.

After an uncertain npm publish result, inspect the public version and retry with the original **Release All** or **Prepare Release** Run ID. The npm publish job skips matching public versions and preserves earlier upload receipts. A staged version left by the prior workflow can be reviewed and approved through that original workflow if it conflicts with direct publication. Finalize preserves matching draft assets and published bytes. If public registry propagation delays Check Release, rerun only that read-only check.

Candidate recovery is always enabled automatically when reusing an earlier candidate after allowlisted release-tooling or documentation updates on a descendant commit of `main`. Supply the original **Release All** or **Prepare Release** Run ID on the updated `main`. If the runtime is already public on the sealed channel, run **Publish Release** with `operation=finalize`, then run **Check Release** with the same candidate Run ID. Otherwise use a new **Release All**. A rerun of the earlier workflow uses its original checkout.

Automatic candidate recovery permits only a descendant of the original revision whose diff is limited to the release-tooling and documentation allowlist. Runtime, build/package inputs, version or CHANGELOG changes require a new unused version. Preserve published notes, dates, tags, candidate bytes and receipts. An incomplete or failed verification never authorizes a rebuild or replacement of public artifacts.
