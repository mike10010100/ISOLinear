---
name: ship-and-deploy
description: >-
  End-to-end release and deployment workflow: verifies local quality gates and
  version bump, commits changes to a feature branch, pushes and opens a GitHub
  Pull Request, waits for PR CI checks to pass, squash-merges to main, waits for
  main branch CI and release publication to turn green, syncs local main/tags,
  and automatically redeploys if the project has a deploy script or a running
  container/service. Use when the user asks to commit, branch, PR, wait for
  green CI, merge to main, release, or redeploy.
---

# Ship and Deploy Workflow

Execute this runbook to take verified local changes all the way through a feature branch, Pull Request, CI gating, squash-merge into `main`, `main` CI/release verification, and conditional production redeployment.

## Environment Setup

Non-interactive shells or restarted agent sessions may omit Linuxbrew from `PATH`. Always ensure `gh` and `docker` utilities are reachable in commands:

```bash
export PATH="/home/linuxbrew/.linuxbrew/bin:/usr/local/bin:$PATH"
```

---

## Phase 1: Pre-Flight Verification

1. **Inspect Git State**:
   - Run `git status` to verify all modified and untracked files. Ensure no temporary scratch files, `.env` secrets, or unintended artifacts are present.
2. **Verify Version Bump & Changelog (if applicable)**:
   - If `./scripts/check_version_bump.sh` exists, run it or verify that the manifest version (`Cargo.toml`, `VERSION`, `package.json`, etc.), lockfile (`Cargo.lock`), and `CHANGELOG.md` have been updated for the release.
3. **Verify Local Quality Gates**:
   - Confirm that the repository's mandatory pre-completion checks (from `AGENTS.md`, `Makefile`, or CI workflow—such as formatting, strict clippy/lints, unit/doc tests, coverage thresholds, `cargo deny`, and `cargo audit`) have already been executed and passed on the current working tree. If any were skipped or code changed since the last run, run them before branching.

---

## Phase 2: Branch, Commit & Push

1. **Create Feature Branch**:
   - Never commit directly to `main` or `master`.
   - If currently on `main`/`master`, create and switch to a descriptive branch:
     ```bash
     git checkout -b <type>/<short-kebab-slug>
     ```
     *(Use `feat/...`, `fix/...`, `chore/...`, `refactor/...`, `docs/...`, or `security/...`.)*
2. **Stage & Commit**:
   - Stage changes and commit with a clear Conventional Commit message:
     ```bash
     git add -A
     git commit -m "<type>(<scope>): <concise summary>"
     ```
3. **Push to Origin**:
   - Push the branch with upstream tracking:
     ```bash
     git push -u origin HEAD
     ```

---

## Phase 3: Open Pull Request & Wait for Green PR CI

1. **Create the Pull Request**:
   - Use `gh pr create` with a Conventional Commit title and a structured markdown summary:
     ```bash
     export PATH="/home/linuxbrew/.linuxbrew/bin:$PATH"
     gh pr create --title "<type>(<scope>): <title>" --body "## Summary
     - ...
     "
     ```
2. **Locate and Watch the PR Workflow Run**:
   - Wait a few seconds for GitHub Actions to register the `pull_request` trigger, then query the run ID:
     ```bash
     export PATH="/home/linuxbrew/.linuxbrew/bin:$PATH"
     sleep 3
     RUN_ID=$(gh run list --branch "$(git branch --show-current)" --limit 1 --json databaseId -q '.[0].databaseId')
     echo "Watching PR run: ${RUN_ID}"
     gh run watch "${RUN_ID}" --exit-status
     ```
   - **Reactive Waiting Rule**: If `gh run watch` is backgrounded by the tool runner, **do not poll in a loop or run sleep timers**. Simply inform the user that you are watching the CI run and end your turn; the system will automatically wake you when the background task completes.
   - If the session restarts while a background watch is active, check the run status with `gh run view <run-id>` and resume `gh run watch <run-id> --exit-status` if still in progress.
3. **Verify All Checks Passed**:
   - Confirm with `gh pr checks <pr-number>`.
   - If any check fails, inspect failure logs (`gh run view "${RUN_ID}" --log-failed`), fix the root cause locally, re-run local checks, commit, push, and repeat Phase 3 until 100% green.

---

## Phase 4: Merge to `main` & Wait for `main` CI / Release

1. **Squash-Merge the PR**:
   - Determine the release version if the project is versioned (e.g., `v0.2.18` from `Cargo.toml` or `VERSION`).
   - Squash-merge into `main` and delete the branch:
     ```bash
     export PATH="/home/linuxbrew/.linuxbrew/bin:$PATH"
     # Include (vX.Y.Z) in subject when the commit bumps a package/app version:
     gh pr merge <pr-number> --squash --delete-branch --subject "<type>(<scope>): <description> (v<version>) (#<pr-number>)"
     ```
2. **Locate and Watch the `main` Branch CI & Release Workflow**:
   - Ensure local git is on `main`, then find the newly triggered `push` workflow run on `main`:
     ```bash
     export PATH="/home/linuxbrew/.linuxbrew/bin:$PATH"
     git checkout main
     sleep 4
     MAIN_RUN_ID=$(gh run list --branch main --event push --limit 1 --json databaseId -q '.[0].databaseId')
     echo "Watching main branch CI & Release run: ${MAIN_RUN_ID}"
     gh run watch "${MAIN_RUN_ID}" --exit-status
     ```
   - Follow the same **Reactive Waiting Rule**: if backgrounded, end your turn and wait for completion notification.
   - Wait until both the quality gate and any release/publish jobs (e.g., Crates.io auto-publish, GitHub Release creation) succeed.
3. **Sync Local `main` and Tags**:
   ```bash
   git checkout main && git pull --tags origin main
   ```

---

## Phase 5: Auto-Deploy (If Needed or Running)

1. **Detect Deployment Target & Running State**:
   - Run the helper script [detect_deploy_target.sh](./scripts/detect_deploy_target.sh) from the repository root (or inspect manually):
     ```bash
     ~/.gemini/config/skills/ship-and-deploy/scripts/detect_deploy_target.sh
     ```
2. **Execute Redeployment When Applicable**:
   - **Case A — `./scripts/deploy.sh` exists**:
     - If the service/container is currently running **or** the user requested deployment, execute:
       ```bash
       ./scripts/deploy.sh
       ```
     - Wait for the build, container recreation, and healthcheck loop in `deploy.sh` to finish (waiting reactively if backgrounded).
   - **Case B — No `deploy.sh`, but a `docker-compose.yml` / `compose.yml` service for this repo is currently running**:
     - Rebuild and restart the running service:
       ```bash
       docker compose up -d --build
       ```
   - **Case C — Library / CLI / Non-Running Project (e.g. `skybase`, `skyauth`)**:
     - Skip local deployment and report that the package release/tag was published by CI.
3. **Post-Deploy Verification**:
   - When a deployment was performed, verify that the container is `Up` and `(healthy)` via `docker ps` and that `git status` on `main` is completely clean.
