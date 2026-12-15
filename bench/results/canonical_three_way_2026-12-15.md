# Canonical 12-task three-way benchmark (reference solutions, offline) - 2026-12-15

Host: Darwin 25.5.0 arm64 (battery). Script tokens: tiktoken o200k_base. Wall time = median of 3 runs incl. process start (host load average 5.08 at the start). Verifier: `bench/verify.py` against `bench/ref_meshes/` (units: metres) plus a stock Blender import of every GLB.

Columns: *Pass* = `verify_mesh().passed` (watertight, 0 non-manifold edges, outward volume, component count, bbox error, Chamfer <= 2.5% and IoU >= 0.80 of the reference, normal consistency); *IoU* = verify.py's 24^3 winding-number IoU (upstream's metric), *exact* = manifold3d boolean IoU; *Chamfer* / *H99* in metres; *Script tok* = the reference script as written, *helper* = the pasted bpy helper header. The Pipe scripts are upstream's canonical scripts (unchanged) for both CodeSculpt and Sculta; the Blender script is the generator of `ref_meshes/`, so its IoU is a round-trip check, not an independent solution. *Upstream IoU* is the Vol IoU in `docs/VERIFICATION_REPORT.md` (Sculta before the fork).

| Arm | Version | Passed | Mean IoU | Min IoU | Mean exact IoU | Mean Chamfer | Median task wall ms | Max peak RSS MB | Script tokens (sum) | of which helper | Blender import |
|---|---|---|---|---|---|---|---|---|---|---|---|
| codesculpt | codesculpt 0.6.0 | 12/12 | 1.000 | 0.997 | 0.998 | 0.0315 | 7 | 6.0 | 967 | 0 | 12/12 |
| sculta | sculta 0.4.6 | 12/12 | 1.000 | 0.997 | 0.998 | 0.0314 | 8 | 6.3 | 967 | 0 | 12/12 |
| blender | Blender 5.2.0 LTS | 12/12 | 1.000 | 1.000 | 1.000 | 0.0317 | 868 | 260.5 | 9603 | 6336 | 12/12 |

| Task | Arm | Pass | IoU | exact IoU | Upstream IoU | Chamfer | H99 | bbox err | WT | NM | Faces | Wall ms | Peak RSS MB | GLB KB | Script tok | Fail reasons |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| flange_plate | codesculpt | PASS | 1.000 | 0.999 | 1.000 | 0.0359 | 0.0856 | 0.0000 | ok | 0 | 672 | 10 | 6.0 | 20 | 84 |  |
| flange_plate | sculta | PASS | 1.000 | 0.999 | 1.000 | 0.0354 | 0.0858 | 0.0000 | ok | 0 | 676 | 15 | 6.3 | 21 | 84 |  |
| flange_plate | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0359 | 0.0846 | 0.0000 | ok | 0 | 552 | 877 | 259.9 | 23 | 657 |  |
| l_bracket | codesculpt | PASS | 1.000 | 0.999 | 1.000 | 0.0255 | 0.0602 | 0.0000 | ok | 0 | 294 | 7 | 5.1 | 10 | 99 |  |
| l_bracket | sculta | PASS | 1.000 | 0.999 | 1.000 | 0.0262 | 0.0634 | 0.0000 | ok | 0 | 306 | 10 | 5.1 | 10 | 99 |  |
| l_bracket | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0264 | 0.0634 | 0.0000 | ok | 0 | 226 | 887 | 260.5 | 10 | 711 |  |
| pipe_tee | codesculpt | PASS | 1.000 | 0.989 | 1.000 | 0.0454 | 0.1056 | 0.0000 | ok | 0 | 516 | 10 | 5.5 | 16 | 87 |  |
| pipe_tee | sculta | PASS | 1.000 | 0.989 | 1.000 | 0.0449 | 0.1084 | 0.0000 | ok | 0 | 516 | 12 | 5.5 | 16 | 87 |  |
| pipe_tee | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0457 | 0.1113 | 0.0000 | ok | 0 | 588 | 884 | 259.7 | 25 | 711 |  |
| slotted_block | codesculpt | PASS | 1.000 | 1.000 | 1.000 | 0.0415 | 0.1022 | 0.0000 | ok | 0 | 160 | 7 | 4.8 | 6 | 67 |  |
| slotted_block | sculta | PASS | 1.000 | 1.000 | 1.000 | 0.0411 | 0.1001 | 0.0000 | ok | 0 | 160 | 7 | 4.6 | 6 | 67 |  |
| slotted_block | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0414 | 0.1014 | 0.0000 | ok | 0 | 128 | 878 | 259.4 | 6 | 655 |  |
| stepped_shaft | codesculpt | PASS | 1.000 | 1.000 | 1.000 | 0.0335 | 0.0832 | 0.0000 | ok | 0 | 640 | 16 | 4.3 | 20 | 87 |  |
| stepped_shaft | sculta | PASS | 1.000 | 1.000 | 1.000 | 0.0333 | 0.0817 | 0.0000 | ok | 0 | 640 | 8 | 4.0 | 20 | 87 |  |
| stepped_shaft | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0342 | 0.0820 | 0.0000 | ok | 0 | 636 | 922 | 254.8 | 27 | 872 |  |
| table_frame | codesculpt | PASS | 1.000 | 1.000 | 1.000 | 0.0237 | 0.0567 | 0.0000 | ok | 0 | 76 | 7 | 4.1 | 4 | 92 |  |
| table_frame | sculta | PASS | 1.000 | 1.000 | 1.000 | 0.0234 | 0.0577 | 0.0000 | ok | 0 | 76 | 7 | 3.9 | 4 | 92 |  |
| table_frame | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0238 | 0.0567 | 0.0000 | ok | 0 | 76 | 873 | 259.1 | 4 | 625 |  |
| beveled_enclosure | codesculpt | PASS | 1.000 | 0.997 | 0.980 | 0.0359 | 0.0840 | 0.0000 | ok | 0 | 108 | 7 | 4.6 | 4 | 42 |  |
| beveled_enclosure | sculta | PASS | 1.000 | 0.997 | 0.980 | 0.0357 | 0.0851 | 0.0000 | ok | 0 | 108 | 7 | 4.1 | 4 | 42 |  |
| beveled_enclosure | blender | PASS | 1.000 | 1.000 | 0.980 | 0.0353 | 0.0850 | 0.0000 | ok | 0 | 124 | 820 | 259.3 | 6 | 837 |  |
| hex_nut | codesculpt | PASS | 1.000 | 1.000 | 1.000 | 0.0249 | 0.0588 | 0.0000 | ok | 0 | 176 | 7 | 4.8 | 7 | 47 |  |
| hex_nut | sculta | PASS | 1.000 | 1.000 | 1.000 | 0.0247 | 0.0588 | 0.0000 | ok | 0 | 176 | 7 | 4.6 | 7 | 47 |  |
| hex_nut | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0250 | 0.0607 | 0.0000 | ok | 0 | 176 | 846 | 259.4 | 8 | 715 |  |
| subdiv_mug | codesculpt | PASS | 1.000 | 1.000 | 1.000 | 0.0267 | 0.0635 | 0.0006 | ok | 0 | 664 | 10 | 5.6 | 16 | 83 |  |
| subdiv_mug | sculta | PASS | 1.000 | 1.000 | 1.000 | 0.0264 | 0.0636 | 0.0006 | ok | 0 | 668 | 13 | 5.4 | 16 | 83 |  |
| subdiv_mug | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0268 | 0.0625 | 0.0000 | ok | 0 | 664 | 863 | 259.9 | 32 | 1052 |  |
| pedestal_bowl | codesculpt | PASS | 1.000 | 1.000 | 1.000 | 0.0260 | 0.0647 | 0.0000 | ok | 0 | 768 | 7 | 4.2 | 24 | 71 |  |
| pedestal_bowl | sculta | PASS | 1.000 | 1.000 | 1.000 | 0.0263 | 0.0627 | 0.0000 | ok | 0 | 768 | 7 | 4.0 | 23 | 71 |  |
| pedestal_bowl | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0259 | 0.0627 | 0.0000 | ok | 0 | 768 | 851 | 257.9 | 32 | 940 |  |
| arched_bridge | codesculpt | PASS | 1.000 | 0.998 | 1.000 | 0.0376 | 0.0912 | 0.0000 | ok | 0 | 96 | 7 | 4.6 | 4 | 50 |  |
| arched_bridge | sculta | PASS | 1.000 | 0.998 | 1.000 | 0.0377 | 0.0911 | 0.0000 | ok | 0 | 96 | 8 | 4.2 | 4 | 50 |  |
| arched_bridge | blender | PASS | 1.000 | 1.000 | 1.000 | 0.0381 | 0.0936 | 0.0000 | ok | 0 | 136 | 857 | 259.1 | 7 | 729 |  |
| chess_pawn | codesculpt | PASS | 0.997 | 0.994 | 0.997 | 0.0220 | 0.0529 | 0.0000 | ok | 0 | 960 | 7 | 4.2 | 24 | 158 |  |
| chess_pawn | sculta | PASS | 0.997 | 0.994 | 0.997 | 0.0219 | 0.0533 | 0.0000 | ok | 0 | 960 | 7 | 4.2 | 24 | 158 |  |
| chess_pawn | blender | PASS | 1.000 | 1.000 | 0.997 | 0.0215 | 0.0516 | 0.0000 | ok | 0 | 1408 | 814 | 258.2 | 71 | 1099 |  |
