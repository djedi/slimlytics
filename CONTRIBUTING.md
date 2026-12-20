# Contributing

## Development loop

1. Create a focused branch.
2. Write one failing behavior test.
3. Run it and confirm the expected failure.
4. Implement the smallest passing change.
5. Refactor with the suite green.
6. Run `make test`, `make check`, and `make build`.
7. Open a pull request with behavior, privacy, migration, and deployment notes.

## Security and privacy review

Every collection-path change must answer:

- Can untrusted input reach SQL, logs, HTML, headers, or filesystem paths unsafely?
- Does this collect more identifying information than before?
- Are sensitive URL parameters still redacted?
- Is origin and site authorization enforced?
- Are duplicate and replayed events safe?
- Does denial or revocation of consent stop new browser events?

Never use production analytics payloads or credentials as test fixtures.

The separate Browser E2E workflow runs Playwright against disposable production images in Chromium, Firefox and WebKit; see [docs/E2E.md](docs/E2E.md) to run it locally.

## Database changes

Migrations are append-only after release. Use explicit indexes and constraints, test against PostgreSQL, and document whether rollback requires restoring a backup.

## Commit format

Use conventional prefixes such as `feat:`, `fix:`, `test:`, `docs:`, `refactor:`, and `chore:`.

## Merging and CI

PRs have no required status checks: review and merge. The **Build and deploy** workflow does two things:

- **On a PR**, in the background: every test gate (`backend`, `web`, `cli`) plus an `artifacts` job that builds the production release with `scripts/build-prebuilt.sh`. That release is the x86-64 Linux backend binary, cross-compiled in Docker on the ARM Mac mini by `docker/backend-cross.Dockerfile`, plus the SvelteKit build. The release is stored on the runner host at `~/.local/share/slimlytics-ci/releases/<git tree hash>`. A `smoke` job runs those exact amd64 images as a composed stack under emulation. When every gate and the smoke test pass, `mark-tested` marks the release deployable. Releases are immutable and reused per tree.
- **On merge to `main`**: if `main`'s tree matches a tested PR release, which is normal when the PR was up to date, `deploy` ships that release right away with no tests or builds. Otherwise the run tests, builds, and deploys. A failing gate stops the run before `deploy`, so production stays on the last good commit. To redeploy without a new merge, start **Build and deploy** manually from `main` (Actions → Run workflow).

Deploys pass `--prebuilt` to `scripts/deploy-production.sh`. The server only packages the artifacts into images (`compose.prebuilt.yaml`, `docker/prebuilt/`) and does not compile anything. Caddy is recreated only when `docker/Caddyfile` changed. Health checks poll every second while containers start. Rollback still rebuilds the previous source snapshot on the server.

Three runners on the Mac mini carry the `slimlytics` label (`slimlytics-mini`, `-2`, `-3` in `~/.local/share/github-runners/slimlytics*`), so jobs run in parallel. Each runner keeps its own Cargo target directory, so its first Rust build is cold; the cross-compile cache lives in Docker BuildKit and is shared.

The runners are launchd services, and macOS denies those access to external volumes. Everything a job touches must be on the internal disk: the release store above, and the pinned Rust toolchain in `~/.local/share/slimlytics-ci/rustup`, which each runner's `.env` selects with `RUSTUP_HOME`. After changing `rust-toolchain.toml`, install the new toolchain there (`RUSTUP_HOME=~/.local/share/slimlytics-ci/rustup rustup toolchain install`, run from the repository).

## Local AI review

Non-draft PRs receive a separate **Local AI review** check on Dustin’s Mac mini, using the dedicated `slimlytics-mini-review` runner labeled `slimlytics-reviewer`. It uses the same zero-tool Hermes setup as Envelope Budget (`openai-codex`, `gpt-6.1-sol`) and posts a GitHub review summary, per-file summaries, and inline findings with suggestions when appropriate. Test jobs continue using `slimlytics-mini`, so reviews do not occupy their runner queue. Both services still share the Mac mini’s CPU and network.

The workflow uses `pull_request_target`, checks out only the trusted base SHA, and obtains the PR diff and changed files through the GitHub API as text. It never checks out or executes PR code. Repository instructions come from the base branch’s `AGENTS.md` and `.github/review-instructions.md`. A toolset preflight rejects any exposed model tools, and GitHub tokens and SSH agent access are removed from the model subprocess environment. Fork contributions can be reviewed as text without enabling fork execution in test CI.

Reviews run when a PR is opened, reopened, updated, or marked ready for review. Draft PRs are skipped. New updates cancel obsolete reviews, and the script checks the current head SHA before posting. Existing findings are deduplicated, and the overview is updated when there are no new inline findings. The reviewer posts comments, not approvals or requested-change decisions; it does not replace tests or human review. Diffs larger than 300 KB fail explicitly rather than silently truncating the review; additional file context is bounded to 400 KB.

Run the reviewer contract tests with `python3 .github/scripts/local_pr_review_test.py -v`. To maintain the runner, SSH to the Mac mini and use `svc.sh status`, `svc.sh stop`, or `svc.sh start` in `/Users/dustin/.local/share/github-runners/slimlytics-review`. Hermes and its existing model login must remain available at `/Users/dustin/.hermes/hermes-agent/venv/bin/hermes`.

The automatic workflow becomes active after its PR is merged to `main`; push a new commit or reopen an existing non-draft PR to trigger its first review. Merely merging the setup does not retroactively review already-open PRs.
