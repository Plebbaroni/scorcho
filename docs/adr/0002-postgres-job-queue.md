# ADR-0002: Postgres as database and job queue

- Status: accepted 
- Date: 2026-12-17

## Context

Uploads trigger slow work (ffmpeg transcode, waveform peaks, later our FLAC encoder) that must not run in the request path. The API and the worker are separate processes so encoding load never slows the API and workers can scale independently. Both need the same data.

## Decision

Use Postgres for all data and for the job queue. Workers claim jobs with `UPDATE ... WHERE id = (SELECT ... FOR UPDATE SKIP LOCKED LIMIT 1)`, hold a lease extended by a heartbeat, and are woken with `LISTEN/NOTIFY`. Jobs are inserted in the same transaction as the version that needs them.

## Alternatives considered

- **SQLite + Litestream** — simplest to operate, but awkward with two processes writing concurrently.
- **Redis Streams / NATS JetStream** — a second stateful service to run and back up, and enqueueing could no longer be atomic with the database write.
- **In-process Tokio tasks** — simplest, but the worker can't scale or restart independently of the API.

## Consequences

- No lost or orphaned jobs: a version and its jobs commit or roll back together.
- Crashed workers are recovered by lease expiry; outputs are content-addressed so retries are idempotent.
- Throughput ceiling is far above our needs. Workers depend on a `JobQueue` trait in `core`, so swapping to NATS later is contained.
- Backups need WAL-G for point-in-time recovery instead of Litestream.
