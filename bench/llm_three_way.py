"""LLM three-way benchmark loop: CodeSculpt vs Sculta 0.4.6 vs Blender on the maker suite.

Each (model, arm, task) gets `--trials` independent trials (default 3). A trial is a short repair
loop of up to `--max-turns` turns (default 3): the model writes a script, the harness runs it with
the arm's tool (same runner as bench/three_way.py), grades the parts with the maker checks, and
feeds failures back as the tool result. Every arm gets the same user prompt, temperature,
completion cap, turn cap and feedback format; the system prompt is the tool's own spec text plus
a short shared output contract, and its token count is recorded (`--system-budget` refuses to run
when an arm's system prompt is over the budget).

Recorded per trial: pass, passing turn, prompt / completion tokens (API usage), tool-result tokens
(feedback we send back), turns and tool calls, per-call run time, cost (OpenRouter `usage.cost`
when returned, else a price-table estimate). Summary per (model, arm): Pass@1 and Pass@3
(unbiased pass@k over trials), first-turn pass rate, token means and cost per solved task.

Safety: the default model is `fake`, a local stub that replies with the arm's reference solution
(and a deliberately broken script on some first turns, to exercise the repair loop). No network
call happens unless `--live` is given together with real OpenRouter model ids and
OPENROUTER_API_KEY.

  python3.13 -I bench/llm_three_way.py                                  # dry run, fake model
  python3.13 -I bench/llm_three_way.py --tasks peg_joint --arms codesculpt,blender
  OPENROUTER_API_KEY=... python3.13 -I bench/llm_three_way.py --live \\
      --models anthropic/claude-opus-5.5,google/gemini-4-neon,openai/gpt-6.2-astra,tencent/hy4-flash
"""
from __future__ import annotations

import argparse
import concurrent.futures
import datetime as _dt
import json
import math
import os
import re
import statistics
import subprocess
import sys
import threading
import time
import urllib.request
from pathlib import Path
from typing import Any, Dict, List, Optional, Tuple

BENCH_DIR = Path(__file__).resolve().parent
if str(BENCH_DIR) not in sys.path:
    sys.path.insert(0, str(BENCH_DIR))

import maker_tasks as mt  # noqa: E402
import three_way as tw  # noqa: E402

LIVE_MODELS = [
    "anthropic/claude-opus-5.5",
    "google/gemini-4-neon",
    "openai/gpt-6.2-astra",
    "tencent/hy4-flash",
]
# USD per 1M tokens (prompt, completion); only used when OpenRouter does not return usage.cost.
PRICING_PER_M = {
    "anthropic/claude-opus-5.5": (5.0, 25.0),
    "google/gemini-4-neon": (2.0, 12.0),
    "openai/gpt-6.2-astra": (2.5, 15.0),
    "tencent/hy4-flash": (0.1, 0.4),
}
SPEC_TOPICS = {"codesculpt": ["maker", "remesh"], "sculta": ["curves", "remesh"]}
FENCE = {"codesculpt": "sculpt", "sculta": "sculpt", "blender": "python"}

BLENDER_LOCK = threading.Lock()  # one Blender at a time keeps RAM / timing sane
WRITE_LOCK = threading.Lock()

# ----------------------------------------------------------------------------------------------
# System prompts (tool's own spec + shared contract)
# ----------------------------------------------------------------------------------------------

PIPE_CONTRACT = (
    "Output ONLY one ```sculpt code block, no prose. The harness runs `{tool} eval --scene --out scene.glb "
    "model.sculpt`: every named part is exported (prefix helper meshes with `_` so they are not). Files named "
    "in the task are at the absolute paths given."
)
BPY_CONTRACT = """You are a 3D modelling agent writing headless Python scripts for Blender {version} (`bpy` / `bmesh`).
- Start from an empty scene (`bpy.ops.wm.read_factory_settings(use_empty=True)`).
- Z-up; 1 Blender unit = 1 mm (type millimetre numbers directly, do not change the unit scale).
- Name every final mesh object exactly as the task asks; delete (or hide) cutters and helpers; convert text and curves to meshes; apply modifiers.
- Colours: give an object a material whose Principled BSDF Base Color is the requested RGB.
- Do NOT export: the harness appends a footer that exports every visible mesh object to glTF.
- Output ONLY one ```python code block, no prose."""


def system_prompt(arm: tw.Arm) -> str:
    if arm.kind == "bpy":
        ver = (arm.version or "").replace("Blender", "").strip() or "5.x"
        return BPY_CONTRACT.format(version=ver)
    spec = subprocess.check_output([str(arm.exe), "spec"], text=True).strip()
    for topic in SPEC_TOPICS.get(arm.name, []):
        r = subprocess.run([str(arm.exe), "spec", "--topic", topic], capture_output=True, text=True)
        if r.returncode == 0 and r.stdout.strip():
            spec += "\n" + r.stdout.strip()
    tool = "codesculpt" if arm.name == "codesculpt" else "sculta"
    return f"You are a 3D CAD agent using {tool}.\n{spec}\n" + PIPE_CONTRACT.format(tool=tool)


def extract_code(text: str, fence: str) -> str:
    m = re.search(rf"```{fence}\s*\n(.*?)```", text, re.S | re.I)
    if not m:
        m = re.search(r"```[a-zA-Z0-9_-]*\s*\n(.*?)```", text, re.S)
    return (m.group(1) if m else text).strip() + "\n"


# ----------------------------------------------------------------------------------------------
# Model clients
# ----------------------------------------------------------------------------------------------


class FakeClient:
    """Offline stand-in: answers with the arm's reference solution. With `flaky`, the first turn of
    trial 0 on every other task is a broken script, so the feedback path runs too."""

    model = "fake"

    def __init__(self, arm: str, task: mt.MakerTask, trial: int, assets_dir: Path, flaky: bool = True):
        self.arm, self.task, self.trial, self.assets_dir, self.flaky = arm, task, trial, assets_dir, flaky
        self.turn = 0

    def chat(self, messages: List[Dict[str, str]], max_tokens: int, temperature: float) -> Tuple[str, Dict[str, Any]]:
        self.turn += 1
        code = self.task.render_solution(self.arm, self.assets_dir)
        idx = [t.id for t in mt.MAKER_TASKS].index(self.task.id)
        if self.flaky and self.trial == 0 and self.turn == 1 and idx % 2 == 1:
            code = code.replace("(", "((", 1)  # unbalanced bracket: a syntax error in every arm
        reply = f"```{FENCE[self.arm]}\n{code}```"
        prompt_toks = sum(tw.count_tokens(m["content"]) for m in messages)
        return reply, {"prompt_tokens": prompt_toks, "completion_tokens": tw.count_tokens(reply), "cost": 0.0, "fake": True}


class OpenRouterClient:
    def __init__(self, model: str, api_key: str):
        self.model, self.api_key = model, api_key

    def chat(self, messages: List[Dict[str, str]], max_tokens: int, temperature: float) -> Tuple[str, Dict[str, Any]]:
        payload = {
            "model": self.model,
            "messages": messages,
            "temperature": temperature,
            "max_tokens": max_tokens,
            "usage": {"include": True},
        }
        req = urllib.request.Request(
            "https://openrouter.ai/api/v1/chat/completions",
            data=json.dumps(payload).encode(),
            headers={
                "Authorization": f"Bearer {self.api_key}",
                "Content-Type": "application/json",
                "HTTP-Referer": "https://github.com/AmChuri/codesculpt",
                "X-Title": "codesculpt-three-way-bench",
            },
            method="POST",
        )
        last: Optional[Exception] = None
        for attempt in range(4):
            try:
                t0 = time.perf_counter()
                with urllib.request.urlopen(req, timeout=180) as resp:
                    data = json.loads(resp.read().decode())
                if "error" in data:
                    raise RuntimeError(f"OpenRouter error: {data['error']}")
                usage = dict(data.get("usage") or {})
                usage["api_latency_ms"] = round((time.perf_counter() - t0) * 1000, 1)
                return data["choices"][0]["message"].get("content") or "", usage
            except Exception as e:  # noqa: BLE001
                last = e
                time.sleep(2.0 * (attempt + 1))
        raise RuntimeError(f"OpenRouter failed for {self.model}: {last}")


def load_api_key() -> str:
    key = os.environ.get("OPENROUTER_API_KEY", "").strip()
    if key:
        return key
    env = BENCH_DIR.parent / ".env"
    if env.exists():
        for line in env.read_text().splitlines():
            if line.startswith("OPENROUTER_API_KEY="):
                return line.split("=", 1)[1].strip()
    raise SystemExit("--live needs OPENROUTER_API_KEY (environment or .env)")


def cost_of(model: str, usage: Dict[str, Any]) -> Tuple[float, str]:
    if usage.get("cost") is not None:
        return float(usage["cost"]), "openrouter"
    pin, pout = PRICING_PER_M.get(model, (3.0, 15.0))
    return (int(usage.get("prompt_tokens") or 0) * pin + int(usage.get("completion_tokens") or 0) * pout) / 1e6, "price_table"


# ----------------------------------------------------------------------------------------------
# One trial
# ----------------------------------------------------------------------------------------------


def feedback_text(run: tw.RunStats, glb_ok: bool, grade: Dict[str, Any]) -> str:
    if run.exit_code != 0 or not glb_ok:
        return f"The script failed (exit {run.exit_code}):\n{tw.diag_tail(run, 1200)}\nFix it and output the full corrected code block only."
    return (
        "The script ran, but the parts failed these checks:\n"
        + mt.failed_summary(grade)
        + "\nFix the model and output the full corrected code block only."
    )


def _saved(text: str, run_dir: Path) -> str:
    """Text for the saved log: the trial folder as `{ASSETS}` (as in the prompt), no other local paths."""
    for form in {str(run_dir), os.path.realpath(run_dir)}:
        text = text.replace(form, "{ASSETS}")
    return tw.scrub(text)


def run_trial(client, model: str, arm: tw.Arm, task: mt.MakerTask, trial: int, sys_prompt: str, work: Path,
              max_turns: int, max_tokens: int, temperature: float) -> Dict[str, Any]:
    run_dir = work / model.replace("/", "_") / arm.name / task.id / f"trial{trial}"
    tw.stage_assets(task, run_dir)
    user = task.render_prompt(run_dir)
    messages = [{"role": "system", "content": sys_prompt}, {"role": "user", "content": user}]
    turns: List[Dict[str, Any]] = []
    tot = {"prompt_tokens": 0, "completion_tokens": 0, "tool_result_tokens": 0, "cost_usd": 0.0}
    cost_src = "none"
    passed_turn = None
    grade: Dict[str, Any] = {}
    for turn in range(1, max_turns + 1):
        t0 = time.perf_counter()
        reply, usage = client.chat(messages, max_tokens=max_tokens, temperature=temperature)
        api_ms = (time.perf_counter() - t0) * 1000
        c, cost_src = cost_of(model, usage)
        tot["prompt_tokens"] += int(usage.get("prompt_tokens") or 0)
        tot["completion_tokens"] += int(usage.get("completion_tokens") or 0)
        tot["cost_usd"] += c
        code = extract_code(reply, FENCE[arm.name])
        if arm.kind == "bpy":
            with BLENDER_LOCK:
                st, glb, _ = tw.run_script(arm, code, run_dir)
        else:
            st, glb, _ = tw.run_script(arm, code, run_dir)
        glb_ok = st.exit_code == 0 and glb.exists()
        grade = tw.evaluate_output(task, glb, run_dir)[0] if glb_ok else {"passed": False}
        ok = bool(glb_ok and grade.get("passed"))
        turns.append({
            "turn": turn,
            "usage": usage,
            "api_ms": round(api_ms, 1),
            "tool_ms": round(st.wall_ms, 1),
            "tool_peak_rss_mb": round(st.peak_rss_bytes / 1e6, 1),
            "exit_code": st.exit_code,
            "passed": ok,
            "checks_passed": grade.get("checks_passed"),
            "checks_total": grade.get("checks_total"),
            "iou": grade.get("iou"),
            "code_tokens": tw.count_tokens(code),
            "code": _saved(code, run_dir),
        })
        if ok:
            passed_turn = turn
            break
        fb = feedback_text(st, glb_ok, grade)
        tot["tool_result_tokens"] += tw.count_tokens(fb)
        turns[-1]["feedback"] = _saved(fb, run_dir)
        messages += [{"role": "assistant", "content": reply}, {"role": "user", "content": fb}]
    return {
        "model": model,
        "arm": arm.name,
        "task": task.id,
        "trial": trial,
        "passed": passed_turn is not None,
        "passed_turn": passed_turn,
        "turns": len(turns),
        "tool_calls": len(turns),
        **tot,
        "cost_source": cost_src,
        "system_prompt_tokens": tw.count_tokens(sys_prompt),
        "final_checks": grade.get("checks"),
        "turn_log": turns,
    }


# ----------------------------------------------------------------------------------------------
# Summary
# ----------------------------------------------------------------------------------------------


def pass_at_k(n: int, c: int, k: int) -> float:
    if n - c < k:
        return 1.0
    return 1.0 - math.comb(n - c, k) / math.comb(n, k)


def summarise(records: List[Dict[str, Any]], trials: int) -> List[Dict[str, Any]]:
    out = []
    keys = sorted({(r["model"], r["arm"]) for r in records})
    for model, arm in keys:
        rs = [r for r in records if r["model"] == model and r["arm"] == arm]
        tasks = sorted({r["task"] for r in rs})
        p1, p3, first = [], [], []
        for t in tasks:
            tr = [r for r in rs if r["task"] == t]
            n, c = len(tr), sum(r["passed"] for r in tr)
            p1.append(pass_at_k(n, c, 1))
            p3.append(pass_at_k(n, c, min(3, n)))
            first.append(sum(r["passed_turn"] == 1 for r in tr) / n)
        solved = sum(r["passed"] for r in rs)
        cost = sum(r["cost_usd"] for r in rs)
        out.append({
            "model": model,
            "arm": arm,
            "tasks": len(tasks),
            "trials": len(rs),
            "pass@1": round(statistics.mean(p1), 3),
            "pass@3": round(statistics.mean(p3), 3),
            "first_turn_pass": round(statistics.mean(first), 3),
            "mean_turns": round(statistics.mean(r["turns"] for r in rs), 2),
            "mean_prompt_tokens": round(statistics.mean(r["prompt_tokens"] for r in rs)),
            "mean_completion_tokens": round(statistics.mean(r["completion_tokens"] for r in rs)),
            "mean_tool_result_tokens": round(statistics.mean(r["tool_result_tokens"] for r in rs)),
            "system_prompt_tokens": rs[0]["system_prompt_tokens"],
            "median_tool_ms": round(statistics.median(t["tool_ms"] for r in rs for t in r["turn_log"]), 1),
            "cost_usd": round(cost, 4),
            "cost_per_solved_usd": round(cost / solved, 4) if solved else None,
        })
    return out


def summary_markdown(summary: List[Dict[str, Any]], meta: Dict[str, Any]) -> str:
    L = [f"# LLM three-way maker benchmark - {meta['date']}{' (DRY RUN, fake model)' if meta['dry_run'] else ''}", "",
         f"Trials {meta['trials']}, max turns {meta['max_turns']}, temperature {meta['temperature']}, max_tokens {meta['max_tokens']}, "
         f"tokens: {meta['token_method']}.", "",
         "| Model | Arm | Pass@1 | Pass@3 | 1st-turn | Turns | Sys tok | Prompt tok | Compl tok | Tool-result tok | Tool ms | Cost $ | $/solved |",
         "|---|---|---|---|---|---|---|---|---|---|---|---|---|"]
    for s in summary:
        L.append(
            f"| {s['model']} | {s['arm']} | {s['pass@1']:.2f} | {s['pass@3']:.2f} | {s['first_turn_pass']:.2f} | {s['mean_turns']} | "
            f"{s['system_prompt_tokens']} | {s['mean_prompt_tokens']} | {s['mean_completion_tokens']} | {s['mean_tool_result_tokens']} | "
            f"{s['median_tool_ms']} | {s['cost_usd']} | {s['cost_per_solved_usd'] if s['cost_per_solved_usd'] is not None else '-'} |"
        )
    return "\n".join(L) + "\n"


# ----------------------------------------------------------------------------------------------
# Main
# ----------------------------------------------------------------------------------------------


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--models", default="fake", help="comma list of OpenRouter ids, or `fake` (default)")
    ap.add_argument("--live", action="store_true", help="allow paid OpenRouter calls (needs OPENROUTER_API_KEY)")
    ap.add_argument("--arms", default="codesculpt,sculta,blender")
    ap.add_argument("--tasks", default=",".join(t.id for t in mt.MAKER_TASKS))
    ap.add_argument("--trials", type=int, default=3)
    ap.add_argument("--max-turns", type=int, default=3)
    ap.add_argument("--max-tokens", type=int, default=4000)
    ap.add_argument("--temperature", type=float, default=0.0)
    ap.add_argument("--system-budget", type=int, default=2500, help="max system prompt tokens per arm (equal budget)")
    ap.add_argument("--workers", type=int, default=1, help="parallel trials (Blender runs stay serialised)")
    ap.add_argument("--no-flaky", action="store_true", help="fake model: never send a broken first turn")
    ap.add_argument("--work-dir", default=str(tw.CACHE_DIR / "llm_three_way_runs"))
    ap.add_argument("--no-build", action="store_true")
    args = ap.parse_args()

    models = [m.strip() for m in args.models.split(",") if m.strip()]
    dry = all(m == "fake" for m in models)
    if not dry and not args.live:
        raise SystemExit("Real models need --live (paid OpenRouter calls). Use --models fake for a dry run.")
    if args.live and "fake" in models:
        raise SystemExit("--live with the fake model makes no sense; drop one")
    api_key = load_api_key() if args.live else ""

    arms = tw.get_arms([a.strip() for a in args.arms.split(",") if a.strip()], build=not args.no_build)
    for n, a in list(arms.items()):
        if not a.available:
            print(f"[{n}] SKIPPED: {a.skip_reason}", flush=True)
            del arms[n]
    tasks = [mt.TASKS_BY_ID[t.strip()] for t in args.tasks.split(",") if t.strip()]
    mt.ensure_assets()
    mt.ensure_refs()

    sys_prompts = {n: system_prompt(a) for n, a in arms.items()}
    print("System prompt budget (" + tw.TOKEN_METHOD + "):", flush=True)
    for n, sp in sys_prompts.items():
        toks = tw.count_tokens(sp)
        print(f"  {n:10s} {toks:5d} tokens", flush=True)
        if toks > args.system_budget:
            raise SystemExit(f"{n} system prompt is {toks} tokens > --system-budget {args.system_budget}")

    date = _dt.date.today().isoformat()
    tag = "_dryrun" if dry else ""
    work = Path(args.work_dir) / f"{date}{tag}"
    tw.RESULTS_DIR.mkdir(parents=True, exist_ok=True)
    ckpt = tw.RESULTS_DIR / f"llm_three_way_{date}{tag}.jsonl"
    done = set()
    records: List[Dict[str, Any]] = []
    if ckpt.exists() and not dry:
        for ln in ckpt.read_text().splitlines():
            if ln.strip():
                r = json.loads(ln)
                records.append(r)
                done.add((r["model"], r["arm"], r["task"], r["trial"]))
    elif ckpt.exists():
        ckpt.unlink()

    jobs = [(m, a, t, k) for m in models for a in arms for t in tasks for k in range(args.trials)
            if (m, a, t.id, k) not in done]
    print(f"{len(jobs)} trials to run ({len(done)} cached); {'fake model, no network' if dry else 'LIVE OpenRouter calls'}", flush=True)

    def one(job):
        model, arm_name, task, k = job
        arm = arms[arm_name]
        run_dir = work / model.replace("/", "_") / arm_name / task.id / f"trial{k}"
        client = FakeClient(arm_name, task, k, run_dir, flaky=not args.no_flaky) if model == "fake" else OpenRouterClient(model, api_key)
        return run_trial(client, model, arm, task, k, sys_prompts[arm_name], work, args.max_turns, args.max_tokens, args.temperature)

    with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, args.workers)) as ex:
        futs = {ex.submit(one, j): j for j in jobs}
        for fut in concurrent.futures.as_completed(futs):
            m, a, t, k = futs[fut]
            try:
                rec = fut.result()
            except Exception as e:  # noqa: BLE001
                print(f"[ERR] {m} {a} {t.id} trial{k}: {e}", flush=True)
                continue
            with WRITE_LOCK:
                records.append(rec)
                with ckpt.open("a") as f:
                    f.write(json.dumps(rec) + "\n")
            print(f"{m:26s} {a:10s} {t.id:18s} t{k} {'PASS@turn' + str(rec['passed_turn']) if rec['passed'] else 'FAIL':12s} "
                  f"turns {rec['turns']} prompt {rec['prompt_tokens']} compl {rec['completion_tokens']} tool {rec['tool_result_tokens']} "
                  f"${rec['cost_usd']:.4f}", flush=True)

    summary = summarise(records, args.trials)
    meta = {"date": date, "dry_run": dry, "models": models, "arms": list(arms), "tasks": [t.id for t in tasks],
            "trials": args.trials, "max_turns": args.max_turns, "temperature": args.temperature,
            "max_tokens": args.max_tokens, "token_method": tw.TOKEN_METHOD,
            "system_prompt_tokens": {n: tw.count_tokens(sp) for n, sp in sys_prompts.items()}}
    out = tw.RESULTS_DIR / f"llm_three_way_{date}{tag}.json"
    out.write_text(json.dumps({"meta": meta, "summary": summary}, indent=2))
    md = summary_markdown(summary, meta)
    out.with_suffix(".md").write_text(md)
    print("\n" + md)
    print(f"Saved {ckpt}, {out} and {out.with_suffix('.md')}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
