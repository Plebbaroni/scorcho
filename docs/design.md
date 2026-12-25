<!-- Exported from the Scorcho design doc on 2026-12-17. From now on this file is the source of truth: update it in the same PR as any change it describes. -->

# Scorcho: design doc

## Overview

Scorcho is a self-hosted place for a small, distributed group of musicians to share bounces, comment on them at exact timestamps, branch versions, and listen to whole projects end to end. It runs on a home server (HP Z240) in Sydney and has to serve collaborators in other cities, including Cebu.

**Problem.** Today our WAVs live in a Google Drive folder and the feedback lives in a Discord thread. Nobody can tell which comment refers to which bounce, parallel ideas overwrite each other, and listening to an EP in order means downloading files one by one.

**Goals**

- Upload a bounce and have it streamable within a minute, from any city, without downloading the master first.
- SoundCloud-style comments pinned to a timestamp on a specific version.
- Versions form a tree: anyone can branch from any bounce, and parallel takes coexist.
- Projects (EP, LP) as ordered tracklists that play through with prefetch, and gapless joins where tracks segue.
- Private "for your ears only" share links for people outside the group.
- Masters and metadata survive a dead disk or a dead house.
- A from-scratch FLAC encoder and decoder in Rust for lossless listening, bit-exact against the reference implementation.

**Non-goals (v1)**

- Real-time co-editing of a session or DAW integration.
- Automatic audio merging or diffing between branches.
- Public discovery, likes, followers or anything social.
- Phones. v1 targets desktop browsers only; mobile comes later, if at all.

## Architecture

Two Rust processes (the API and an encoding worker) and a Next.js frontend on the home server serve the app and the media; collaborators reach it over Tailscale, and R2 provides off-site durability.

```text
Collaborators (browser) --Tailscale--> Caddy --/api,/media--> scorcho-api (Axum) --+--> Postgres (data + job queue)
                                           \--everything else--> web (Next.js)         |
                                                                  scorcho-worker <------+  (claims jobs, runs ffmpeg + own FLAC)
                                                                  media on btrfs pool --> restic --> Cloudflare R2
                                                                  Postgres WAL --> WAL-G --> Cloudflare R2
Share-link listeners (M6) --Cloudflare Tunnel--> read-only route; streams via presigned R2 URLs (M5+)
```

The worker is the only component that touches ffmpeg. The API never blocks on transcoding: uploads return immediately and the version shows as processing until the worker finishes.

## Data model

Versions are an append-only tree per track, modelled on git: uploads never overwrite, branches are movable pointers, and comments belong to exactly one version.

```sql
CREATE TABLE users      (id INTEGER PRIMARY KEY, handle TEXT NOT NULL UNIQUE);
CREATE TABLE projects   (id INTEGER PRIMARY KEY, name TEXT NOT NULL, created_at TEXT NOT NULL);
CREATE TABLE tracks     (id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL REFERENCES projects, title TEXT NOT NULL);
CREATE TABLE versions (
  id INTEGER PRIMARY KEY,
  track_id INTEGER NOT NULL REFERENCES tracks,
  parent_id INTEGER REFERENCES versions,        -- NULL = root
  merge_parent_id INTEGER REFERENCES versions,  -- set when a bounce combines two branches
  author_id INTEGER NOT NULL REFERENCES users,
  note TEXT,
  master_sha256 TEXT NOT NULL,                  -- content address of the WAV
  duration_ms INTEGER,
  status TEXT NOT NULL,                         -- uploaded | transcoding | ready | failed
  created_at TEXT NOT NULL
);
CREATE TABLE branches  (id INTEGER PRIMARY KEY, track_id INTEGER NOT NULL REFERENCES tracks, name TEXT NOT NULL, head_version_id INTEGER NOT NULL REFERENCES versions, UNIQUE(track_id, name));
CREATE TABLE comments  (id INTEGER PRIMARY KEY, version_id INTEGER NOT NULL REFERENCES versions, author_id INTEGER NOT NULL, timestamp_ms INTEGER NOT NULL, body TEXT NOT NULL, resolved INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL);
CREATE TABLE tracklists (id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL REFERENCES projects, name TEXT NOT NULL, locked INTEGER NOT NULL DEFAULT 0);
CREATE TABLE tracklist_items (
  tracklist_id INTEGER NOT NULL REFERENCES tracklists,
  position INTEGER NOT NULL,
  track_id INTEGER NOT NULL REFERENCES tracks,
  branch_id INTEGER REFERENCES branches,   -- follow a branch head...
  version_id INTEGER REFERENCES versions,  -- ...or pin one version
  PRIMARY KEY (tracklist_id, position),
  CHECK ((branch_id IS NULL) <> (version_id IS NULL))
);
CREATE TABLE share_links (id INTEGER PRIMARY KEY, tracklist_id INTEGER NOT NULL REFERENCES tracklists, token_hash TEXT NOT NULL UNIQUE, expires_at TEXT, revoked INTEGER NOT NULL DEFAULT 0);
```

The SQL above is the logical model. The real migrations are Postgres (identity keys, timestamps with time zones, plus sessions, project members and the job queue); see the Implementation tab.

**Rules the code enforces**

- A version's parent must belong to the same track. Cycles are impossible because parents always exist before children.
- Locking a tracklist resolves every branch slot to the version it points at, so a "sent to mastering" snapshot never drifts.
- Comments on an ancestor can be shown on a descendant as "carried from v3", read-only, at the same timestamp. They are flagged because arrangement changes make timestamps drift.
- Derived files (stream copy, waveform peaks) are keyed by `master_sha256`, so the same WAV uploaded twice is stored and transcoded once.

## Streaming and playback

Playback streams a transcoded copy over plain HTTP range requests; the WAV master is only ever downloaded on purpose. No custom streaming protocol is needed.

**Bandwidth budget.** A 24-bit/48 kHz stereo WAV is about 2.3 Mbps (roughly 17 MB a minute). A 256 kbps AAC copy is about 1/9 of that, which keeps three simultaneous listeners in Cebu well inside a 20 Mbps home upload.

**Ingest pipeline**

1. `POST /tracks/:id/versions` streams the multipart upload to a temp file while hashing it (SHA-256). No full file in memory.
2. If the hash already exists, link the version to the existing files and skip to ready.
3. Otherwise move the master to `masters/ab/cd/<sha>.wav` and enqueue a transcode job.
4. The worker (a separate scorcho-worker process claiming jobs from a Postgres queue) runs `ffmpeg` for the AAC stream copy (plus, from M3, our own FLAC encoder for the lossless copy) and `audiowaveform` (or `symphonia` in-process) for peaks JSON, then flips `status` to `ready`.
5. The client polls or listens on SSE for the status change.

**Serving.** `tower-http`'s `ServeDir` already handles `Range`, `ETag` and `If-None-Match`. Stream files and peaks are immutable (content-addressed), so they get `Cache-Control: immutable`.

**Player**

- wavesurfer.js renders from the precomputed peaks, so drawing the waveform never needs the audio to be downloaded and decoded.
- Tracklist playback uses two `<audio>` slots. About 30 s before the current track ends, the idle slot loads the next track's stream URL. On `ended`, swap slots.
- Gapless mode (for segues) decodes only the next track's first few seconds into an `AudioBuffer` and schedules it with `AudioBufferSourceNode.start(t)` at the current track's exact end. Decoding whole albums is avoided: decoded PCM costs about 23 MB per stereo minute.
- Codec: AAC in `.m4a` for Safari compatibility. Opus is the fallback candidate if every collaborator is on Chromium or Firefox. Encoder priming and padding must be trimmed for true gaplessness; verify per codec.

## Lossless codec (FLAC)

We write our own FLAC encoder and decoder in Rust instead of shelling out for it. FLAC is lossless, plays natively in desktop browsers, and stores an exact sample count with no encoder padding, so tracks join gaplessly. AAC through ffmpeg stays the default stream; FLAC is the "hi-fi" mode and the compact archive format.

**Scope**

- **Input:** a WAV parser of our own (RIFF chunks, ` fmt  `, `data`, `WAVE_FORMAT_EXTENSIBLE`), supporting 16- and 24-bit integer PCM, mono or stereo, 44.1 or 48 kHz. Other formats are rejected with a clear error in v1.
- **Encoder:** fixed block size (4096 samples); per frame, try independent, left/side, right/side and mid/side stereo; per subframe, choose the smallest of constant, verbatim, fixed predictors (orders 0–4) and LPC (autocorrelation with a window, Levinson-Durbin, quantised coefficients, orders up to 12); residuals with partitioned Rice coding and a searched partition order; frame header CRC-8, frame CRC-16; STREAMINFO with total samples and MD5 of the decoded audio.
- **Decoder:** the full subset of the format our encoder emits, plus enough of the rest to decode files from the reference encoder (used for tests and in-process waveform peaks).
- **Out of scope:** variable block sizes, seek tables beyond the basics, Ogg FLAC, more than two channels.

**Correctness**

1. Round trip: WAV → our encoder → reference `flac -d` → must equal the original PCM byte for byte.
2. Cross-check: reference `flac` encoder → our decoder → must equal the original.
3. MD5 in STREAMINFO verified by `flac -t` on every test file.
4. Property tests (random PCM, edge cases: silence, full-scale square waves, one-sample tracks) and `cargo fuzz` on the decoder.
5. Benchmarks: compression ratio and encode speed against `flac -5` on the band's real bounces, reported in the README.

**Build order:** bit writer and reader → WAV parser → verbatim and fixed predictors (a valid, poorly compressed file on day 2) → Rice coding with partitions → stereo decorrelation → LPC → decoder → tuning. Every step ends with the round-trip test passing.

**References** (read in this order)

1. [RFC 9639, Free Lossless Audio Codec](https://www.rfc-editor.org/rfc/rfc9639.html) (van Beurden and Weaver, IETF, December 2024). The normative spec for every bit we write. Appendix D walks through decoding three example files byte by byte; use them as the first decoder test vectors.
2. [SHORTEN: Simple lossless and near-lossless waveform compression](https://mi.eng.cam.ac.uk/reports/abstracts/robinson_tr156.html) (Robinson, Cambridge CUED/F-INFENG/TR156, 1994). Where FLAC's fixed predictors, LPC quantisation and Rice coding come from.
3. [Lossless compression of digital audio](https://doi.org/10.1109/79.939834) (Hans and Schafer, IEEE Signal Processing Magazine 18(4), 2001; preprint as [HP Labs HPL-1999-144](https://www.hpl.hp.com/techreports/1999/HPL-1999-144.html)). Survey of the design space, including inter-channel decorrelation and why predictors plus Rice codes are near the practical limit.
4. [Linear prediction: A tutorial review](https://doi.org/10.1109/proc.1975.9792) (Makhoul, Proceedings of the IEEE 63(4), 1975). Autocorrelation method, windowing and the Levinson-Durbin recursion for issue 26.
5. [Practical universal noiseless coding](https://doi.org/10.1117/12.958253) (Rice, SPIE vol. 207, 1979). The origin of Rice codes and adaptive parameter selection, the idea behind partitioned residuals.
6. [The .flac format: linear predictive coding and rice codes](https://uforobot.github.io) (blog post, 2018). A gentle walkthrough of the maths before the papers.

**Implementation references** (read for structure, never copied): the reference encoder libFLAC (xiph/flac on GitHub), especially its LPC window and Rice-parameter search; and [flacenc](https://docs.rs/crate/flacenc/0.1.0), an existing Rust encoder, used as a second benchmark next to `flac -5`.

## Storage and backups

The Z240's drive pool is the source of truth. Its replacement drives are expected around Christmas; until then only test data exists, on the laptop. Cloudflare R2 holds an off-site, encrypted backup and, from Milestone 5, serves the stream copies so playback no longer depends on home upload bandwidth.

| Data | Primary | Backup | Restore target |
| --- | --- | --- | --- |
| WAV masters | NAS, mirrored disks | restic snapshots to R2, nightly | Any single master in minutes; everything in a day |
| Stream copies, peaks | NAS | Not backed up; regenerated from masters | Re-run the worker |
| Postgres (tree, comments, jobs) | NAS | WAL-G continuous WAL archiving and nightly base backups to R2 | Point-in-time recovery; loss of at most about a minute of writes |

**Why R2.** R2 charges no egress, so restores and streaming are free to read; Standard storage is $0.015/GB-month with 10 GB free ([pricing](https://developers.cloudflare.com/r2/pricing/)). At an estimated 100 GB including stems, that is about $1.50 a month. Standard is preferred over Infrequent Access, which adds per-GB retrieval fees and a 30-day minimum.

**Rules**

- RAID or mirroring is not a backup. Only the R2 snapshot counts as one.
- Backups use restic, not a sync, so an accidental delete on the NAS is never propagated.
- The backup credential can write only to the backup bucket. The app's credential cannot touch it.
- A restore drill runs once per milestone: pull a random master from R2 and check its SHA-256.

**Plug-and-play disks**

Adding storage is: plug in a drive, confirm one prompt in the admin page, done. The app never knows how many disks there are.

- **Pool:** btrfs in RAID1 mode. It accepts mixed drive sizes, grows online with `btrfs device add` plus a balance, keeps two copies of every block, and checksums data so silent corruption in a master is detected and repaired from the good copy. btrfs RAID5/6 is avoided because of its known write-hole problem.
- **Detect:** a udev rule notices a new, unpartitioned drive and records it (model, serial, size) as "pending".
- **Confirm, never auto-format:** the admin page shows "New 4 TB drive found. Add to pool? This erases it." Only after a click does a small privileged helper run the add and the rebalance, reporting progress. A drive with existing partitions is never touched.
- **Health:** `smartctl` checks nightly, a weekly `btrfs scrub`, and an alert in the app and by email when a drive degrades or the pool runs in degraded mode. Replacing a drive is the same flow with "replace" instead of "add".
- **App side:** all file access goes through one storage interface (`MediaStore` in `core`, a thin wrapper over the `object_store` crate: a local folder in development, an in-memory store in tests, the drive pool on the server) keyed by content hash. Disks, pools and mount points are invisible to the application code.

The home server is an HP Z240 (16 GB) running Linux, so the full flow is built. It starts on a single 1 TB drive and becomes a mirror, by hand, when the second drive is added (#46), and the flow above handles later drives; see the Implementation tab.

## Access and security

Collaborators reach the app only over Tailscale; nothing on the homelab is publicly exposed until share links ship, and even then only a read-only route is.

**Collaborators**

- Every collaborator joins the tailnet. Tailscale ACLs allow them to reach the app port only, never SSH or the NAS shares.
- The app identifies users with invite-only accounts and session cookies stored in Postgres (see `docs/implementation.md`). Being on the network is not permission; every query checks project membership.

**Share links ("for your ears only")**

- A link is `/l/<token>`, where the token is 32 random bytes, base64url. Only its SHA-256 is stored, so a database leak does not leak working links.
- A link grants stream-only access to one locked tracklist. No masters, no comments, no tree.
- Optional expiry and passphrase (Argon2id-hashed). Links can be revoked instantly.
- Stream URLs handed to link viewers are short-lived (presigned R2 URLs once Milestone 5 lands), so a copied media URL dies within minutes.
- The public route sits behind a Cloudflare Tunnel or a small VPS reverse proxy, so the home IP is never published. Check the provider's terms on serving audio before relying on one.
- Rate limiting on `/l/*` (tower `GovernorLayer` or equivalent) to stop token guessing and hot-linking.

## Timeline

Work started Dec 15 and M0 lands on Dec 17, two weeks later than first planned, so every date moves: finishing Feb 21, with the band using it for real from Jan 14. The codec gets its own milestone right after that, and the last week of February is held back as buffer and polish. Each milestone ends with something deployed and used, not just code merged.


| Milestone | Dates | Exit criteria |
| --- | --- | --- |
| M0 Scaffolding | Thu Dec 17 (one night) | Repo, CI with secret scanning, Axum skeleton and range serving, all on the laptop. The Z240 stack and the Cebu test moved to the Drives milestone |
| M1 Upload, transcode | Dec 18 – Jan 4 (holiday Dec 24–28) | Upload to playable in under a minute; dedupe by SHA-256; worker with leases and retries; CI green; all media through `MediaStore`; `just seed` provides realistic test data |
| Drives | On arrival (expected around Christmas) | Pool built; add-drive flow and health alerts working; Z240 stack deployed; Cebu smoke test passed. Onboarding the band waits for this |
| M2 Player, comments, tree | Jan 5–13 | Timestamped comments per version; branch from any version; tree view; collaborators onboarded |
| M3 FLAC codec | Jan 14–25 | Own encoder and decoder pass the round-trip and cross-check suites; worker produces a FLAC copy; hi-fi toggle in the player |
| M4 Tracklists, playback | Jan 26 – Feb 3 | Ordered tracklists with lock; two-slot prefetch; gapless joins verified in Chrome, Firefox and Safari |
| M5 R2 backup, streaming | Feb 4–12 | WAL-G running; restore drill passes; streams served from R2 via presigned URLs |
| M6 Share links, demo | Feb 13–21 | Token links with expiry and revoke behind a tunnel; rate limiting; README, ADRs and a 60-second demo video |

The work is broken into issues, one PR each: see `docs/issues.md`.

February is the slack. If a milestone slips, February absorbs it; if it runs out, M6's demo polish is cut before backups ever are. The bottlenecks are not coding speed: they are hardware arriving, cross-browser testing, and how quickly collaborators give feedback.

## Engineering workflow

Claude Code writes most first drafts; I own the design, review every diff, and nothing merges that I cannot explain line by line.

**How work flows**

1. Each milestone starts as a short spec in `docs/` (API shape, schema change, acceptance tests). I write it; Claude can critique it.
2. Claude Code implements against the spec on a branch, one PR per feature, small enough to review in one sitting.
3. I review the diff as if a junior wrote it: read every line, run it, and push back on anything unexplained.
4. CI must pass before merge: `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, plus Playwright for the player.

**Due diligence I keep for myself**

- Security-sensitive code (auth, token handling, path handling for uploads, share-link routes) gets a second, adversarial review pass and dedicated tests, including path traversal and token-guessing cases.
- Schema migrations are written and reviewed by hand (`sqlx migrate`), never generated and applied blind.
- Every dependency is checked before it is added: maintenance, licence, and `cargo audit` / `cargo deny` in CI.
- Hard-to-test behaviour (gapless joins, range requests over a slow link) gets a manual test script, run in each desktop browser over a throttled connection.
- A `CLAUDE.md` in the repo holds conventions (error handling with `thiserror`/`anyhow`, no `unwrap` in handlers, logging with `tracing`) so agent output stays consistent.
- Decisions go in short ADRs (`docs/adr/`), so the reasoning behind the design is mine and is written down.

**The codec is held to the spec.** Claude Code writes the codec like the rest of the system, but every codec PR must pass the round-trip and cross-check suites against the reference `flac` tools, cite the RFC 9639 section behind each format decision, and explain its maths clearly enough for me to defend it in a review (ADR-0004).

**Trade-offs worth being able to defend**: why range requests instead of HLS, why content addressing, why a Postgres job queue instead of a message broker, and the trade-offs in the gapless design.

## Risks and open questions

| Risk | Impact | Mitigation |
| --- | --- | --- |
| Home upload too slow for several listeners | Buffering in Cebu | AAC stream copies; move streaming to R2 in Milestone 5 |
| Home power or internet outage | Nobody can work | Accept for v1; move the app to a small VPS if it happens often |
| Browser differences (Safari autoplay, Web Audio unlock, codecs) | Prefetch or gapless breaks in one browser | Test in Chrome, Firefox and Safari every milestone; plain two-slot fallback |
| Scope creep (stems, DAW sync, real-time chat) | Summer ends with nothing shipped | Non-goals list above; anything new goes to a backlog after Milestone 6 |
| Agent-written code nobody fully understands | Bugs that are hard to find and fix | Review rules in Engineering workflow; no merge without explanation |
| Codec work overruns | M4 to M6 slip | Timeboxed to M3; nothing depends on it because AAC stays the default stream; ship fixed predictors first and LPC second |

**Open questions**

- [ ] Which desktop browsers do the collaborators use? Any Safari users decide AAC versus Opus.
- [ ] Do we upload stems as part of a version, or only mixdowns in v1?
- [ ] What is the home upload speed on the current NBN plan?
- [ ] Which hardware for the NAS? Decided: HP Z240, 16 GB.
- [ ] Final name for the project. Decided: Scorcho.

## Measuring success

- Measured from the start: time from upload to playable, bandwidth per listener, time to first sound in Cebu.
- A README with the architecture diagram and links to the ADRs.
- A 60-second demo: upload, comment, branch, play the EP through.
