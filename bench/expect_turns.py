"""Tool calls and tool-result tokens an agent spends checking its requirements, with and without expect().

Offline and deterministic: no LLM, no network. Each task is a script with seeded mistakes, the
requirements the user gave, and the edit that fixes each mistake. Three agent policies do the same
work with the real `codesculpt` binary, in two rounds (find the mistakes, then apply the fixes and
confirm them):

  sequential  the tools without expect(), one call per kind of check, as an agent usually works:
              `eval`, then a query run for fits (clearance() / section()), `lint --min-wall` for walls,
              a features() run for holes and `eval --print` for printability.
  batched     the tools without expect(), every query and --print in one `eval` per round (the best case).
  expect      the same script with expect() lines: one `eval` per round says pass/fail and how to fix.

The policies without expect() are given their best case: every mistake is spotted from the numbers in
round 1. Recorded per task and policy: tool calls, tool-result tokens, and the measured values the agent
has to compare with the requirements itself (expect() compares them for it). The expect policy is also
checked: round 1 must fail exactly the seeded checks, and round 2 must pass them all.

    python3 -I bench/expect_turns.py                 # -> bench/results/expect_turns_<date>.{json,md}
    CODESCULPT_BIN=/path/to/codesculpt python3 -I bench/expect_turns.py --no-save

LLM variants: `--llm-prompts FILE` writes, per task, the user prompt and the two system contracts
(with and without the expect() hint) as JSON lines, for a live loop in any harness (bench/README.md).
This script never calls a model.
"""
from __future__ import annotations

import argparse
import datetime as _dt
import json
import os
import re
import subprocess
import sys
import tempfile
from dataclasses import dataclass, field
from pathlib import Path
from typing import Dict, List, Optional, Tuple

BENCH_DIR = Path(__file__).resolve().parent
ROOT_DIR = BENCH_DIR.parent
RESULTS_DIR = BENCH_DIR / "results"

try:  # exact o200k counts when tiktoken is installed, else bytes/4 (as three_way.py)
    import tiktoken

    _ENC = tiktoken.get_encoding("o200k_base")
    TOKEN_METHOD = "o200k_base (tiktoken)"
except Exception:  # noqa: BLE001
    _ENC = None
    TOKEN_METHOD = "bytes/4 estimate (tiktoken not installed)"


def count_tokens(text: str) -> int:
    if _ENC is not None:
        return len(_ENC.encode(text or ""))
    return (len((text or "").encode("utf-8")) + 3) // 4


@dataclass
class Task:
    id: str
    prompt: str  # the user's request, requirements included
    draft: str  # the first script, with the seeded mistakes
    fixes: List[Tuple[str, str]]  # (old, new) edits that fix the mistakes
    expects: List[str]  # the requirements as expect() lines
    failing: List[str]  # checks round 1 must fail (the seeded mistakes)
    queries: List[str] = field(default_factory=list)  # query lines of the batched policy (fits, holes)
    judged: int = 0  # measured values an agent without expect() compares itself
    min_wall: Optional[float] = None  # sequential: one `lint --min-wall` call
    printable: bool = False  # sequential: one `eval --print` call


TASKS = [
    Task(
        id="knob_on_shaft",
        prompt="A 24 mm knob, 16 mm tall, for a 6 mm shaft: snug fit (0.15 mm per side), walls at least 2 mm, "
        "flat on the bed, printable on an A1. Name it `knob`; model the shaft in the bore as `_shaft`.",
        draft='units("mm")\nR = 3.0                       # bore radius\nZ0 = 1\n'
        "knob = cyl(12, 16, z0=Z0, segs=64) | cut(cyl(R, 13, z0=Z0 + 4, segs=48))\n"
        "_shaft = cyl(3, 12, z0=Z0 + 5, segs=48)       # the shaft in the bore\n",
        fixes=[("R = 3.0", "R = 3.15"), ("Z0 = 1", "Z0 = 0")],
        expects=[
            'expect(_shaft, fits=knob, clearance="snug")',
            'expect(knob, size=(24, 24, 16), on_bed=true, min_wall=2, printable="a1")',
        ],
        failing=["fits", "on_bed"],  # the print check passes a part 1 mm up (slicers drop it onto the bed)
        queries=["clearance(_shaft, knob)"],
        judged=5,  # clearance, size, bottom z, wall, print line
        min_wall=2,
        printable=True,
    ),
    Task(
        id="lidded_box",
        prompt="An 80 x 60 x 40 mm box with a plug lid: slip fit (0.25 mm per side), walls at least 1.6 mm. "
        "Name them `base` and `lid`, the lid in place on the box.",
        draft='units("mm")\nbase, lid = lidbox(80, 60, 40, wall=1.2, fit="press", print=false)\n',
        fixes=[("wall=1.2", "wall=1.8"), ('fit="press"', 'fit="slip"')],
        expects=['expect(lid, fits=base, clearance="slip")', "expect(base, size=(80, 60, 40), min_wall=1.6)"],
        failing=["fits", "min_wall"],
        queries=["section(lid, 38)", "section(base, 38)"],
        judged=4,  # two section sizes (the agent works out the gap), size, wall
        min_wall=1.6,
    ),
    Task(
        id="m3_plate",
        prompt="A 60 x 40 x 5 mm mounting plate with four M3 clearance holes (3.4 mm), 10 mm in from each corner, "
        "flat on the bed. Name it `plate`.",
        draft='units("mm")\nD = 3.0\n'
        "plate = box(60, 40, 5, z0=0) | cut(cyl(D / 2, 20, segs=32, at=[(-20, -10, 0), (20, -10, 0), (20, 10, 0)]))\n",
        fixes=[("D = 3.0", "D = 3.4"), ("(20, 10, 0)]", "(20, 10, 0), (-20, 10, 0)]")],
        expects=["expect(plate, size=(60, 40, 5), on_bed=true, holes=4, hole=3.4)"],
        failing=["holes"],
        queries=["features(plate)"],
        judged=4,  # size, bottom z, hole count, hole diameter
    ),
    Task(
        id="name_sign",
        prompt="An 80 x 30 mm name sign, 3 mm plate with 1 mm raised letters (4 mm in all), one solid piece, "
        "printable on an A1. Name it `sign`.",
        draft='units("mm")\n'
        'sign = plaque(80, 30, t=3) | add(text3d("HELLO", height=12, depth=1) | move(0, 0, 3.5))\n',
        fixes=[("move(0, 0, 3.5)", "move(0, 0, 2.99)")],
        expects=['expect(sign, size=(80, 30, 4), bodies=1, printable="a1")'],
        failing=["size", "bodies", "printable"],
        judged=3,  # size, body count (genus / components), print line
        printable=True,
    ),
]


def find_bin() -> Path:
    exe = Path(os.environ.get("CODESCULPT_BIN", ROOT_DIR / "target" / "release" / "codesculpt"))
    if not exe.exists():
        raise SystemExit(f"{exe} missing: cargo build --release -p codesculpt-cli (or set CODESCULPT_BIN)")
    return exe


def run(exe: Path, args: List[str], script: str, work: Path) -> str:
    """One tool call: the script is written to model.sculpt and the output is the tool result."""
    (work / "model.sculpt").write_text(script)
    r = subprocess.run([str(exe), *args, "model.sculpt"], cwd=work, capture_output=True, text=True, timeout=300)
    out = (r.stdout + r.stderr).strip()
    return re.sub(r"\[[\d.]+ ?ms\]", "[ms]", out)  # timing is noise, not information


def fixed(task: Task) -> str:
    src = task.draft
    for old, new in task.fixes:
        if old not in src:
            raise SystemExit(f"{task.id}: fix {old!r} does not apply")
        src = src.replace(old, new)
    return src


def calls_for(policy: str, task: Task, script: str) -> List[Tuple[List[str], str]]:
    """The tool calls of one round: (arguments, script)."""
    ev = ["eval", "--strict", "--terse", "--scene"]
    if policy == "expect":
        return [(ev, script + "\n".join(task.expects) + "\n")]
    if policy == "batched":
        return [(ev + (["--print"] if task.printable else []), script + "".join(q + "\n" for q in task.queries))]
    calls = [(ev, script)]
    if task.queries:  # each task has one kind of query check (fits or holes)
        calls.append((ev, script + "".join(q + "\n" for q in task.queries)))
    if task.min_wall is not None:
        calls.append((["lint", "--min-wall", str(task.min_wall)], script))
    if task.printable:
        calls.append((ev + ["--print"], script))
    return calls


def expect_result(exe: Path, task: Task, script: str, work: Path) -> Dict[str, object]:
    out = run(exe, ["eval", "--strict", "--json", "--scene"], script + "\n".join(task.expects) + "\n", work)
    rep = json.loads(out).get("expect", {})
    return {
        "ok": rep.get("ok"),
        "failed": sorted({c["check"] for c in rep.get("checks", []) if not c["ok"] and not c.get("skipped")}),
        "lines": [c["text"] for c in rep.get("checks", []) if not c["ok"]],
    }


def bench_task(exe: Path, task: Task, work: Path) -> Dict[str, object]:
    row: Dict[str, object] = {"task": task.id, "prompt": task.prompt}
    for policy in ("sequential", "batched", "expect"):
        calls = tokens = 0
        transcript = []
        for script in (task.draft, fixed(task)):
            for args, src in calls_for(policy, task, script):
                out = run(exe, args, src, work)
                calls += 1
                tokens += count_tokens(out)
                transcript.append({"args": args, "result": out})
        row[policy] = {
            "calls": calls,
            "tool_result_tokens": tokens,
            "values_to_judge": 0 if policy == "expect" else task.judged * 2,
            "transcript": transcript,
        }
    first = expect_result(exe, task, task.draft, work)
    second = expect_result(exe, task, fixed(task), work)
    row["expect_found_seeded"] = first["failed"] == sorted(task.failing)
    row["expect_round1_failed"] = first["failed"]
    row["expect_round1_lines"] = first["lines"]
    row["expect_round2_ok"] = bool(second["ok"])
    return row


def summary_md(rows: List[Dict[str, object]], meta: Dict[str, object]) -> str:
    out = [
        f"# expect() turns benchmark ({meta['date']})",
        "",
        f"Offline replay, real `codesculpt` runs, two rounds per task (find, fix + confirm). Tokens: {meta['token_method']}.",
        "Values to judge: measured numbers an agent compares with the requirements itself.",
        "",
        "| Task | sequential calls | batched calls | expect calls | sequential tokens | batched tokens | expect tokens "
        "| values to judge (without / with expect) | expect found the seeded mistakes | fixed script passes |",
        "|---|---|---|---|---|---|---|---|---|---|",
    ]
    tot = {p: [0, 0, 0] for p in ("sequential", "batched", "expect")}
    for r in rows:
        for p in ("sequential", "batched", "expect"):
            d = r[p]
            tot[p][0] += d["calls"]
            tot[p][1] += d["tool_result_tokens"]
            tot[p][2] += d["values_to_judge"]
        out.append(
            f"| {r['task']} | {r['sequential']['calls']} | {r['batched']['calls']} | {r['expect']['calls']} "
            f"| {r['sequential']['tool_result_tokens']} | {r['batched']['tool_result_tokens']} | {r['expect']['tool_result_tokens']} "
            f"| {r['batched']['values_to_judge']} / 0 | {'yes' if r['expect_found_seeded'] else 'NO ' + str(r['expect_round1_failed'])} "
            f"| {'yes' if r['expect_round2_ok'] else 'NO'} |"
        )
    out.append(
        f"| **total** | {tot['sequential'][0]} | {tot['batched'][0]} | {tot['expect'][0]} | {tot['sequential'][1]} "
        f"| {tot['batched'][1]} | {tot['expect'][1]} | {tot['batched'][2]} / 0 | | |"
    )
    out += ["", "Round-1 expect() lines:", ""]
    for r in rows:
        for line in r["expect_round1_lines"]:
            out.append(f"- `{r['task']}`: {line}")
    return "\n".join(out) + "\n"


CONTRACT = (
    "Output ONLY one ```sculpt code block, no prose. The harness runs `codesculpt eval --strict --terse --scene --print "
    "model.sculpt` and shows you the output. Reply DONE (no code) when every requirement is met."
)
EXPECT_HINT = (
    " Write each requirement as an expect() line at the end of the script (e.g. expect(lid, fits=base, clearance=\"slip\")); "
    "the output then has one EXPECT line, or one EXPECT FAIL line per unmet requirement with the fix."
)


def write_llm_prompts(path: Path) -> None:
    with path.open("w") as f:
        for t in TASKS:
            for arm, contract in (("without_expect", CONTRACT), ("with_expect", CONTRACT + EXPECT_HINT)):
                f.write(json.dumps({"task": t.id, "arm": arm, "system_contract": contract, "user": t.prompt,
                                    "grade_with": t.expects}) + "\n")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--tasks", default=",".join(t.id for t in TASKS))
    ap.add_argument("--no-save", action="store_true", help="print the summary only")
    ap.add_argument("--llm-prompts", metavar="FILE", help="write the LLM task variants as JSON lines and exit")
    args = ap.parse_args()
    if args.llm_prompts:
        write_llm_prompts(Path(args.llm_prompts))
        print(f"wrote {len(TASKS) * 2} prompts to {args.llm_prompts}")
        return 0
    exe = find_bin()
    want = [s.strip() for s in args.tasks.split(",") if s.strip()]
    tasks = [t for t in TASKS if t.id in want]
    rows = []
    with tempfile.TemporaryDirectory(prefix="expect_turns_") as tmp:
        for t in tasks:
            rows.append(bench_task(exe, t, Path(tmp)))
    meta = {"date": _dt.date.today().isoformat(), "token_method": TOKEN_METHOD,
            "codesculpt": subprocess.run([str(exe), "--version"], capture_output=True, text=True).stdout.strip()}
    md = summary_md(rows, meta)
    print(md)
    bad = [r["task"] for r in rows if not (r["expect_found_seeded"] and r["expect_round2_ok"])]
    if not args.no_save:
        RESULTS_DIR.mkdir(parents=True, exist_ok=True)
        stem = RESULTS_DIR / f"expect_turns_{meta['date']}"
        stem.with_suffix(".json").write_text(json.dumps({"meta": meta, "tasks": rows}, indent=2, ensure_ascii=False) + "\n")
        stem.with_suffix(".md").write_text(md)
        print(f"Saved {stem.with_suffix('.json').relative_to(ROOT_DIR)} and {stem.with_suffix('.md').relative_to(ROOT_DIR)}")
    if bad:
        print(f"expect() did not find exactly the seeded mistakes, or the fix did not pass: {', '.join(bad)}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
