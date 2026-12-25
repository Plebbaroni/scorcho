# ADR-0004: Write the codec with Claude Code, held to the reference tools

- Status: accepted
- Date: 2026-12-26
- Supersedes: ADR-0003

## Context

ADR-0003 reserved the WAV parser and FLAC encoder/decoder for hand-writing, and blocked agent edits to `crates/codec/src/`. There isn't enough time to write it by hand on the current timeline, and the codec is still wanted for lossless playback and gapless joins.

## Decision

Claude Code writes the codec like the rest of the system. It is still implemented from scratch against RFC 9639, with no codec crates as dependencies. The deny rule on `crates/codec/src/` is removed.

## Alternatives considered

- **Keep hand-writing it**: the codec would slip past the timeline or block M3.
- **Use the `flacenc` crate or shell out to `flac`**: fastest, but drops the from-scratch codec entirely.

## Consequences

- Correctness rests on objective checks: bit-exact round trips against the reference `flac` tools, `flac -t` MD5 verification, property tests and fuzzing.
- Every codec PR cites the RFC sections it implements and explains the maths in plain English, so the design can still be explained and defended.
- M3 can move faster and may run in parallel with other milestones.
