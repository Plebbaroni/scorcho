<!-- Exported from the Scorcho design doc on 2026-12-17. From now on this file is the source of truth: update it in the same PR as any change it describes. -->

# Scorcho: implementation plan

How Scorcho gets built: an Axum API and a separate encoding worker in Rust sharing one Postgres database, a Next.js frontend, all in Docker Compose on the HP Z240 (16 GB) home server.

## Key decisions

Postgres is the backbone: it holds the data and the job queue, so the API and the worker are independent processes that can each be scaled by running more copies.

| Decision | Choice | Why |
| --- | --- | --- |
| Database | Postgres (replaces SQLite) | Several processes write concurrently; you already run it in C.H.A.O.S |
| Job queue | Postgres table claimed with `FOR UPDATE SKIP LOCKED`, woken by `LISTEN/NOTIFY` | No extra infrastructure; enqueue happens in the same transaction as the version insert, so a job can never be lost or orphaned |
| Processes | `scorcho-api` (Axum) and `scorcho-worker` (separate binary) | Encoding load never slows the API; workers scale horizontally |
| Frontend | Next.js (App Router) in Docker on the Z240 | Same origin as the API behind one reverse proxy, so cookies work and there is no CORS |
| Reverse proxy | Caddy | Routes `/api/*` and `/media/*` to Axum, everything else to Next; automatic HTTPS for the tailnet name |
| Auth | Invite-only accounts, Argon2id passwords, session cookies stored in Postgres | Works for collaborators now and share-link viewers later; the API stays stateless |
| Network | Tailscale; nothing public until M6 | Smallest attack surface while building |
| Storage | `object_store` crate: local filesystem on a btrfs pool now, R2 later | The app never knows about disks |
| Backups | restic for media, WAL-G (continuous WAL archiving) for Postgres, both to R2 | Point-in-time recovery for the database |
| API types | `utoipa` generates OpenAPI from Axum; `openapi-typescript` generates the Next.js client | One source of truth; CI fails if they drift |

## Repo and runtime layout

One monorepo: a Cargo workspace for the Rust side, a Next.js app beside it, and everything needed to run it in `deploy/`.

```text
scorcho/
  Cargo.toml              # workspace
  crates/
    core/                 # domain types, db queries (sqlx), storage trait, job queue lib
    api/                  # bin: scorcho-api (Axum)
    worker/               # bin: scorcho-worker
    codec/                # WAV + FLAC, no deps on the other crates (hand-written)
  migrations/             # sqlx migrations, hand-written SQL
  web/                    # Next.js App Router, TypeScript
  deploy/
    compose.yaml
    Caddyfile
    storage/              # udev rule + drive-add helper
  docs/
    adr/                  # architecture decision records
    specs/                # one short spec per milestone
  .github/workflows/
  CLAUDE.md
```

`core` is the seam: `api` and `worker` both depend on it and never on each other, which is what lets them be deployed and scaled separately.

**Services on the Z240** (Docker Compose)

| Service | Image | Listens on | Role |
| --- | --- | --- | --- |
| caddy | `caddy` | 443 on the tailnet | TLS, routes `/api` and `/media` to api, the rest to web |
| web | built from `web/` | 3000 (internal) | Next.js server |
| api | built from `crates/api` | 8080 (internal) | REST API, SSE, media serving |
| worker | built from `crates/worker` | none | Claims and runs jobs; `deploy.replicas` sets how many |
| postgres | `postgres` | 5432 (internal) | Data and job queue; data dir on the SSD |
| walg | `postgres` + WAL-G | none | Continuous WAL archive and nightly base backup to R2 |

Media lives on the host's btrfs pool, bind-mounted into api (read-only) and worker (read-write). Only caddy publishes a port, and only on the Tailscale interface.

## Backend: Axum API

The API is stateless: sessions, data and jobs live in Postgres, files behind the storage trait, so any number of `scorcho-api` copies can run behind Caddy.

**Structure of `crates/api`**

- `main.rs`: config from env (`envy`), `tracing` subscriber (JSON logs, or readable lines with `SCORCHO_LOG_FORMAT=pretty` for local development), Postgres pool, storage, router, graceful shutdown on SIGTERM.
- `state.rs`: `AppState { db: PgPool, store: Arc<dyn ObjectStore>, cfg: Arc<Config> }`, cloned into every handler.
- `routes/`: one module per resource (`auth`, `projects`, `tracks`, `versions`, `comments`, `branches`, `media`, later `tracklists`, `links`). `media` is its own router so it can later be lifted out into a streaming service unchanged.
- `error.rs`: one `ApiError` enum (`thiserror`) implementing `IntoResponse` with a JSON body `{ code, message }`; no `unwrap` in handlers.
- `auth.rs`: a `CurrentUser` extractor that reads the session cookie and loads the user, so authorization is a type in the handler signature.

**Routes (M0 to M2)**

| Method | Path | Purpose |
| --- | --- | --- |
| POST | `/api/auth/login` | Email and password, sets an HTTP-only session cookie |
| POST | `/api/auth/logout` | Deletes the session |
| GET | `/api/me` | Current user |
| GET, POST | `/api/projects` | List and create projects |
| GET | `/api/projects/{id}` | Project with tracks |
| POST | `/api/projects/{id}/tracks` | Create a track |
| GET | `/api/tracks/{id}` | Track with its full version tree and branches |
| POST | `/api/tracks/{id}/versions` | Streaming multipart upload; body includes `parent_id` and `note` |
| GET | `/api/versions/{id}` | Version with status and media URLs |
| GET | `/api/versions/{id}/events` | SSE: status changes until ready or failed |
| GET, POST | `/api/versions/{id}/comments` | List (optionally with ancestors' comments) and create |
| PATCH | `/api/comments/{id}` | Edit or resolve |
| POST | `/api/tracks/{id}/branches` | Create a branch at a version |
| PATCH | `/api/branches/{id}` | Move the head |
| GET | `/media/{sha}/stream.m4a` | AAC stream, range requests |
| GET | `/media/{sha}/peaks.json` | Waveform peaks |
| GET | `/media/{sha}/master.wav` | Original download |

Media routes check the session too: a user can fetch a hash only if it belongs to a version in a project they're a member of. Responses are immutable, so they carry long cache headers.

**Uploads**

1. Stream the multipart field to a temp file in the pool's `tmp/` directory, hashing with SHA-256 as bytes arrive; reject past a size cap (2 GB) and anything not starting with a RIFF/WAVE header.
2. Parse the WAV header with the `codec` crate to get duration, sample rate and bit depth (rejects unsupported formats before any work is queued).
3. In one transaction: insert the version, insert jobs (`ON CONFLICT DO NOTHING` on `(kind, sha)`), `NOTIFY jobs`. If the hash already exists, the version points at the existing files and may be ready immediately.
4. Move the temp file to `masters/ab/cd/<sha>.wav` (same filesystem, so the rename is atomic); delete it if the transaction failed.

## Job queue and worker

Jobs are rows: the API inserts them, workers claim them with a lease, and a crashed worker's job is picked up again when its lease expires. Every job is idempotent because its output is addressed by the input's hash.

```sql
CREATE TYPE job_kind  AS ENUM ('transcode_aac', 'peaks', 'encode_flac');
CREATE TYPE job_state AS ENUM ('queued', 'running', 'done', 'failed');

CREATE TABLE jobs (
  id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  kind          job_kind    NOT NULL,
  master_sha256 TEXT        NOT NULL,
  state         job_state   NOT NULL DEFAULT 'queued',
  attempts      INT         NOT NULL DEFAULT 0,
  max_attempts  INT         NOT NULL DEFAULT 5,
  run_after     TIMESTAMPTZ NOT NULL DEFAULT now(),
  locked_by     TEXT,
  lease_until   TIMESTAMPTZ,
  last_error    TEXT,
  created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
  finished_at   TIMESTAMPTZ,
  UNIQUE (kind, master_sha256)
);
CREATE INDEX jobs_claimable ON jobs (run_after) WHERE state IN ('queued', 'running');
```

**Claiming a job** (one statement, safe with any number of workers)

```sql
UPDATE jobs
SET state = 'running', attempts = attempts + 1,
    locked_by = $1, lease_until = now() + interval '2 minutes'
WHERE id = (
  SELECT id FROM jobs
  WHERE (state = 'queued'  AND run_after   <= now())
     OR (state = 'running' AND lease_until <  now())   -- crashed worker
  ORDER BY run_after
  FOR UPDATE SKIP LOCKED
  LIMIT 1
)
RETURNING *;
```

**Worker loop**

- On start: `LISTEN jobs` on a dedicated connection, then run `WORKER_CONCURRENCY` (default 2) claim loops as Tokio tasks.
- Each loop: claim; if nothing, wait for a notification or 10 s, whichever comes first (the timeout catches retries whose `run_after` has passed).
- While running: a heartbeat extends `lease_until` every 30 s; ffmpeg runs via `tokio::process` with `kill_on_drop` and a timeout.
- Outputs are written to a temp path and renamed into place, so a half-written file is never visible.
- Success: `state = 'done'`, then `NOTIFY version_status` with the hash so the API's SSE streams update.
- Failure: if attempts remain, back to `queued` with `run_after = now() + 10 s * 2^attempts`; otherwise `failed` with `last_error`, shown in the UI with a retry button.
- SIGTERM: stop claiming, let running jobs finish (up to a grace period), exit. Unfinished jobs are reclaimed via the lease.

**Version status** is derived, not stored twice: a version is ready when every required job for its hash is `done`, failed if any is `failed`, otherwise processing. A view (`version_status`) computes it.

**Job kinds by milestone:** `transcode_aac` and `peaks` from M1; `encode_flac` from M3. Adding a kind means a migration adding the enum value, a handler in the worker, and adding it to the set enqueued on upload. Existing versions are backfilled with one `INSERT ... SELECT`.

## Database

The data model from the design doc carries over unchanged in shape; only the SQL dialect changes, plus users, sessions and the jobs table.

- **Types:** `BIGINT GENERATED ALWAYS AS IDENTITY` keys, `TIMESTAMPTZ` everywhere, `TEXT` with `CHECK` for short closed sets that may grow (comment state), Postgres enums only where adding values is rare (job kind and state).
- **Integrity in the database, not just the app:** a version's parent must be on the same track (composite foreign key `(track_id, parent_id)` referencing `versions (track_id, id)`); a tracklist slot holds a branch or a version, never both (`CHECK`); branch names unique per track.
- **Sessions:** `sessions (id_hash BYTEA PRIMARY KEY, user_id, expires_at, created_at)`. The cookie holds a random 32-byte token; only its SHA-256 is stored, as with share links.
- **Membership:** `project_members (project_id, user_id, role)` with roles `owner` and `member`; every query that loads project data joins through it.
- **Version tree query:** one recursive CTE per track returns every version with its depth and parents; the frontend lays out the graph.
- **Migrations:** hand-written SQL in `migrations/`, applied with `sqlx migrate run` on API start-up behind an advisory lock (so two API copies don't race). Never edited after merge; fixes are new migrations.
- **Compile-time checked queries:** `sqlx::query!` everywhere; `cargo sqlx prepare` output is committed so CI builds without a database.
- **Postgres on the Z240:** data directory on the SSD, `shared_buffers` 2 GB and `effective_cache_size` 8 GB to suit 16 GB of RAM shared with everything else; connection pool of 10 per API copy and 4 per worker.

## Storage on the Z240

> **Until the replacement drives arrive (Dec 2026):** the 1 TB HDD has failed, so media uses R2 as the primary store (`SCORCHO_STORAGE=r2`, issue #50) and Postgres plus scratch files live on the system disk. The drive tooling is developed against loopback fake drives (#51). On arrival: build the pool (#46), copy everything down from R2 and flip the primary (#53), then start restic (#35). Everything below describes the end state.

Once drives arrive: start with btrfs in single mode on the first one, and turn it into a mirror when the second is added. That conversion is the first real use of the plug-and-play drive-add flow.

- **OS and Postgres on an SSD**, media pool on the HDDs. Postgres is latency-sensitive; media streaming is sequential and fine on spinning disks. If the drives from your relative are SSDs, use one as the system disk.
- **Not USB flash sticks.** If "flash" means USB sticks rather than SSDs, keep them out of the pool: they wear out fast and fail without warning.
- **First drive:** `mkfs.btrfs -d single -m dup`. Metadata is duplicated on the one disk; data has a single copy, so R2 stays the off-site copy via restic (#35) from that day.
- **Second drive arrives:** the admin page shows it as pending; confirming runs `btrfs device add`, then `btrfs balance start -dconvert=raid1 -mconvert=raid1`. From then on every block has two copies on different disks.
- **Swapping out the old 1 TB later:** add the new drive first, then `btrfs device remove` the old one; the data migrates online. Never remove before adding when there are only two drives.

**Object layout** (keys in the `object_store`, the same on disk and in R2)

```text
masters/ab/cd/<sha256>.wav
streams/ab/cd/<sha256>.m4a
lossless/ab/cd/<sha256>.flac      # from M3
peaks/ab/cd/<sha256>.json
tmp/<uuid>                       # uploads in progress, cleaned after 24 h
```

## Frontend: Next.js

Next.js renders pages and handles navigation; Axum owns all data and media. The browser talks to both through Caddy on one origin, so the session cookie just works.

**Routes (App Router)**

| Route | Renders | Notes |
| --- | --- | --- |
| `/login` | Login form | Server action posts to `/api/auth/login` |
| `/` | Your projects | Server component |
| `/p/[projectId]` | Tracks in the project | Upload button per track |
| `/t/[trackId]` | Version tree beside the player and comments | The main screen |
| `/t/[trackId]?v=[versionId]` | Same, with that version loaded | Shareable deep link to a version |
| `/p/[projectId]/lists/[listId]` | Tracklist playback | M4 |
| `/l/[token]` | Public listener page | M6, outside the session layout |

**Data fetching**

- Server components call the API over the internal network (`http://api:8080`), forwarding the incoming cookie. No secrets ever reach the browser.
- Client components (player, comments, upload, tree) use a typed client generated from the API's OpenAPI spec, with TanStack Query for caching and optimistic comment posting.
- Upload progress uses `XMLHttpRequest` upload events; after the upload returns, the page subscribes to `/api/versions/{id}/events` (SSE) until the version is ready.

**Player**

- A single `PlayerProvider` (React context) owns one audio engine for the whole app, so playback continues while navigating between pages.
- M2: wavesurfer.js rendered from `peaks.json`, playing `stream.m4a` through a media element. Comment markers are an overlay positioned by timestamp; clicking one seeks.
- M3: hi-fi toggle swaps the source to the FLAC file at the same position.
- M4: the engine gains the two-slot prefetch and the Web Audio gapless path; the components don't change.

**UI kit:** Tailwind and shadcn/ui for forms and dialogs; the tree is custom SVG (versions as nodes in rows by depth, branch heads labelled).

## Codec crate

`crates/codec` is pure Rust with no dependencies on the rest of the workspace, so it can be tested, fuzzed and benchmarked on its own, and published later if you want.

**One change to the plan:** the WAV parser moves from M3 to M1 (issue 22), because uploads need it to validate files and read their duration. It is half a day and still hand-written; the FLAC parts stay in M3.

```text
crates/codec/src/
  lib.rs
  bits/        # BitWriter, BitReader (MSB-first), crc8, crc16
  wav.rs       # RIFF parsing -> WavInfo + sample iterator
  flac/
    mod.rs
    encoder.rs   # frames, STREAMINFO, MD5
    frame.rs     # frame and subframe headers
    stereo.rs    # independent / left-side / right-side / mid-side
    fixed.rs     # fixed predictors, orders 0-4
    lpc.rs       # window, autocorrelation, Levinson-Durbin, quantisation
    rice.rs      # partitioned Rice coding, parameter search
    decoder.rs
  md5.rs       # or the `md-5` crate, the one allowed dependency
```

```rust
pub struct WavInfo { pub sample_rate: u32, pub channels: u16, pub bits_per_sample: u16, pub frames: u64 }
pub fn read_wav<R: Read>(r: R) -> Result<(WavInfo, impl Iterator<Item = Result<i32>>), WavError>;

pub struct EncoderConfig { pub block_size: u16, pub max_lpc_order: u8, pub max_partition_order: u8 }
pub fn encode<R: Read, W: Write + Seek>(wav: R, out: W, cfg: &EncoderConfig) -> Result<EncodeStats, EncodeError>;
pub fn decode<R: Read>(flac: R) -> Result<(StreamInfo, Vec<i32>), DecodeError>;
```

`W: Seek` is required because STREAMINFO (total samples, MD5, min and max frame sizes) is only known at the end and is rewritten in place. The worker writes to a temp file, so this costs nothing. Integer arithmetic only in the bitstream path; `f64` is used only for the LPC analysis, whose quantised coefficients are what's stored.

## Testing, CI and deployment

Every PR runs the full suite against a real Postgres; merging to `main` builds images, and deploying is one command on the Z240.

**Tests**

- **Database and API:** `#[sqlx::test]` gives each test its own fresh database with migrations applied; handler tests call the router directly with `tower::ServiceExt::oneshot`.
- **Worker:** job-queue tests run two workers against one database to prove no job is claimed twice and that an expired lease is reclaimed; transcode tests use a 2-second fixture WAV.
- **Codec:** round-trip and cross-check suites against the `flac` CLI, `proptest` for random PCM, `cargo fuzz` on the decoder (nightly CI job), `criterion` benchmarks.
- **Frontend:** Vitest for components, Playwright for upload, comment and playback against the Compose stack.

**CI (GitHub Actions)**

1. Rust: `fmt --check`, `clippy -D warnings`, `test` (with a Postgres service container), `cargo deny`, `cargo audit`.
2. Web: `tsc`, ESLint, Vitest; regenerate the OpenAPI client and fail if the committed one differs.
3. E2E: `docker compose up` and Playwright, on PRs that touch `web/` or `api/`.
4. On `main`: build and push `api`, `worker` and `web` images to GitHub Container Registry, tagged with the commit SHA.

**Deploy**

- The Z240 runs Debian with Docker and Tailscale; `deploy/compose.yaml` pins image tags.
- `just deploy <sha>` (over Tailscale SSH) updates the tags, pulls, runs migrations, then restarts api, worker and web in that order.
- Rollback is the same command with the previous SHA; migrations are written to be backwards-compatible for one release so this is always safe.
- Secrets (R2 keys, session pepper) live in a root-only `.env` on the Z240, never in the repo.

**Local development (laptop)**

- Claude Code, Rust, Node and Docker run on the laptop; the Z240 only ever runs released images.
- `deploy/compose.dev.yaml` runs just Postgres locally; `cargo run -p scorcho-api`, `cargo run -p scorcho-worker` and `npm run dev` in `web/` run natively with hot reload.
- Media goes to a local folder (`./data`) through the same storage interface, so nothing in the code changes between laptop and server.
- A `justfile` wraps the loop: `just dev` (Postgres up, migrations, all three processes), `just test`, `just deploy <sha>`.

## Scaling path

Nothing here is built now. The point is that each step is a deployment change, not a rewrite, because of the seams above.

| Pressure | Change | Why it's cheap |
| --- | --- | --- |
| Encoding backlog | Run more `scorcho-worker` copies, on the Z240 or any other machine that can reach Postgres and storage | `SKIP LOCKED` claiming already handles many workers |
| API load | Run more `scorcho-api` copies behind Caddy | Stateless: sessions in Postgres, files behind the storage trait |
| Home upload bandwidth | Media served from R2 through presigned URLs (M5) | The API stops being in the data path for audio at all |
| Streaming as its own service | Lift the `media` router into a `scorcho-stream` binary that validates short-lived signed tokens instead of sessions | It is already a separate router with no dependency on the rest of the API |
| Global listeners | Put Cloudflare's CDN in front of the R2 bucket | Object keys are content hashes, so caching is trivially correct |
| Postgres limits | Move to a managed Postgres; add a read replica | No Postgres-specific tricks beyond `SKIP LOCKED` and `LISTEN/NOTIFY`, both widely supported |
| Queue outgrows Postgres | Swap the queue module in `core` for NATS JetStream | Workers depend on a `JobQueue` trait, not on SQL |

The last row is why `core` exposes a `JobQueue` trait from day one, even though only the Postgres implementation exists.

## First days, day by day

Tonight (Thu Dec 17) is scaffolding on the laptop only; nothing is deployed. The Z240 joins once it's ready (target Sat Dec 19). By Mon Dec 21, a friend in Cebu uploads a WAV from the browser and plays back the AAC stream, with media stored in R2 because the Z240's data drives haven't arrived.

| Day | Z240 and ops | Backend | Frontend |
| --- | --- | --- | --- |
| Thu Dec 17 (tonight, M0) | Nothing; laptop only | Repo scaffold, CI and gitleaks (#1), Axum skeleton (#2), range serving (#3); ADRs (#5, yours) | Next.js scaffold with a placeholder page |
| Fri Dec 18 | Get the Z240 ready; diagnose the dead HDD (#52) | Migrations (#6, yours); `core` with storage interface (#45) and R2 backend (#50); auth (#12) | Login against the local API; project and track pages (#14) |
| Sat Dec 19 | Compose stack on the Z240 (#13); WAL-G to R2 (#36); Cebu smoke test (#4) | WAV parser (#22, yours); streaming upload with hashing (#7), version create plus job enqueue (#8) | Upload with a progress bar |
| Sun Dec 20 | Deploy script; first deploy of real images | `scorcho-worker`: claim loop, leases, `transcode_aac`, `peaks` (#9, #10); SSE status (#11) | Live version status; plain `<audio>` playback |
| Mon Dec 21 | Cebu test of the full flow: upload, transcode, play from R2 | Fixes from the test; fake-drive harness (#51) if time | wavesurfer.js waveform from peaks (#15) |

Cut lines if it slips: the waveform (plain `<audio>` is enough for the Cebu test), SSE (polling works), and the fake-drive harness (nothing user-facing depends on it). If the Z240 isn't ready by Saturday, everything except #4, #13 and #36 carries on unchanged on the laptop.
