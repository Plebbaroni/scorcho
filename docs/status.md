# Status

Where Scorcho is right now, what's next, and the decisions that shaped the plan. Read this first in a new session. Update it at the end of every working session, in the same commit as the work.

_Last updated: 2026-12-26._

## Right now

- **Done:** #1 repo scaffold (merged), #2 Axum skeleton (reviewed; on branch `issue-2-axum-skeleton`, not yet merged to `main`).
- **Loose ends:**
  - Branch `issue-2-axum-skeleton` holds #2 plus uncommitted doc changes (drives restructure, codec unrestricted, this file). Commit the docs separately, open the #2 PR, merge.
  - Branch `add-researcher-agent` adds `.claude/agents/researcher.md`; not merged yet.
  - Local `main` is behind `origin/main`; run `git switch main && git pull` before starting new branches.
  - Remove the codec deny rule from `.claude/settings.json` and the codec lines in `.claude/agents/issue-worker.md` and `test-writer.md` (see ADR-0004), if not done yet.
- **Waiting on hardware:** replacement drives for the Z240, expected around Christmas. Everything in the Drives milestone waits for them.

## Next up

1. #3 range-request serving (finishes M0), #5 ADRs.
2. M1 in order: #6 migrations (by hand), #45 `MediaStore`, #12 auth, #54 `just seed`, #22 WAV parser, #7 and #8 uploads, #9 and #10 worker, #11 SSE.
3. When the drives arrive: #46 pool, #47 to #49 drive flows and health, #13 Z240 stack, #4 Cebu smoke test. Then onboard the band (#20).

## Decision log

Newest first. Big decisions also get an ADR; this log is the short version with the date.

| Date | Decision | Why |
| --- | --- | --- |
| 2026-12-26 | Claude Code writes the codec; still from scratch, held to bit-exact tests against `flac` (ADR-0004) | Not enough time to hand-write it |
| 2026-12-17 | Build against `MediaStore` (thin wrapper over `object_store`) with a local folder in dev, `InMemory` in tests, and `just seed` for generated test data | The 1 TB HDD died; no data drives until around Christmas |
| 2026-12-17 | No interim R2 storage; hardware work parked in a Drives milestone; band onboarding waits for the drives | Keep the critical path off hardware |
| 2026-12-17 | Backups (restic, WAL-G) stay in M5 | Accepted risk: until then the drive mirror is the only copy of real uploads |
| 2026-12-17 | Public repo: no secrets, no infra specifics, no real music; gitleaks in CI; all rights reserved | It's a portfolio project |
| 2026-12-17 | Desktop browsers only in v1 | Scope |
| 2026-12-14 | Postgres for data and the job queue; separate worker binary; Next.js on the server behind Caddy; invite-only accounts (ADR-0002) | Two processes writing concurrently; room to scale workers |
| 2026-12-14 | HP Z240 (16 GB) running Debian as the home server; local dev on the laptop, deploy images to the Z240 | Hardware on hand |
| 2026-12-01 | Own FLAC encoder/decoder for lossless mode; AAC via ffmpeg stays the default stream | Lossless and gapless; nothing blocks on the codec |
| 2026-11-28 | Range requests over HLS (ADR-0001); git-style version tree; Tailscale for collaborators | Small audience, immutable files |
