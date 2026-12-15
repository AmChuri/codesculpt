# Canonical 12-task three-way benchmark (reference solutions, offline) - 2026-12-15

Host: Darwin 25.5.0 arm64 (battery, Low Power Mode). Script tokens: tiktoken o200k_base. Wall time = median of 3 runs incl. process start (host load average 1.42 at the start). Verifier: `bench/verify.py` against `bench/ref_meshes/` (units: metres) plus a stock Blender import of every GLB.

Columns: *Pass* = `verify_mesh().passed` (watertight, 0 non-manifold edges, outward volume, component count, bbox error, Chamfer <= 2.5% and IoU >= 0.80 of the reference, normal consistency); *IoU* = verify.py's 24^3 winding-number IoU (upstream's metric), *exact* = manifold3d boolean IoU; *Chamfer* / *H99* in metres; *Script tok* = the reference script as written, *helper* = the pasted bpy helper header. The Pipe scripts are upstream's canonical scripts (unchanged) for both CodeSculpt and Sculta; the Blender script is the generator of `ref_meshes/`, so its IoU is a round-trip check, not an independent solution. *Upstream IoU* is the Vol IoU in `docs/VERIFICATION_REPORT.md` (Sculta before the fork).

| Arm | Version | Passed | Mean IoU | Min IoU | Mean exact IoU | Mean Chamfer | Median task wall ms | Max peak RSS MB | Script tokens (sum) | of which helper | Blender import |
|---|---|---|---|---|---|---|---|---|---|---|---|
| codesculpt | codesculpt 0.6.0 | 12/12 | 1.000 | 0.997 | 0.998 | 0.0314 | 8 | 6.1 | 967 | 0 | 12/12 |
| sculta | sculta 0.4.6 | 12/12 | 1.000 | 0.997 | 0.998 | 0.0314 | 11 | 6.3 | 967 | 0 | 12/12 |
| blender | Blender 5.2.0 LTS | 12/12 | 1.000 | 1.000 | 1.000 | 0.0317 | 1304 | 260.2 | 9603 | 6336 | 12/12 |

| Task | Arm | Pass | IoU | exact IoU | Upstream IoU | Chamfer | H99 | bbox err | WT | NM | Faces | Wall ms | Peak RSS MB | GLB KB | Script tok | Fail reasons |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| flange_plate | codesculpt | PASS | 1.000 | 0.999 | 1.000 | 0.0357 | 0.0850 | 0.0000 | ok | 0 | 672 | 15 | 6.1 | 20 | 84 |  |
| flange_plate | sculta | PASS | 1.000 | 0.999 | 1.000 | 0.0352 | 0.0853 | 0.0000 | ok | 0 | 676 | 21 | 6.3 | 21 | 84 |  |
| flange_plate | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0359 | 0.0867 | 0.0000 | ok | 0 | 552 | 1321 | 260.0 | 23 | 657 |  |
| l_bracket | codesculpt | PASS | 1.000 | 0.999 | 1.000 | 0.0258 | 0.0605 | 0.0000 | ok | 0 | 294 | 10 | 5.2 | 10 | 99 |  |
| l_bracket | sculta | PASS | 1.000 | 0.999 | 1.000 | 0.0261 | 0.0632 | 0.0000 | ok | 0 | 306 | 13 | 5.1 | 10 | 99 |  |
| l_bracket | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0262 | 0.0645 | 0.0000 | ok | 0 | 226 | 1300 | 260.2 | 10 | 711 |  |
| pipe_tee | codesculpt | PASS | 1.000 | 0.989 | 1.000 | 0.0446 | 0.1098 | 0.0000 | ok | 0 | 516 | 13 | 5.6 | 16 | 87 |  |
| pipe_tee | sculta | PASS | 1.000 | 0.989 | 1.000 | 0.0444 | 0.1101 | 0.0000 | ok | 0 | 516 | 18 | 5.5 | 16 | 87 |  |
| pipe_tee | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0452 | 0.1084 | 0.0000 | ok | 0 | 588 | 1288 | 259.8 | 25 | 711 |  |
| slotted_block | codesculpt | PASS | 1.000 | 1.000 | 1.000 | 0.0413 | 0.1008 | 0.0000 | ok | 0 | 160 | 8 | 4.8 | 6 | 67 |  |
| slotted_block | sculta | PASS | 1.000 | 1.000 | 1.000 | 0.0412 | 0.0999 | 0.0000 | ok | 0 | 160 | 10 | 4.6 | 6 | 67 |  |
| slotted_block | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0417 | 0.1010 | 0.0000 | ok | 0 | 128 | 1308 | 259.1 | 6 | 655 |  |
| stepped_shaft | codesculpt | PASS | 1.000 | 1.000 | 1.000 | 0.0332 | 0.0796 | 0.0000 | ok | 0 | 640 | 8 | 4.2 | 20 | 87 |  |
| stepped_shaft | sculta | PASS | 1.000 | 1.000 | 1.000 | 0.0336 | 0.0835 | 0.0000 | ok | 0 | 640 | 10 | 4.0 | 20 | 87 |  |
| stepped_shaft | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0338 | 0.0835 | 0.0000 | ok | 0 | 636 | 1282 | 259.9 | 27 | 872 |  |
| table_frame | codesculpt | PASS | 1.000 | 1.000 | 1.000 | 0.0237 | 0.0584 | 0.0000 | ok | 0 | 76 | 8 | 4.2 | 4 | 92 |  |
| table_frame | sculta | PASS | 1.000 | 1.000 | 1.000 | 0.0234 | 0.0580 | 0.0000 | ok | 0 | 76 | 8 | 3.8 | 4 | 92 |  |
| table_frame | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0237 | 0.0584 | 0.0000 | ok | 0 | 76 | 1269 | 259.1 | 4 | 625 |  |
| beveled_enclosure | codesculpt | PASS | 1.000 | 0.997 | 0.980 | 0.0359 | 0.0879 | 0.0000 | ok | 0 | 108 | 8 | 4.6 | 4 | 42 |  |
| beveled_enclosure | sculta | PASS | 1.000 | 0.997 | 0.980 | 0.0355 | 0.0877 | 0.0000 | ok | 0 | 108 | 8 | 4.1 | 4 | 42 |  |
| beveled_enclosure | blender | PASS | 1.000 | 1.000 | 0.980 | 0.0360 | 0.0868 | 0.0000 | ok | 0 | 124 | 1277 | 259.1 | 6 | 837 |  |
| hex_nut | codesculpt | PASS | 1.000 | 1.000 | 1.000 | 0.0247 | 0.0595 | 0.0000 | ok | 0 | 176 | 8 | 4.9 | 7 | 47 |  |
| hex_nut | sculta | PASS | 1.000 | 1.000 | 1.000 | 0.0248 | 0.0610 | 0.0000 | ok | 0 | 176 | 10 | 4.6 | 7 | 47 |  |
| hex_nut | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0254 | 0.0620 | 0.0000 | ok | 0 | 176 | 1288 | 259.4 | 8 | 715 |  |
| subdiv_mug | codesculpt | PASS | 1.000 | 1.000 | 1.000 | 0.0266 | 0.0639 | 0.0006 | ok | 0 | 664 | 10 | 5.7 | 16 | 83 |  |
| subdiv_mug | sculta | PASS | 1.000 | 1.000 | 1.000 | 0.0262 | 0.0640 | 0.0006 | ok | 0 | 668 | 18 | 5.4 | 16 | 83 |  |
| subdiv_mug | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0269 | 0.0667 | 0.0000 | ok | 0 | 664 | 1400 | 248.9 | 32 | 1052 |  |
| pedestal_bowl | codesculpt | PASS | 1.000 | 1.000 | 1.000 | 0.0262 | 0.0636 | 0.0000 | ok | 0 | 768 | 8 | 4.3 | 24 | 71 |  |
| pedestal_bowl | sculta | PASS | 1.000 | 1.000 | 1.000 | 0.0256 | 0.0638 | 0.0000 | ok | 0 | 768 | 10 | 4.0 | 23 | 71 |  |
| pedestal_bowl | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0259 | 0.0632 | 0.0000 | ok | 0 | 768 | 2859 | 242.5 | 32 | 940 |  |
| arched_bridge | codesculpt | PASS | 1.000 | 0.998 | 1.000 | 0.0376 | 0.0907 | 0.0000 | ok | 0 | 96 | 8 | 4.7 | 4 | 50 |  |
| arched_bridge | sculta | PASS | 1.000 | 0.998 | 1.000 | 0.0383 | 0.0947 | 0.0000 | ok | 0 | 96 | 35 | 4.2 | 4 | 50 |  |
| arched_bridge | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0377 | 0.0910 | 0.0000 | ok | 0 | 136 | 1348 | 247.9 | 7 | 729 |  |
| chess_pawn | codesculpt | PASS | 0.997 | 0.994 | 0.997 | 0.0218 | 0.0550 | 0.0000 | ok | 0 | 960 | 11 | 4.2 | 24 | 158 |  |
| chess_pawn | sculta | PASS | 0.997 | 0.994 | 0.997 | 0.0220 | 0.0537 | 0.0000 | ok | 0 | 960 | 11 | 4.2 | 24 | 158 |  |
| chess_pawn | blender | PASS | 1.000 | 1.000 | 0.997 | 0.0217 | 0.0526 | 0.0000 | ok | 0 | 1408 | 2180 | 238.1 | 71 | 1099 |  |
