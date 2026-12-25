# Scorcho

Self-hosted audio collaboration for a small band split between Sydney and Cebu: upload WAV bounces, stream them, comment at timestamps, branch versions like git, play whole EPs/LPs end to end.

Stack: Rust (Axum API + separate encoding worker), Postgres (data + job queue), Next.js (App Router), Docker Compose on an HP Z240 home server, Tailscale, Cloudflare R2 for backups.

## Read before working

| You're about to... | Read |
| --- | --- |
| Start a session | `docs/status.md`: current state, loose ends, recent decisions |
| Start any issue | `docs/issues.md` (find the issue, its milestone and "Done when"), then `docs/specs/<milestone>.md` if it exists |
| Touch the API, worker, DB, storage, frontend or deploy | The matching section of `docs/implementation.md` |
| Touch anything in `web/` (layout, styling, components, interactions) | `docs/frontend.md`, and the screenshots in `docs/ui/` |
| Question *why* something is designed a certain way | `docs/design.md`, then `docs/adr/` |
| Make a decision that future-you would want explained | Write a new ADR in `docs/adr/` (copy `TEMPLATE.md`) |

The docs are the source of truth. If code and docs disagree, stop and ask which one is wrong. If you change behaviour a doc describes, update the doc in the same PR.

## Repo map

```
crates/core/     domain types, sqlx queries, `MediaStore` (thin wrapper over `object_store`), JobQueue trait + Postgres impl
crates/api/      bin scorcho-api (Axum). Depends on core. Never on worker.
crates/worker/   bin scorcho-worker. Depends on core. Never on api.
crates/codec/    WAV + FLAC against RFC 9639. See rule 1 and crates/codec/CLAUDE.md.
migrations/      sqlx migrations, plain SQL
web/             Next.js App Router, TypeScript, Tailwind, shadcn/ui
deploy/          compose.yaml, compose.dev.yaml, Caddyfile, storage helpers
docs/            design.md, implementation.md, frontend.md, issues.md, adr/, specs/
```

## Commands

```
just dev          # Postgres in Docker, run migrations, api + worker + web with reload
just test         # cargo test (needs Postgres from `just dev` or `just db`) + web tests
just check        # fmt --check, clippy -D warnings, tsc, eslint — run before saying you're done
just sqlx-prepare # regenerate .sqlx/ after changing any query! macro
just openapi      # regenerate web/src/api/schema.ts from the API's OpenAPI spec
just seed         # fill an empty DB with generated audio, projects, version tree, comments; --reset rebuilds it (lands with #54)
```

(Issue #1 creates the justfile with `dev`, `db`, `test`, `check`, `fmt`; `sqlx-prepare` and `openapi` arrive with the issues that need them. Until a target exists, use the underlying cargo/npm commands.)

## Hard rules

1. **The codec is held to the spec and the reference tools.** Changes in `crates/codec/` must keep the round-trip and cross-check suites passing (see `crates/codec/CLAUDE.md`), cite the RFC 9639 section behind each format decision, and come with a short plain-English explanation of the maths in the PR so Jared can follow and defend it.
2. **Migrations:** never edit a migration that is already on `main`; add a new one. Show Jared every new migration before running it against anything but a test database.
3. **`api` and `worker` never depend on each other.** Shared code goes in `core`.
4. **All file access goes through `MediaStore` in `core`** (a thin wrapper over `object_store`), keyed by content hash. Tests use its in-memory backend. No `std::fs` paths to media in `api` or `worker`.
5. **No `unwrap`/`expect` in request handlers or the worker loop.** Use `ApiError` (`thiserror`) in the API and `anyhow` with context in the worker.
6. **Queries use `sqlx::query!` / `query_as!`** and `.sqlx/` is committed. Run `just sqlx-prepare` after changing queries.
7. **Authorization is checked in the query:** every read of project data joins through `project_members` for the current user.
8. **No new dependency without saying why** in the PR description (what it does, maintenance, licence). `cargo deny` must pass.
9. **This repo is public: secrets never enter it.** Config comes from env; `.env` is gitignored; `.env.example` lists names only; CI credentials live in GitHub repository secrets; gitleaks runs in CI. If a diff ever contains a key or token, stop and tell Jared: it must be revoked, not just deleted.
10. **Nothing touches the Z240 or R2 from your session.** Deploys happen via `just deploy` run by Jared.
11. **No infrastructure specifics in committed files.** Hostnames, tailnet names, IPs, bucket names and account IDs live in `.env` or CI secrets and are referenced by variable name.
12. **No real music in the repo.** Test audio is generated in code at test time (sine tones, silence, noise). Never commit recordings; audio files are gitignored.

## How to work an issue

1. One issue = one branch (`issue-<n>-<slug>`) = one PR. Keep PRs reviewable in one sitting.
2. Restate the issue's "Done when" as the acceptance test before writing code. If it's vague, ask.
3. Write or update tests that prove the "Done when". Integration tests use `#[sqlx::test]`.
4. Commit often on the issue branch: after each completed subtask, and before any design decision or risky change, so every step can be reviewed or rolled back on its own. Each commit should build and pass `just check`.
5. Run `just check` and `just test`. Paste the relevant output in your summary — don't claim a pass you didn't see.
6. Run the `reviewer` agent on the branch diff and resolve its findings before marking anything Done or offering a PR. Reviewing your own (or a subagent's) diff does not count.
7. PR description: what changed, how it was verified, anything Jared should look at closely (auth, migrations, `unsafe`, new deps).
8. Mark the issue "In progress"/"Done" in `docs/issues.md` as part of the PR.

## Domain words

- **Bounce / master:** an uploaded WAV. Immutable, stored by SHA-256.
- **Version:** a node in a track's tree; points at one master; has a `parent_id` (and optional `merge_parent_id`).
- **Branch:** a named, movable pointer to a version (like git).
- **Stream copy:** AAC (`.m4a`) made by the worker for playback. **Lossless copy:** FLAC from our own encoder (M3+). **Peaks:** precomputed waveform JSON.
- **Tracklist:** an ordered list of slots for an EP/LP; each slot follows a branch or pins a version. Locking pins everything.
- **Job:** a row in `jobs` (`transcode_aac`, `peaks`, `encode_flac`), claimed by workers with `FOR UPDATE SKIP LOCKED` and a lease.

## Style

- Rust: edition 2024, `tracing` for logs (structured fields, no `println!`), small modules, no comments that restate the code.
- TypeScript: strict mode, server components by default, client components only for interactivity (player, upload, comments, tree).
- Prefer boring, explicit code over clever abstractions. Delete code rather than commenting it out.
