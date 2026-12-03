# Maintainer release guide

[Documentation index](README.md) · [Contributing](../CONTRIBUTING.md) · [Implementation status](IMPLEMENTATION_STATUS.md)

Only maintainers initiate releases. Release All and its standalone Prepare Release, Publish Release and Check Release workflows run on manual dispatch from `main`. Cargo.toml determines the version, CHANGELOG supplies the reviewed notes, and every subsequent step uses the original sealed candidate. Experimental macOS ARM64 packaging remains development-only.

## Current release handoff

Both npm packages for 0.1.31 are public on `latest` and their tarballs match [Prepare Release 47131905709](https://github.com/MorningFrog/agent-job-relay/actions/runs/47131905709). The [Release All run](https://github.com/MorningFrog/agent-job-relay/actions/runs/47136204355) timed out in GitHub finalization while waiting for public npm metadata and channel agreement. Resume its failed jobs once both packages are visible. It reuses the successful npm publication and the original candidate, then runs Check Release. The latest public GitHub Release is [0.1.30](https://github.com/MorningFrog/agent-job-relay/releases/tag/v0.1.30).

## Prepare and review

1. Run `python3 scripts/finalize_release.py --version <unused-x.y.z>`. It verifies tag, GitHub Release/draft, receipt and npm version availability, synchronizes Cargo/npm/plugin versions, runs the delivery gates and finalizes the dated CHANGELOG section. If gates fail, fix the failure and run the same command with the same version. Review and commit the result before submitting a workflow.
2. In GitHub Actions, run **Release All** on `main` with **Dry run** checked (the default). Leave `candidate_run_id` empty to build a new candidate. Select `latest` for the stable channel or `next` for the experimental Linux/Windows channel. To preview an existing candidate, enter its original successful Prepare Release Run ID. A reused candidate keeps its sealed channel.
3. Wait for preparation and the read-only preview to succeed. Record the **Prepare Release** child Run ID and review the sealed notes and SHA-256 inventory in its artifact. Artifact expiry ends the normal promotion route, so retain the original reviewed artifact and its evidence. You can also run **Prepare Release** and **Publish Release** with `operation=preview` separately.

Preparation uses a repository Actions token for source/API reads. The local finalizer requires maintainer access to inspect draft Releases that the read-only workflow token may not see. Native and installed-package jobs get no npm publishing credentials. The `release-candidate-bundle` artifact contains a verified byte inventory and source/run seal. Earlier Actions candidates retain their original artifact format. Development packages cannot enter either route.

## Publish and verify

Configure npm Trusted Publisher for both `agent-job-relay-runtime` and `agent-job-relay-opencode-v1` with repository `MorningFrog/agent-job-relay`, workflow `release-publish.yml` and environment `release`. Enable direct `npm publish` for both packages. Replace a stage-only connection if npm requires recreating it to change permissions. The npm publish job exchanges its GitHub OIDC identity for short-lived npm access. Restrict the GitHub `release` environment to `main` and leave required reviewers and wait timers unset for unattended execution after dispatch. See [npm Trusted Publishing](https://docs.npmjs.com/trusted-publishers/) and [GitHub deployment environments](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments).

1. To authorize publication, run **Release All** on `main` and uncheck **Dry run**. Enter the reviewed **Prepare Release** Run ID to publish the same bytes. Leaving the field empty builds and previews a new candidate before publishing.
2. The npm publish job submits the exact runtime archive first, then the OpenCode archive. Its summary records each submitted SHA-256 and the sealed channel. No per-release npm confirmation is required.
3. Finalize and **Check Release** allow up to six minutes for both versions and their sealed channel to become visible. A metadata timeout identifies the pending packages and channels. They retry missing tarball downloads for up to two minutes, verify the complete tarballs against the candidate and recheck both channels. A digest mismatch fails verification. **Check Release** also verifies clean npm installation, the tag, notes and assets.

The standalone workflows can run each phase separately for inspection or recovery.

| Operation | Authority | Expected result |
|---|---|---|
| **Publish Release**, `publish` | Read-only GitHub token and job-scoped OIDC in `release` | Publish the sealed tarballs to the recorded npm channel |
| **Publish Release**, `finalize` | GitHub `release` environment and repository token with contents write | Verify both complete public npm tarballs and their channels, then publish the matching GitHub Release and candidate assets |
| **Check Release** | Read-only repository token | Independently verify public tarballs, channel, clean npm installation, GitHub Tag, notes and assets. Any retained legacy upload receipts are checked against their original Actions runs |

## Recover the original candidate

Use **Re-run failed jobs** for failures on the same revision. The coordinator reuses matching child runs and retries failed children by their original Run ID. If a dispatched child is temporarily absent from the Actions API, it waits up to one minute for the exact Run ID to become visible. Keep `main` on the selected revision through publication because a change fences subsequent dispatch. After committing a source fix for a failed preparation, dispatch a fresh dry-run from the updated `main`.

After an uncertain npm publish result, inspect the public version and retry with the original Prepare Release Run ID. The npm publish job skips matching public versions and preserves earlier upload receipts. A staged version left by the prior workflow can be reviewed and approved through that original workflow if it conflicts with direct publication. Finalize preserves matching draft assets and published bytes. If public registry propagation delays Check Release, rerun only that read-only check.

After updating release tooling, supply the original Prepare Release Run ID and enable `recover_candidate` on the updated `main`. If both npm packages are already public on the sealed channel, run **Publish Release** with `operation=finalize`, then run **Check Release** with the same candidate and recovery setting. Otherwise use a new **Release All**. A rerun of the earlier workflow uses its original checkout.

Use `recover_candidate` only for a descendant of the original revision whose diff is limited to the release-tooling and documentation allowlist. Runtime, build/package inputs, version or CHANGELOG changes require a new unused version. Preserve published notes, dates, tags, candidate bytes and receipts. An incomplete or failed verification never authorizes a rebuild or replacement of public artifacts.
