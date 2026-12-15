# Canonical 12-task three-way benchmark (reference solutions, offline) - 2026-12-15

Host: Darwin 25.5.0 arm64. Script tokens: tiktoken o200k_base. Wall time = median of 3 runs incl. process start (host load average 3.6 at the start). Verifier: `bench/verify.py` against `bench/ref_meshes/` (units: metres) plus a stock Blender import of every GLB.

Columns: *Pass* = `verify_mesh().passed` (watertight, 0 non-manifold edges, outward volume, component count, bbox error, Chamfer <= 2.5% and IoU >= 0.80 of the reference, normal consistency); *IoU* = verify.py's 24^3 winding-number IoU (upstream's metric), *exact* = manifold3d boolean IoU; *Chamfer* / *H99* in metres; *Script tok* = the reference script as written, *helper* = the pasted bpy helper header. The Pipe scripts are upstream's canonical scripts (unchanged) for both CodeSculpt and Sculta; the Blender script is the generator of `ref_meshes/`, so its IoU is a round-trip check, not an independent solution. *Upstream IoU* is the Vol IoU in `docs/VERIFICATION_REPORT.md` (Sculta before the fork).

| Arm | Version | Passed | Mean IoU | Min IoU | Mean exact IoU | Mean Chamfer | Median task wall ms | Max peak RSS MB | Script tokens (sum) | of which helper | Blender import |
|---|---|---|---|---|---|---|---|---|---|---|---|
| codesculpt | codesculpt 0.6.0 | 12/12 | 1.000 | 0.997 | 0.998 | 0.0315 | 9 | 6.0 | 967 | 0 | 12/12 |
| sculta | sculta 0.4.6 | 12/12 | 1.000 | 0.997 | 0.998 | 0.0315 | 11 | 6.3 | 967 | 0 | 12/12 |
| blender | Blender 5.2.0 LTS | 12/12 | 1.000 | 1.000 | 1.000 | 0.0316 | 1293 | 260.0 | 9603 | 6336 | 12/12 |

| Task | Arm | Pass | IoU | exact IoU | Upstream IoU | Chamfer | H99 | bbox err | WT | NM | Faces | Wall ms | Peak RSS MB | GLB KB | Script tok | Fail reasons |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| flange_plate | codesculpt | PASS | 1.000 | 0.999 | 1.000 | 0.0354 | 0.0867 | 0.0000 | ok | 0 | 672 | 13 | 6.0 | 20 | 84 |  |
| flange_plate | sculta | PASS | 1.000 | 0.999 | 1.000 | 0.0356 | 0.0866 | 0.0000 | ok | 0 | 676 | 23 | 6.3 | 21 | 84 |  |
| flange_plate | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0357 | 0.0844 | 0.0000 | ok | 0 | 552 | 1290 | 259.7 | 23 | 657 |  |
| l_bracket | codesculpt | PASS | 1.000 | 0.999 | 1.000 | 0.0261 | 0.0617 | 0.0000 | ok | 0 | 294 | 11 | 5.1 | 10 | 99 |  |
| l_bracket | sculta | PASS | 1.000 | 0.999 | 1.000 | 0.0262 | 0.0649 | 0.0000 | ok | 0 | 306 | 13 | 5.1 | 10 | 99 |  |
| l_bracket | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0262 | 0.0634 | 0.0000 | ok | 0 | 226 | 1260 | 259.3 | 10 | 711 |  |
| pipe_tee | codesculpt | PASS | 1.000 | 0.989 | 1.000 | 0.0448 | 0.1106 | 0.0000 | ok | 0 | 516 | 13 | 5.5 | 16 | 87 |  |
| pipe_tee | sculta | PASS | 1.000 | 0.989 | 1.000 | 0.0451 | 0.1088 | 0.0000 | ok | 0 | 516 | 17 | 5.5 | 16 | 87 |  |
| pipe_tee | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0451 | 0.1124 | 0.0000 | ok | 0 | 588 | 1273 | 259.8 | 25 | 711 |  |
| slotted_block | codesculpt | PASS | 1.000 | 1.000 | 1.000 | 0.0414 | 0.1043 | 0.0000 | ok | 0 | 160 | 8 | 4.8 | 6 | 67 |  |
| slotted_block | sculta | PASS | 1.000 | 1.000 | 1.000 | 0.0416 | 0.1010 | 0.0000 | ok | 0 | 160 | 11 | 4.7 | 6 | 67 |  |
| slotted_block | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0414 | 0.1004 | 0.0000 | ok | 0 | 128 | 1261 | 259.4 | 6 | 655 |  |
| stepped_shaft | codesculpt | PASS | 1.000 | 1.000 | 1.000 | 0.0339 | 0.0817 | 0.0000 | ok | 0 | 640 | 8 | 4.2 | 20 | 87 |  |
| stepped_shaft | sculta | PASS | 1.000 | 1.000 | 1.000 | 0.0335 | 0.0800 | 0.0000 | ok | 0 | 640 | 11 | 4.0 | 20 | 87 |  |
| stepped_shaft | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0340 | 0.0844 | 0.0000 | ok | 0 | 636 | 1306 | 260.0 | 27 | 872 |  |
| table_frame | codesculpt | PASS | 1.000 | 1.000 | 1.000 | 0.0237 | 0.0556 | 0.0000 | ok | 0 | 76 | 8 | 4.2 | 4 | 92 |  |
| table_frame | sculta | PASS | 1.000 | 1.000 | 1.000 | 0.0233 | 0.0572 | 0.0000 | ok | 0 | 76 | 8 | 3.9 | 4 | 92 |  |
| table_frame | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0237 | 0.0574 | 0.0000 | ok | 0 | 76 | 1290 | 259.6 | 4 | 625 |  |
| beveled_enclosure | codesculpt | PASS | 1.000 | 0.997 | 0.980 | 0.0358 | 0.0883 | 0.0000 | ok | 0 | 108 | 8 | 4.6 | 4 | 42 |  |
| beveled_enclosure | sculta | PASS | 1.000 | 0.997 | 0.980 | 0.0354 | 0.0859 | 0.0000 | ok | 0 | 108 | 8 | 4.1 | 4 | 42 |  |
| beveled_enclosure | blender | PASS | 1.000 | 1.000 | 0.980 | 0.0359 | 0.0872 | 0.0000 | ok | 0 | 124 | 1294 | 259.6 | 6 | 837 |  |
| hex_nut | codesculpt | PASS | 1.000 | 1.000 | 1.000 | 0.0248 | 0.0605 | 0.0000 | ok | 0 | 176 | 8 | 4.9 | 7 | 47 |  |
| hex_nut | sculta | PASS | 1.000 | 1.000 | 1.000 | 0.0251 | 0.0635 | 0.0000 | ok | 0 | 176 | 10 | 4.5 | 7 | 47 |  |
| hex_nut | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0251 | 0.0605 | 0.0000 | ok | 0 | 176 | 1293 | 259.4 | 8 | 715 |  |
| subdiv_mug | codesculpt | PASS | 1.000 | 1.000 | 1.000 | 0.0267 | 0.0643 | 0.0006 | ok | 0 | 664 | 10 | 5.7 | 16 | 83 |  |
| subdiv_mug | sculta | PASS | 1.000 | 1.000 | 1.000 | 0.0267 | 0.0646 | 0.0006 | ok | 0 | 668 | 16 | 5.4 | 16 | 83 |  |
| subdiv_mug | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0265 | 0.0657 | 0.0000 | ok | 0 | 664 | 1310 | 259.8 | 32 | 1052 |  |
| pedestal_bowl | codesculpt | PASS | 1.000 | 1.000 | 1.000 | 0.0261 | 0.0645 | 0.0000 | ok | 0 | 768 | 11 | 4.3 | 24 | 71 |  |
| pedestal_bowl | sculta | PASS | 1.000 | 1.000 | 1.000 | 0.0256 | 0.0614 | 0.0000 | ok | 0 | 768 | 10 | 4.0 | 23 | 71 |  |
| pedestal_bowl | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0257 | 0.0615 | 0.0000 | ok | 0 | 768 | 1311 | 258.3 | 32 | 940 |  |
| arched_bridge | codesculpt | PASS | 1.000 | 0.998 | 1.000 | 0.0376 | 0.0921 | 0.0000 | ok | 0 | 96 | 8 | 4.6 | 4 | 50 |  |
| arched_bridge | sculta | PASS | 1.000 | 0.998 | 1.000 | 0.0377 | 0.0924 | 0.0000 | ok | 0 | 96 | 11 | 4.2 | 4 | 50 |  |
| arched_bridge | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0380 | 0.0873 | 0.0000 | ok | 0 | 136 | 1300 | 259.4 | 7 | 729 |  |
| chess_pawn | codesculpt | PASS | 0.997 | 0.994 | 0.997 | 0.0215 | 0.0507 | 0.0000 | ok | 0 | 960 | 10 | 4.2 | 24 | 158 |  |
| chess_pawn | sculta | PASS | 0.997 | 0.994 | 0.997 | 0.0217 | 0.0523 | 0.0000 | ok | 0 | 960 | 10 | 4.2 | 24 | 158 |  |
| chess_pawn | blender | PASS | 1.000 | 1.000 | 0.997 | 0.0216 | 0.0539 | 0.0000 | ok | 0 | 1408 | 1304 | 258.1 | 71 | 1099 |  |
