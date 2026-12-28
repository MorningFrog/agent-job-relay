# ADR 0013: immutable manual GitHub/npm release promotion

This decision extends ADR 0010. The npm package is `agent-job-relay-runtime`. Every release starts with an explicitly selected maintainer workflow on `main`.

## Decision

Cargo.toml is the version authority (stable `x.y.z` or pre-release `x.y.z-rcN`). The local finalizer checks unused-version evidence (and auto-increments `rcN` when `--pre-release` is passed), synchronizes package and plugin pins, runs the delivery gates and finalizes the reviewed `## <version> (YYYY-MM-DD)` CHANGELOG section. It preserves published sections, dates and tags. Maintainers review and commit before preparing the candidate.

Prepare Release validates the manual event, repository, source revision, version/pre-release mode alignment (`pre_release=true` maps `x.y.z-rcN` to npm `next` and GitHub pre-release; `pre_release=false` maps stable `x.y.z` to npm `latest`) and version availability. It verifies Linux/Windows native and installed packages and the Linux glibc baseline, then seals source/run/channel and complete payload hashes. Later operations verify the actual successful original run (accepting either the preparing Release All Run ID or its Prepare Release child Run ID) before reading its immutable artifact. Development package runs cannot produce a formal candidate. Candidates and receipts remain bound to their original provider and run.

Preview and independent Check Release have read-only permissions. The npm publish job uses OIDC Trusted Publishing in the `release` environment and checks the CLI result against the sealed tarball. Explicit manual workflow selection authorizes publication. After an uncertain upload, consult the public registry and retry only with the original candidate. GitHub finalization requires the public runtime tarball and its channel to match before publishing the original assets. There is no cross-registry atomic transaction.

Release All defaults to preparation or reuse and read-only preview. Explicit publication dispatches direct npm publication, then GitHub finalization and independent verification in order. Finalization waits for the public runtime version and its sealed channel before verifying the tarball bytes. Child dispatch pins the source and exact Run ID, with a stable correlation key to recover an uncertain response without repeating the dispatch. A main revision change fences subsequent dispatch.

Candidate recovery is always enabled automatically and admits only allowlisted release-tooling and documentation changes in a descendant commit. Existing tags, drafts, legacy publication receipts and assets are verified against the original candidate. Conflicting public bytes, channels or ownership stop the operation. An independent check adds isolated clean installation and verifies the original GitHub notes/assets/Tag; bounded read-only retries account for npm propagation. A failed phase leaves original candidate bytes and prior external outcomes intact.
