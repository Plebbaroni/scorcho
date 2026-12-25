# ADR-0003: Hand-write the FLAC encoder and decoder

- Status: superseded by ADR-0004
- Date: 2026-12-17

## Context

We want a lossless listening mode and gapless joins. FLAC plays natively in desktop browsers and stores an exact sample count with no encoder padding. Mature encoders exist (libFLAC, ffmpeg, the `flacenc` crate).

## Decision

Implement WAV parsing and a FLAC encoder/decoder from scratch in `crates/codec`, by hand (no agent-written codec code), against RFC 9639. AAC via ffmpeg remains the default stream, so nothing depends on the codec being finished.

## Alternatives considered

- **Shell out to `flac`/ffmpeg** — zero effort, but the point of this part of the project is to understand and own the codec.
- **Use the `flacenc` crate** — kept as a benchmark, not a dependency.
- **AAC/Opus from scratch** — far beyond a summer; a worse result than ffmpeg.

## Consequences

- Correctness is objective: bit-exact round trips against the reference tools, MD5 verified by `flac -t`.
- Time risk is contained to milestone M3; if it overruns, AAC still ships.
- `crates/codec` is protected from agent edits by a deny rule and its own `CLAUDE.md`.
