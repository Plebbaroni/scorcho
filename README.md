# Scorcho

Self-hosted audio collaboration for a band split between Sydney and Cebu. Upload WAV bounces, stream them from anywhere, leave comments pinned to exact timestamps, branch versions like git, and play a whole EP or LP end to end.

> **Status:** early development (M0, scaffolding). Not ready for use.

## What it does

- **Version trees for audio.** Every upload is a node with a parent; anyone can branch from any bounce, and parallel takes coexist.
- **Timestamped comments** scoped to a specific version, SoundCloud-style.
- **Streaming that works across countries:** uploads are transcoded to AAC and served with HTTP range requests, so playback starts in seconds without downloading the master.
- **Tracklists** for EPs and LPs, with prefetching and gapless joins between tracks.
- **A hand-written FLAC encoder and decoder** in Rust for lossless listening, bit-exact against the reference implementation.
- **Private share links** for listeners outside the band.

## Stack

Rust (Axum API and a separate encoding worker), Postgres (data and job queue), Next.js, Docker Compose on a home server reached over Tailscale, Cloudflare R2 for off-site storage and backups.

## Docs

| | |
| --- | --- |
| [Design](docs/design.md) | Goals, data model, streaming, storage, codec, security, timeline |
| [Implementation](docs/implementation.md) | Architecture decisions, routes, job queue, deployment, scaling path |
| [Frontend](docs/frontend.md) | Look, feel and interaction rules |
| [Issues](docs/issues.md) | The work, broken into reviewable PRs |
| [ADRs](docs/adr/) | Architecture decision records |

## Development

Requires Rust, Node, Docker and [`just`](https://github.com/casey/just).

```bash
cp .env.example .env
just dev     # Postgres in Docker, then the API, worker and web app with reload
just test
just check   # format, lint and type checks; CI runs the same
```

(The `justfile` lands with issue #1.)

This project is built with Claude Code as a pair programmer under explicit rules: see [`CLAUDE.md`](CLAUDE.md). The codec in `crates/codec` is written by hand.

## Licence

Copyright © 2026 Jared Schulz. All rights reserved. The source is public to read; it is not licensed for reuse.
