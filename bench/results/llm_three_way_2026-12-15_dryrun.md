# LLM three-way maker benchmark - 2026-12-15 (DRY RUN, fake model)

Trials 3, max turns 3, temperature 0.0, max_tokens 4000, tokens: tiktoken o200k_base.

| Model | Arm | Pass@1 | Pass@3 | 1st-turn | Turns | Sys tok | Prompt tok | Compl tok | Tool-result tok | Tool ms | Cost $ | $/solved |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| fake | blender | 1.00 | 1.00 | 0.86 | 1.14 | 164 | 705 | 1206 | 34 | 1497.6 | 0.0 | 0.0 |
| fake | codesculpt | 1.00 | 1.00 | 0.86 | 1.14 | 2014 | 2636 | 114 | 5 | 15.1 | 0.0 | 0.0 |
| fake | sculta | 0.86 | 0.86 | 0.71 | 1.43 | 1017 | 1927 | 196 | 23 | 21.4 | 0.0 | 0.0 |
