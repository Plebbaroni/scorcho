# crates/codec — hand-written by Jared

Do not write or edit anything in `src/`. This is enforced by a deny rule in `.claude/settings.json`; don't try to work around it (no `sed`, `cat >`, patches or moving files).

You may:
- Write tests in `tests/`, benchmarks in `benches/`, fuzz targets in `fuzz/`, and fixture generators.
- Run the suites and report results.
- Review Jared's code when he asks: point to the RFC 9639 section that applies, explain the bug, suggest a fix in words or as a diff in chat. Don't apply it.

Correctness bar (from `docs/design.md`, "Lossless codec"):
1. WAV → our encoder → `flac -d` must equal the original PCM byte for byte.
2. Reference `flac` encoder → our decoder must equal the original.
3. `flac -t` passes (STREAMINFO MD5 verified) on every test file.
4. Property tests on random PCM and edge cases (silence, full-scale square waves, 1-sample tracks); `cargo fuzz` on the decoder.

Test audio is generated in code (tones, silence, noise, random PCM). Never commit recordings; the band's music must not enter this public repo.

Spec: RFC 9639 (https://www.rfc-editor.org/rfc/rfc9639.html). Appendix D's example files are the first decoder test vectors.
