# crates/codec

WAV parsing and a FLAC encoder and decoder, written from scratch against RFC 9639 (https://www.rfc-editor.org/rfc/rfc9639.html). No codec crates as dependencies (`md-5` for STREAMINFO is the one allowed exception).

How to work here:
- Cite the RFC 9639 section for every format decision, in a short comment next to the code that implements it. Appendix D's example files are the first decoder test vectors.
- Build in this order, each step ending with the round-trip test passing: bit writer and reader, WAV parser, verbatim and fixed predictors, partitioned Rice coding, stereo decorrelation, LPC, decoder, tuning.
- Integer arithmetic in the bitstream path; `f64` only for LPC analysis, whose quantised coefficients are what's stored.
- Each PR explains the maths it adds in plain English (what the predictor does, why the Rice parameter search works) so Jared can explain it in an interview.

Correctness bar (from `docs/design.md`, "Lossless codec"):
1. WAV → our encoder → `flac -d` must equal the original PCM byte for byte.
2. Reference `flac` encoder → our decoder must equal the original.
3. `flac -t` passes (STREAMINFO MD5 verified) on every test file.
4. Property tests on random PCM and edge cases (silence, full-scale square waves, 1-sample tracks); `cargo fuzz` on the decoder.

Test audio is generated in code (tones, silence, noise, random PCM). Never commit recordings; the band's music must not enter this public repo.
