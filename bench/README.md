# Benchmark: manny on lxask's evaluation sets

manny exists to do what [lxask](https://github.com/arxhr007/lxask) does with
fewer wrong answers. lxask publishes its evaluation sets and the program that
judges them, so `bench.py` asks manny the same questions and has lxask's own
judge score the answers.

Results of the last full run, and how to read them: [results/2026-12-01](results/2026-12-01/README.md).

The sets and the judge stay lxask's: `setup` fetches them into `bench/.cache/`,
which is not part of this repository. `bench.py` itself carries a port of the
pass rules in lxask's `scripts/eval.py`. lxask's licence notice, what was
ported, and the licences of the sets (one is derived from NL2Bash under the
GPL-3.0, one from tldr-pages under CC BY 4.0) are in [NOTICE](../NOTICE).

## What is measured

Every question is one run of the `manny` program, as a person would run it. The
time from starting the program to its exit is the Enter-to-command time.

| lxask's number | set | how an answer passes |
|---|---|---|
| 73.8% strict execution (160) | `precision_test` | run in a sandbox on three different fixtures; the result must be right, the exit status 0, and files the task did not ask to change left alone |
| 96-99% right program (150) | `everyday`, `test_everyday` | the command runs a program a right answer would use |
| 87% hand-written tasks (46) | `exec_tasks` | run in a sandbox, same rules as the first row |
| about 2 s per answer | `everyday`, `test_everyday` | asked one at a time and timed |

Those four are the numbers on lxask's "How good is it" panel. The other rows of
its accuracy table are measured too: 200 generated execution tasks, NL2Bash and
tldr questions, 288 multi-part requests, requests that rule a program out
("without lsof"), vague requests that should be asked back, and lxask's own past
mistakes. That is 1,297 questions in 14 sets.

Three things differ from how lxask measures itself, all forced by manny being a
different kind of program:

- **One line, not steps.** lxask answers a multi-part request as separate steps.
  manny prints one command line, and that line is judged as a whole.
- **Asking back.** When manny answers with a `# ...` line that asks for detail,
  that counts as asking back. On every set except the vague requests in
  `ambiguous`, asking back is a miss.
- **Which programs a command runs** is decided by lxask's `programs_run`. lxask's
  own script uses its documentation index for this, which needs a 1 GB download.

The 160 strict tasks are not stored in lxask's repository. Its task builder
writes them, and the builder has grown since. `setup` runs the builder from the
commit that reported 73.8% (`ae0b57f`), which writes the same 160 tasks.

Before trusting the sandbox, lxask's reference answers were run through it:
160 of 160 and 200 of 200 pass, and none of the 256 deliberately wrong answers do.

## Running it

It needs git, cargo, Python 3.10 or newer and an API key, and for `score` a
throwaway Linux container or virtual machine where you are root.

```sh
cargo build --release
python3 bench/bench.py setup                         # once: lxask's sets and judge, about 1 minute
export MANNY_API_KEY=...
python3 bench/bench.py ask --model claude-haiku-5-5
python3 bench/bench.py ask --model claude-sonnet-5-5
python3 bench/bench.py ask --model claude-opus-5-5
LXASK_ALLOW_EXEC=1 LXASK_IN_CONTAINER=1 python3 bench/bench.py score
python3 bench/bench.py report --save bench/results/$(date +%F)
```

`ask` can be stopped and started again; it keeps what it has. `--sets` and
`--limit` run part of it, and `--run NAME` keeps runs apart.

**`score` runs commands a model wrote.** They are file and text tasks (count the
lines, rename the files), but treat them as untrusted all the same:

- lxask's judge refuses to start unless `LXASK_ALLOW_EXEC=1` is set, it is root,
  and it is in Docker or told it is in a container with `LXASK_IN_CONTAINER=1`.
  Set that last one only where losing the machine would not matter.
- Each command runs as the user `nobody`, in its own temporary directory, with a
  10 second limit and an environment that holds no API key.
- `score` wants no network. It moves itself into an empty network namespace when
  it can, and otherwise stops unless the container was started with
  `--network none` or you pass `--allow-network`.

`score` needs no API key, so leave it out of that environment.

## Reading the results

`results/<date>/` holds `report.md`, and for each model a `summary.json` and a
`scores.jsonl` with one line per question: the set, the question's id or line
number in lxask's file, the command manny gave, the time it took and the
verdict. The questions themselves are not copied here; they are in lxask's
repository at the commit `bench.py` names.

A share of 160 or 46 questions is a rough number. The report gives a 95%
interval beside each one, and compares the models on all questions at once at
the end.

The times were measured from a data centre close to the API. From a home
connection each answer takes longer by a few network round trips, mostly the
TLS handshake. `MANNY_TIMING=1 manny ...` shows the time on your own machine.
