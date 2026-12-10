# x200 (ThinkPad X200, Core 2 Duo, 2 cores) under kmscon, 2026-12-10

Load: `load.sh on` = one `nice 19 ionice -c3` sha256sum loop per core (2 sha256sum, loadavg 2-4).
kmscon started on tty3 with the ISO flags (`run.sh`), wizard driven by `keyinjector`, frames grabbed with ffmpeg kmsgrab.

## Stale screen after Esc (confirm -> mode picker), 7 runs per cell, rs/go interleaved

Stale = frame 1.5 s and 2.1 s after Esc differs from the frame after `chvt 1; chvt 3` forced repaint.

| kmscon | load | Rust (ratatui) | Go proto |
|---|---|---|---|
| 10.1.0 | sha256sum | 1/7 stale | 2/7 stale (1 never repainted after Esc) |
| 10.1.0 | idle | 0/7 | 1/7 (only the top-left line) |
| 10.1.3 | sha256sum | 0/7 | 0/7 |
| 10.1.3 | idle | 0/7 | 0/7 |

kmscon 10.1.3 logged 26 `atomic pageflip failed` lines (24 under load) and recovered each time.
All 56 runs exited rc=130 (Ctrl+C at the end, as scripted).

## Startup and step latency (bench.py, ms, median (max))

| | idle warm first | idle next | load warm first | load next | idle cold first | load cold first |
|---|---|---|---|---|---|---|
| gum (bash) | 422 (497) | 419 | 602 (694) | 565 (621) | 543 | 806 |
| Go proto | 32 (34) | 17 | 37 (90) | 17 (34) | 118 | 200 |
| Rust | 18 (20) | 4 | 21 (33) | 3 (21) | 64 | 86 |

Scripts: `../../x200/` (session.sh, kfix.sh, matrix.sh, check.py). Shots: `shots/`, per-run verdicts `shots/check.json`.
