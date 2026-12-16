# ADR-0001: Stream with HTTP range requests, not HLS

- Status: accepted 
- Date: 2026-12-17

## Context

Collaborators in Cebu stream bounces from a home server in Sydney. Tracks are a few minutes long, the audience is a handful of people on desktop browsers, and every file is immutable once uploaded.

## Decision

Serve a pre-transcoded AAC file (and later FLAC) as a plain static file with HTTP range requests (`tower-http` `ServeDir`), played by an `<audio>` element. No segmenting, no manifests.

## Alternatives considered

- **HLS/DASH** — built for adaptive bitrate and live video. Adds a segmenting step, manifests and a JS player library for no benefit at our scale; a single 256 kbps AAC file already fits a weak connection.
- **WebSocket/custom protocol** — reinvents what browsers already do with range requests.

## Consequences

- Seeking, buffering and progressive playback come free from the browser.
- Files are immutable and content-addressed, so they cache perfectly (`Cache-Control: immutable`) and can move to R2 + CDN unchanged.
- No adaptive bitrate. If listeners on very poor connections appear, add a lower-bitrate copy as another job kind, still without HLS.
