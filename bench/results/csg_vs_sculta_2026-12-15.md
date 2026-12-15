# Boolean speed: CodeSculpt 0.6.0 vs Sculta 0.4.6 - 2026-12-15

Host: Darwin 25.5.0 arm64 (Apple silicon). `python3 bench/csg_bench.py --baseline <sculta> --reps 5`:
median in-process eval time (`OK [x ms]`, process start excluded) of every `bench/csg/*.sculpt`
workload under `eval --strict`. CodeSculpt = `target/release/codesculpt` 0.6.0 (main after the
2026-12-15 upstream ports); Sculta = 0.4.6 at the fork commit `ef4024e`, built by
`bench/three_way.py` from a `git archive` of that commit. Every run is watertight (`WT=ok NM=0 B=0`).

| workload | faces | volume | CodeSculpt ms | Sculta 0.4.6 ms | speed-up | same genus and volume |
|---|---|---|---|---|---|---|
| bracket_agent | 3234 | 71038.2 | 48.3 | 133.3 | 2.8x | no (genus 15 vs 19) |
| chain40_holes | 5578 | 91.006 | 36.7 | 264.2 | 7.2x | yes |
| flange72_batch | 10148 | 60.783 | 65.1 | 349.9 | 5.4x | yes |
| mill_slots_bores | 1688 | 103.503 | 11.3 | 84.2 | 7.4x | yes |
| plate100_batch | 13330 | 46.488 | 81.7 | 1062.0 | 13.0x | yes |
| plate20_batch | 2736 | 29.298 | 19.6 | 39.7 | 2.0x | yes |
| seq24_bosses_union | 3140 | 35.057 | 14.7 | 164.4 | 11.2x | yes |
| seq30_holes | 4192 | 29.326 | 30.6 | 482.1 | 15.8x | yes |

Total: 2579.7 ms -> 308.0 ms (8.4x). `bracket_agent` builds a solid with a different genus (15
vs 19), so its time is not like for like and the README quotes only workloads that build the same
solid (`plate100_batch` 13.0x, `seq30_holes` 15.8x).
