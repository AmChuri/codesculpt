# expect() turns benchmark (2026-12-25)

Offline replay, real `codesculpt` runs, two rounds per task (find, fix + confirm). Tokens: bytes/4 estimate (tiktoken not installed).
Values to judge: measured numbers an agent compares with the requirements itself.

| Task | sequential calls | batched calls | expect calls | sequential tokens | batched tokens | expect tokens | values to judge (without / with expect) | expect found the seeded mistakes | fixed script passes |
|---|---|---|---|---|---|---|---|---|---|
| knob_on_shaft | 8 | 2 | 2 | 231 | 116 | 118 | 10 / 0 | yes | yes |
| lidded_box | 6 | 2 | 2 | 378 | 220 | 159 | 8 / 0 | yes | yes |
| m3_plate | 4 | 2 | 2 | 597 | 541 | 89 | 8 / 0 | yes | yes |
| name_sign | 4 | 2 | 2 | 151 | 96 | 157 | 6 / 0 | yes | yes |
| **total** | 22 | 8 | 8 | 1357 | 973 | 523 | 32 / 0 | | |

Round-1 expect() lines:

- `knob_on_shaft`: _shaft fits knob: clearance 0 per side, want 0.15±0.05 (fit("snug")); too tight: make _shaft 0.3 smaller across (0.15 per side)
- `knob_on_shaft`: knob bottom at z=1, want 0; add | align_z0() (or | lay_flat())
- `lidded_box`: lid fits base: clearance 0.1 per side, want 0.25±0.05 (fit("slip")); too tight: make lid 0.3 smaller across (0.15 per side)
- `lidded_box`: base wall 1.19 (thinnest 1%, median 1.2), want >= 1.6; thicken it by 0.41
- `m3_plate`: plate has 3 round holes (d3 x3), want 4 x d3.4±0.1; make the d3 holes 0.4 wider
- `name_sign`: sign size 80 x 30 x 4.5, want 80 x 30 x 4 ±0.1: z 0.5 over
- `name_sign`: sign has 6 separate bodies, want 1; join them (overlap them and add/union) or make them separate parts
- `name_sign`: sign printable a1/pla: 2 issues: 5 unsupported ceiling 244 mm² from z=3.5 on 'sign' (support, chamfer or lay_flat); 5 floating islands from z=3.5 on 'sign'
