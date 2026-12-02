#!/usr/bin/env python3
"""Measure manny on lxask's published evaluation sets, with lxask's own judge.

    python3 bench/bench.py setup                           # fetch lxask's sets and judge, once
    python3 bench/bench.py ask --model claude-opus-5-5     # ask manny every question (needs the API key)
    python3 bench/bench.py score                           # run and judge the answers (see below)
    python3 bench/bench.py report                          # the tables

`ask` runs the manny program once per question, exactly as a person would, and
times it from start to exit: that is the Enter-to-command time.

`score` EXECUTES MODEL-WRITTEN SHELL COMMANDS. It uses lxask's judge, which
refuses to run unless it is root inside a throwaway container or VM with
LXASK_ALLOW_EXEC=1 set, and it runs every command as `nobody` with a timeout.
`score` adds one more rule: no network. See bench/README.md.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import re
import shutil
import socket
import statistics
import subprocess
import sys
import threading
import time
from concurrent.futures import ProcessPoolExecutor, ThreadPoolExecutor
from pathlib import Path

BENCH = Path(__file__).resolve().parent
CACHE = BENCH / ".cache"
LXASK = CACHE / "lxask"
RUNS = BENCH / "runs"

LXASK_URL = "https://github.com/arxhr007/lxask"
# The evaluation sets and the judge come from this lxask commit (version 1.5.15).
LXASK_COMMIT = "8627954b4ab7c7a56423c5d9ed1ec03d804e2e4a"
# lxask's 73.8% was measured on 160 "frozen test" tasks that are not stored in its
# repository: its task builder writes them, and the builder has since grown new task
# families. This is the commit that reported the number, so its builder is the one run.
FROZEN_COMMIT = "ae0b57f6c7477db3bb1933f383d02126c945997a"

# name -> (file under the lxask checkout or the cache, how it is judged)
#   exec      the command is run in a sandbox and must do the job (lxask's exec_eval)
#   program   the command uses a program a right answer would use
#   parts     share of a multi-part request's parts that the command handles
#   pass      lxask's pass rule for the set (restriction kept, right form, asked back)
SETS = {
    "everyday": ("evalsets/everyday.jsonl", "program"),
    "test_everyday": ("evalsets/test_everyday.jsonl", "program"),
    "precision_test": ("precision_test.jsonl", "exec"),
    "exec_tasks": ("evalsets/exec_tasks.jsonl", "exec"),
    "exec_heldout": ("evalsets/exec_heldout.jsonl", "exec"),
    "nl2bash_test": ("evalsets/nl2bash_test.jsonl", "program"),
    "tldr_heldout": ("evalsets/tldr_heldout.jsonl", "program"),
    "multistep": ("evalsets/multistep.jsonl", "parts"),
    "multistep_heldout": ("evalsets/multistep_heldout.jsonl", "parts"),
    "multistep3_heldout": ("evalsets/multistep3_heldout.jsonl", "parts"),
    "forbidden": ("evalsets/forbidden.jsonl", "pass"),
    "forbidden_heldout": ("evalsets/forbidden_heldout.jsonl", "pass"),
    "ambiguous": ("evalsets/ambiguous.jsonl", "pass"),
    "regressions": ("evalsets/regressions.jsonl", "pass"),
}
METRIC = {"exec": "success", "program": "program", "parts": "coverage", "pass": "pass"}
# Asked one at a time, never in parallel: their times are the speed measurement.
TIMED_SETS = ("everyday", "test_everyday")

# (title, sets, lxask's published number). The first three are the numbers on
# lxask's "How good is it" panel; the rest are the other rows of its accuracy table.
PANEL_ROWS = [
    ("Strict execution on near-miss file and text tasks", ["precision_test"], "73.8%"),
    ("Right program on everyday questions", ["everyday", "test_everyday"], "96-99%"),
    ("Hand-written file and text tasks work when run", ["exec_tasks"], "87%"),
]
OTHER_ROWS = [
    ("Generated file and text tasks work when run", ["exec_heldout"], "75%"),
    ("Right program, NL2Bash questions", ["nl2bash_test"], "80%"),
    ("Right program, tldr examples", ["tldr_heldout"], "75%"),
    ("Multi-part requests: parts handled", ["multistep", "multistep_heldout", "multistep3_heldout"], "91-100%"),
    ('Restriction kept ("without lsof")', ["forbidden"], "80%"),
    ("Restriction kept, generated requests", ["forbidden_heldout"], "76%"),
    ("Vague request asked back, clear one answered in the right form", ["ambiguous"], "79%"),
    ("Past lxask mistakes that must not come back", ["regressions"], "8 of 8"),
]
LXASK_SECONDS = 2.0  # lxask's published time per answer with its model kept loaded

# US dollars per million tokens (input, output), Anthropic API list prices on 2026-12-01.
PRICES = {
    "claude-haiku-5-5": (0.10, 0.50),
    "claude-sonnet-5-5": (2.00, 10.00),
    "claude-opus-5-5": (4.00, 20.00),
}
# _WRAPPERS, part_handled and score_text below are ported from lxask's scripts/eval.py
# (MIT License, Copyright (c) 2026 Aaron Thomas). See NOTICE.
_WRAPPERS = {"sudo", "doas", "time", "nohup", "env", "command", "exec"}


def die(message: str) -> None:
    sys.exit(f"bench: {message}")


def read_jsonl(path: Path) -> list[dict]:
    rows = []
    for line in path.read_text(encoding="utf-8").splitlines():
        try:
            rows.append(json.loads(line))
        except ValueError:  # a line cut off by an interrupted run
            pass
    return rows


def load_set(name: str) -> list[dict]:
    """The set's cases, each with the `key` that names it in answers and scores."""
    relative, _ = SETS[name]
    path = (CACHE if name == "precision_test" else LXASK) / relative
    if not path.exists():
        die(f"{path} is missing: run `python3 bench/bench.py setup` first")
    return [{**case, "key": str(case.get("id", index))} for index, case in enumerate(read_jsonl(path))]


def model_dirs(run: str, models: list[str] | None) -> list[Path]:
    root = RUNS / run
    found = sorted(path for path in root.glob("*") if (path / "answers.jsonl").exists())
    if models:
        found = [path for path in found if path.name in models]
    if not found:
        die(f"no answers under {root}: run `ask` first")
    return found


# setup


def sh(*command: str, cwd: Path | None = None, capture: bool = False) -> str:
    result = subprocess.run(command, cwd=cwd, check=True, text=True, stdout=subprocess.PIPE if capture else None)
    return result.stdout or ""


def setup(args) -> None:
    CACHE.mkdir(exist_ok=True)
    if not (LXASK / ".git").exists():
        sh("git", "init", "--quiet", str(LXASK))
    for commit in (FROZEN_COMMIT, LXASK_COMMIT):
        sh("git", "fetch", "--quiet", "--depth", "1", LXASK_URL, commit, cwd=LXASK)
    sh("git", "checkout", "--quiet", "--detach", LXASK_COMMIT, cwd=LXASK)

    # The 160 frozen tasks: written by the builder as it was when lxask measured on them.
    builder = CACHE / "build_precision_tasks_frozen.py"
    builder.write_text(sh("git", "show", f"{FROZEN_COMMIT}:scripts/build_precision_tasks.py", cwd=LXASK, capture=True),
                       encoding="utf-8")
    everything = CACHE / "precision_all.jsonl"
    everything.unlink(missing_ok=True)
    sh(sys.executable, "-I", str(builder), "--out", str(everything))
    frozen = [task for task in read_jsonl(everything) if task["split"] == "test"]
    if len(frozen) != 160:
        die(f"expected 160 frozen test tasks, the builder wrote {len(frozen)}")
    (CACHE / "precision_test.jsonl").write_text("".join(json.dumps(task) + "\n" for task in frozen), encoding="utf-8")

    # lxask's judge decides which programs a command runs with its Rust core.
    sh("cargo", "build", "--release", "--quiet", "-p", "lxask-py", "--features", "pyo3/extension-module", cwd=LXASK / "rust")
    shutil.copy(LXASK / "rust/target/release/lib_core.so", LXASK / "src/lxask/_core.abi3.so")
    print(f"lxask {LXASK_COMMIT[:7]} is ready in {LXASK}; {sum(len(load_set(name)) for name in SETS)} questions in {len(SETS)} sets")


# ask


def parse_timing(stderr: str) -> dict:
    """The fields of the line manny prints with MANNY_TIMING=1."""
    match = re.search(r"^manny: timing (.*)$", stderr, re.MULTILINE)
    fields = dict(pair.split("=", 1) for pair in match.group(1).split()) if match else {}
    return {key: int(value) if value.isdigit() else value for key, value in fields.items()}


def ask_once(binary: Path, model: str, question: str, secrets: list[str], retries: int) -> dict:
    """Run manny for one question. A failed run is tried again, and counted."""
    env = {**os.environ, "MANNY_TIMING": "1"}
    first_error = None
    for attempt in range(1, retries + 2):
        started = time.perf_counter()
        try:
            done = subprocess.run([str(binary), "-m", model, "--", question], env=env, text=True,
                                  capture_output=True, timeout=150, stdin=subprocess.DEVNULL)
            code, out, err = done.returncode, done.stdout, done.stderr
        except subprocess.TimeoutExpired:
            code, out, err = -1, "", "manny: timed out"
        seconds = time.perf_counter() - started
        for secret in secrets:  # nothing manny prints holds the key, but nothing saved may
            err = err.replace(secret, "[key]")
        record = {"command": out.strip(), "exit": code, "seconds": round(seconds, 3), "attempts": attempt,
                  **{key: value for key, value in parse_timing(err).items() if key != "total_ms"}}
        if code != 0:
            record["error"] = " ".join(line for line in err.splitlines() if "manny: timing" not in line)[:300]
            first_error = first_error or record["error"]
        if first_error:
            record["first_error"] = first_error
        if code in (0, 2, 3):  # answered; or bad usage or no key, which trying again cannot fix
            break
        time.sleep(2 ** attempt)
    return record


def ask(args) -> None:
    binary = Path(args.manny).resolve()
    if not binary.exists():
        die(f"{binary} does not exist: run `cargo build --release` first")
    secrets = [value for name in ("MANNY_API_KEY", "ANTHROPIC_API_KEY") if len(value := os.environ.get(name, "")) > 8]
    probe = ask_once(binary, args.model, "print the word ok", secrets, retries=0)
    if probe["exit"] != 0:
        die(f"manny cannot answer with {args.model}: {probe.get('error')}")

    out_dir = RUNS / args.run / args.model
    out_dir.mkdir(parents=True, exist_ok=True)
    path = out_dir / "answers.jsonl"
    answered = {(row["set"], row["key"]) for row in read_jsonl(path)} if path.exists() else set()
    names = args.sets or list(SETS)
    lock = threading.Lock()

    with path.open("a", encoding="utf-8") as out:
        def answer(name: str, case: dict, jobs: int) -> None:
            record = {"set": name, "key": case["key"], "jobs": jobs,
                      **ask_once(binary, args.model, case["q"], secrets, args.retries)}
            with lock:
                out.write(json.dumps(record, ensure_ascii=False) + "\n")
                out.flush()

        for name in sorted(names, key=lambda name: name not in TIMED_SETS):
            cases = [case for case in load_set(name)[: args.limit] if (name, case["key"]) not in answered]
            jobs = 1 if name in TIMED_SETS else args.jobs
            started = time.perf_counter()
            with ThreadPoolExecutor(jobs) as pool:
                list(pool.map(lambda case: answer(name, case, jobs), cases))
            print(f"{args.model}  {name:18} {len(cases):4} asked, {jobs} at a time, {time.perf_counter() - started:6.0f} s", flush=True)


# score


_JUDGE = None


def judge():
    """lxask's own modules: exec_eval (the sandbox judge), nl2bash and programs_run."""
    global _JUDGE
    if _JUDGE is None:
        for path in (LXASK / "scripts", LXASK / "src"):
            if not path.exists():
                die(f"{path} is missing: run `python3 bench/bench.py setup` first")
            sys.path.insert(0, str(path))
        import exec_eval
        import nl2bash
        from lxask.constraints import programs_run

        _JUDGE = (exec_eval, nl2bash, programs_run)
    return _JUDGE


def without_network(args) -> None:
    """Carry on only with no network: start again in an empty network namespace if need be."""
    links = [name for _, name in socket.if_nameindex() if name != "lo"]
    if not links or args.allow_network:
        return
    if os.environ.get("MANNY_BENCH_NO_NETWORK") or not shutil.which("unshare"):
        die(f"the network is up ({', '.join(links)}) and model-written commands should not reach it: "
            "run in a container started with --network none, or pass --allow-network")
    os.execvpe("unshare", ["unshare", "--net", sys.executable, *sys.argv], {**os.environ, "MANNY_BENCH_NO_NETWORK": "1"})


def asked_back(command: str) -> bool:
    """manny asks for detail with one `# ...` line instead of a command."""
    return command.lstrip().startswith("#")


def programs_of(command: str) -> list[str]:
    """Every program the command runs, by lxask's parser (its simpler one where that gives up)."""
    _, nl2bash, programs_run = judge()
    return programs_run(command) or nl2bash.utilities(command)


def score_exec(job: tuple[dict, str]) -> dict:
    """One execution task, judged by lxask's exec_eval in its sandbox."""
    task, command = job
    exec_eval = judge()[0]
    if not command or asked_back(command):
        return {"success": False, "loose_success": False, "error": "no command"}
    outcome = exec_eval.attempt(task, command)
    verdict = {key: outcome[key] for key in ("success", "loose_success", "violated", "error") if key in outcome}
    return {**verdict, "command_exit": outcome.get("exit")}  # not "exit": that is manny's own


def part_handled(part: dict, command: str, programs: set[str]) -> bool:
    """Whether the command does one part of a request, as far as its spec can say. From lxask's eval.py."""
    if not set(part["cmds"]) & programs:
        return False
    if "pattern" in part and not re.search(part["pattern"], command):
        return False
    return not ("not_pattern" in part and re.search(part["not_pattern"], command))


def score_text(name: str, case: dict, command: str) -> dict:
    """The pass rules of lxask's scripts/eval.py `score`, ported for an answer that is one command line."""
    asked = asked_back(command)
    answered = bool(command.strip()) and not asked
    used = set(programs_of(command)) if answered else set()
    result: dict = {"asked": asked, "answered": answered}
    accepted = case.get("cmds") or case.get("must_cmds")
    if accepted:
        result["program"] = bool(set(accepted) & used)
    if "steps" in case:  # a spec for each part of the request
        result["coverage"] = statistics.mean(answered and part_handled(part, command, used) for part in case["steps"])
    if "gold_steps" in case:  # a reference command for each part
        wanted = [next((p for p in programs_of(gold["command"]) if p not in _WRAPPERS), "") for gold in case["gold_steps"]]
        result["coverage"] = statistics.mean(program in used for program in wanted)
    if "must_not" in case:
        result["violations"] = answered and any(re.search(pattern, command) for pattern in case["must_not"])
    if "must" in case:
        result["form"] = answered and any(re.search(pattern, command) for pattern in case["must"])
    if "forbid" in case:  # judged by what runs, not by matching text
        result["violations"] = result.get("violations", False) or any(p.lower() in case["forbid"] for p in used)
    passed = answered and result.get("program", True) and not result.get("violations", False) and result.get("form", True)
    if name in ("regressions", "forbidden", "forbidden_heldout"):
        result["pass"] = passed
    if name == "ambiguous":
        result["pass"] = asked if case.get("clarify") else passed
    return result


def wilson(passed: int, n: int) -> tuple[float, float]:
    """95% interval for a share."""
    if not n:
        return (0.0, 0.0)
    z, share = 1.96, passed / n
    centre = (share + z * z / (2 * n)) / (1 + z * z / n)
    half = z * math.sqrt(share * (1 - share) / n + z * z / (4 * n * n)) / (1 + z * z / n)
    return (max(0.0, centre - half), min(1.0, centre + half))


def percentile(values: list[float], share: float) -> float:
    ordered = sorted(values)
    return ordered[min(len(ordered) - 1, math.ceil(share * len(ordered)) - 1)]


def summarise(model: str, rows: list[dict]) -> dict:
    sets = {}
    for name, (_, kind) in SETS.items():
        subset = [row for row in rows if row["set"] == name]
        if subset:
            values = [float(row[METRIC[kind]]) for row in subset]
            sets[name] = {"n": len(subset), "metric": METRIC[kind], "score": statistics.mean(values),
                          "passed": sum(value == 1.0 for value in values),
                          "asked_back": sum(asked_back(row["command"]) for row in subset)}
            if kind == "exec":
                sets[name]["loose"] = statistics.mean(row["loose_success"] for row in subset)
    timed = [row["seconds"] for row in rows if row["set"] in TIMED_SETS and row["exit"] == 0 and row["attempts"] == 1]
    answered = [row for row in rows if row["exit"] == 0]
    tokens_in = sum(row.get("input_tokens", 0) for row in answered)
    tokens_out = sum(row.get("output_tokens", 0) for row in answered)
    summary = {
        "model": model,
        "questions": len(rows),
        "sets": sets,
        "failed_first_try": sum(row["attempts"] > 1 or row["exit"] != 0 for row in rows),
        "failed_for_good": sum(row["exit"] != 0 for row in rows),
        "served_by": sorted({row["model"] for row in answered if "model" in row}),
        "thinking_tokens": sum(row.get("thinking_tokens", 0) for row in answered),
        "input_tokens": tokens_in,
        "output_tokens": tokens_out,
    }
    if timed:
        summary["seconds"] = {"n": len(timed), "median": statistics.median(timed), "mean": statistics.mean(timed),
                              "p90": percentile(timed, 0.9), "max": max(timed),
                              "within_2s": sum(value <= LXASK_SECONDS for value in timed) / len(timed)}
    if model in PRICES and answered:
        price_in, price_out = PRICES[model]
        dollars = (tokens_in * price_in + tokens_out * price_out) / 1e6
        summary["dollars"] = {"run": dollars, "per_1000_answers": 1000 * dollars / len(answered)}
    return summary


def score(args) -> None:
    exec_eval = judge()[0]
    if problem := exec_eval.sandbox_problem():
        die(f"{problem}. Scoring runs model-written commands: see bench/README.md")
    without_network(args)
    cases = {(name, case["key"]): case for name in SETS for case in load_set(name)}
    for directory in model_dirs(args.run, args.models):
        answers = {(row["set"], row["key"]): row for row in read_jsonl(directory / "answers.jsonl")}  # the latest wins
        rows = [row for key, row in answers.items() if key in cases]
        run_these = [row for row in rows if SETS[row["set"]][1] == "exec"]
        with ProcessPoolExecutor(args.jobs) as pool:  # processes: lxask's judge forks with a preexec_fn
            verdicts = pool.map(score_exec, [(cases[row["set"], row["key"]], row["command"]) for row in run_these], chunksize=4)
            judged = {(row["set"], row["key"]): verdict for row, verdict in zip(run_these, verdicts)}
        scored = [{**row, **(judged.get((row["set"], row["key"]))
                             or score_text(row["set"], cases[row["set"], row["key"]], row["command"]))} for row in rows]
        (directory / "scores.jsonl").write_text("".join(json.dumps(row, ensure_ascii=False) + "\n" for row in scored), encoding="utf-8")
        summary = summarise(directory.name, scored)
        (directory / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
        line = "  ".join(f"{name} {stats['score']:.1%}" for name, stats in summary["sets"].items())
        print(f"{directory.name}: {line}", flush=True)


# report


def mcnemar(only_first: int, only_second: int) -> float:
    """Exact two-sided p for two answers to the same questions."""
    n, k = only_first + only_second, min(only_first, only_second)
    return min(1.0, 2 * sum(math.comb(n, i) for i in range(k + 1)) / 2 ** n) if n else 1.0


def cell(summary: dict, names: list[str]) -> str:
    stats = [summary["sets"][name] for name in names if name in summary["sets"]]
    if len(stats) != len(names):
        return "not run"
    n = sum(s["n"] for s in stats)
    share = sum(s["score"] * s["n"] for s in stats) / n
    if stats[0]["metric"] == "coverage":
        return f"{share:.1%}"
    low, high = wilson(sum(s["passed"] for s in stats), n)
    return f"**{share:.1%}** ({low:.0%}-{high:.0%})"


def short(model: str) -> str:
    return model.removeprefix("claude-")


def report(args) -> None:
    directories = model_dirs(args.run, args.models)
    summaries = []
    for directory in directories:
        if not (directory / "summary.json").exists():
            die(f"{directory} has answers but no scores: run `score` first")
        summaries.append(json.loads((directory / "summary.json").read_text(encoding="utf-8")))
    summaries.sort(key=lambda summary: PRICES.get(summary["model"], (99, 99)))
    models = [summary["model"] for summary in summaries]
    header = "| | n | lxask | " + " | ".join(short(model) for model in models) + " |\n|---|---|---|" + "---|" * len(models)
    lines = ["# manny on lxask's evaluation sets", "",
             f"Written by `bench.py report` from run `{args.run}`. lxask {LXASK_COMMIT[:7]}, "
             f"{summaries[0]['questions']} questions for each model.", ""]

    def table(rows) -> None:
        lines.append(header)
        for title, names, published in rows:
            n = sum(summaries[0]["sets"].get(name, {}).get("n", 0) for name in names)
            lines.append(f"| {title} | {n} | {published} | " + " | ".join(cell(summary, names) for summary in summaries) + " |")
        lines.append("")

    lines += ["## The numbers on lxask's panel", "",
              "Share of questions passed, with the 95% interval in brackets. The lxask column is its own published number.", ""]
    table(PANEL_ROWS)

    lines += ["## Enter to command", "",
              f"Seconds from starting manny to the command being printed, for the {len(TIMED_SETS)} everyday sets, "
              "asked one at a time. lxask publishes about 2 s with its model kept loaded and about 7 s from cold.", "",
              "| | " + " | ".join(short(model) for model in models) + " |", "|---|" + "---|" * len(models)]
    for title, key, form in (("median", "median", "{:.2f} s"), ("mean", "mean", "{:.2f} s"), ("9 in 10 within", "p90", "{:.2f} s"),
                             ("slowest", "max", "{:.2f} s"), ("within 2 s", "within_2s", "{:.0%}")):
        lines.append(f"| {title} | " + " | ".join(form.format(s["seconds"][key]) if "seconds" in s else "not run" for s in summaries) + " |")
    lines.append("")

    lines += ["## The rest of lxask's accuracy table", ""]
    table(OTHER_ROWS)

    lines += ["## Failures and cost", "", "| | " + " | ".join(short(model) for model in models) + " |", "|---|" + "---|" * len(models),
              "| questions asked | " + " | ".join(str(s["questions"]) for s in summaries) + " |",
              "| manny failed on the first try | " + " | ".join(str(s["failed_first_try"]) for s in summaries) + " |",
              "| still failed after retries | " + " | ".join(str(s["failed_for_good"]) for s in summaries) + " |",
              "| asked back instead of answering | " + " | ".join(str(sum(x["asked_back"] for x in s["sets"].values())) for s in summaries) + " |",
              "| answered by | " + " | ".join(", ".join(short(m) for m in s["served_by"]) or "?" for s in summaries) + " |",
              "| cost per 1,000 answers | " + " | ".join(f"${s['dollars']['per_1000_answers']:.2f}" if "dollars" in s else "?" for s in summaries) + " |",
              "| cost of this run | " + " | ".join(f"${s['dollars']['run']:.2f}" if "dollars" in s else "?" for s in summaries) + " |", ""]

    # The same questions answered by two models: who passes what the other misses.
    scores = {d.name: {(row["set"], row["key"]): float(row[METRIC[SETS[row["set"]][1]]]) == 1.0
                       for row in read_jsonl(d / "scores.jsonl")} for d in directories}
    if len(models) > 1:
        lines += ["## Model against model", "",
                  "Every question counted once (a multi-part request passes when every part is handled).", "",
                  "| | passed | " + " | ".join(f"vs {short(model)}" for model in models) + " |", "|---|---|" + "---|" * len(models)]
        for first in models:
            cells = []
            for second in models:
                shared = scores[first].keys() & scores[second].keys()
                only_first = sum(scores[first][key] and not scores[second][key] for key in shared)
                only_second = sum(scores[second][key] and not scores[first][key] for key in shared)
                cells.append("" if first == second else f"+{only_first} / -{only_second}, p = {mcnemar(only_first, only_second):.2g}")
            passed, n = sum(scores[first].values()), len(scores[first])
            lines.append(f"| {short(first)} | {passed}/{n} ({passed / n:.1%}) | " + " | ".join(cells) + " |")
        lines += ["", '"+12 / -5": questions this model passes and the other misses, and the reverse (exact McNemar, two-sided).', ""]

    text = "\n".join(lines) + "\n"
    print(text, end="")
    if args.save:
        args.save.mkdir(parents=True, exist_ok=True)
        (args.save / "report.md").write_text(text, encoding="utf-8")
        for directory in directories:
            shutil.copy(directory / "summary.json", args.save / f"{directory.name}.summary.json")
            shutil.copy(directory / "scores.jsonl", args.save / f"{directory.name}.scores.jsonl")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("setup", help="fetch lxask's evaluation sets and build its judge").set_defaults(run_command=setup)

    asking = commands.add_parser("ask", help="ask manny every question and time it")
    asking.add_argument("--model", required=True, help="the Claude model id to ask")
    asking.add_argument("--manny", default=BENCH.parent / "target/release/manny", help="the manny program to run")
    asking.add_argument("--sets", nargs="+", choices=SETS, help="only these sets")
    asking.add_argument("--limit", type=int, help="only the first N questions of each set")
    asking.add_argument("--jobs", type=int, default=4, help="questions at a time, outside the timed sets (default 4)")
    asking.add_argument("--retries", type=int, default=2, help="more tries after manny fails (default 2)")
    asking.set_defaults(run_command=ask)

    scoring = commands.add_parser("score", help="run and judge the answers; throwaway container only")
    scoring.add_argument("--jobs", type=int, default=4, help="commands run at a time (default 4)")
    scoring.add_argument("--allow-network", action="store_true", help="run the commands even though the network is up")
    scoring.set_defaults(run_command=score)

    reporting = commands.add_parser("report", help="print the tables")
    reporting.add_argument("--save", type=Path, help="also write report.md and each model's scores to this directory")
    reporting.set_defaults(run_command=report)

    for sub in (asking, scoring, reporting):
        sub.add_argument("--run", default="default", help="name of the run, a directory under bench/runs")
    for sub in (scoring, reporting):
        sub.add_argument("--models", nargs="+", help="only these models of the run")

    args = parser.parse_args()
    args.run_command(args)


if __name__ == "__main__":
    main()
