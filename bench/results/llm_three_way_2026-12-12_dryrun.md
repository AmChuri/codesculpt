# LLM three-way maker benchmark - 2026-12-12 (DRY RUN, fake model)

Trials 3, max turns 3, temperature 0.0, max_tokens 4000, tokens: estimate bytes/4 (tiktoken not installed).

| Model | Arm | Pass@1 | Pass@3 | 1st-turn | Turns | Sys tok | Prompt tok | Compl tok | Tool-result tok | Tool ms | Cost $ | $/solved |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| fake | blender | 1.00 | 1.00 | 0.86 | 1.14 | 166 | 569 | 873 | 26 | 1367.4 | 0.0 | 0.0 |
| fake | codesculpt | 0.86 | 0.86 | 0.76 | 1.38 | 1396 | 2299 | 76 | 28 | 18.2 | 0.0 | 0.0 |
| fake | sculta | 0.86 | 0.86 | 0.71 | 1.43 | 711 | 1366 | 99 | 22 | 27.6 | 0.0 | 0.0 |
