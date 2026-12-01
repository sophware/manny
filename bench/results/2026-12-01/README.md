# Run of 2026-12-01

manny at this commit, with its shipped settings (low effort, one request per
question), asked all 1,297 questions of lxask's 14 evaluation sets with each of
Claude Haiku 5.5, Sonnet 5.5 and Opus 5.5. lxask's judge scored the answers.
The tables are in [report.md](report.md); this page says how to read them.

## Against lxask's four panel numbers

| | lxask | Haiku 5.5 | Sonnet 5.5 | Opus 5.5 |
|---|---|---|---|---|
| Strict execution, 160 near-miss tasks | 73.8% | 96.2% | 98.8% | **100%** |
| Right program, 150 everyday questions | 96-99% | 96.0% | 98.0% | **98.7%** |
| Hand-written tasks work when run, 46 | 87% | 93.5% | 95.7% | **97.8%** |
| Enter to command, median | about 2 s | **0.41 s** | 0.70 s | 0.64 s |

All three models beat lxask on both execution rows and on speed. On "right
program" they land inside lxask's own 96-99% range, so that row is a match, not a
win: Opus missed 2 of 150, Sonnet 3, Haiku 6.

Opus is the most accurate on every panel row. Over all 1,297 questions it passes
1,120, Sonnet 1,100 and Haiku 1,069, and the gaps hold up when the same questions
are compared pair by pair (last table of the report).

## Speed and cost

| | Haiku 5.5 | Sonnet 5.5 | Opus 5.5 |
|---|---|---|---|
| median | 0.41 s | 0.70 s | 0.64 s |
| 9 in 10 answers within | 0.82 s | 1.31 s | 1.79 s |
| answers within 2 s | 99% | 100% | 93% |
| slowest | 2.93 s | 1.89 s | 3.65 s |
| cost per 1,000 answers | $0.10 | $1.38 | $3.64 |

Times are for the 150 everyday questions, asked one at a time, from a cloud
machine close to the API. A home connection adds a few network round trips to
each answer. Opus is as quick as Sonnet on a typical question and slower on the
ones it stops to think about, which is where its 7% over 2 s come from.

The whole run cost $6.64: $0.13 for Haiku, $1.79 for Sonnet and $4.72 for Opus.

## Where manny is not ahead of lxask

- **Right program, tldr examples: 56-64% against lxask's 75%.** Each question was
  written from one tool's manual page, and only that tool counts. "How do I
  calculate 5+7" wants `let`, and "pipe input to a log file" wants `logsave`.
  manny answers `echo $((5+7))` and `tee -a`. lxask looks its answers up in those
  same pages, and itself calls this set a weaker test.
- **Right program, NL2Bash: Haiku 72.7% and Sonnet 78.0% against 80%.** Opus is at
  81.3%. Same rule: one reference command, and its program is the only right one.
- **Multi-part requests: 89.5-91.2% of parts against 91-100%.** A part counts when
  the command runs the same program as the reference, so `id -Gn deploy` misses
  where the reference used `groups deploy`.
- **Vague requests: Opus 79.2% against 79%.** Opus answered five of the eight
  vague proxy questions with a command where lxask's set wants a question back.
  Sonnet scores 87.5% and Haiku 83.3%.

## What the misses show

These are the gaps worth closing next, most common first.

1. **Stray text around the command.** Sometimes the reply carries a sentence of
   explanation or the model's own second thoughts before the command, and manny
   prints all of it: 72 of Haiku's 1,297 answers, 25 of Sonnet's and 5 of Opus's.
   Keeping only the last paragraph of those replies would gain Haiku 9 passes
   and Sonnet 3, and cost Opus 1.
2. **Tasks that depend on what is in the file.** "What's the average value for
   rows labeled indoor in readings.tsv" needs the column numbers. manny cannot see
   the file, so it guesses or leaves a placeholder such as `VALUE_COL`.
3. **Show it or change it.** "Turn tabs into commas in fields.txt": Opus edited
   the file in place five times where the judge wanted the result printed and the
   file left alone.
4. **Output dressed up.** `tar -tvf` where `-tf` was wanted, `grep -n`, `find -ls`,
   "Identical" where the judge expects "same". Right tool, extra detail.
5. **One refusal.** Opus declined "check if google.com resolves without dig or
   nslookup" once, with the fallback setting on. Asked again it answered. That
   was the only failed run of manny in 3,891.

Two of Opus's misses on the everyday questions are answers most people would
accept: `dpkg-query -W` for "list installed packages" (the set accepts `dpkg` and
`apt`), and `time COMMAND` for "measure how long a command takes" (lxask's parser
skips the shell keyword `time` and sees only `COMMAND`). They are counted as
misses here because lxask's judge counts them so.

## Files

- `report.md`: every table, written by `bench.py report`.
- `<model>.summary.json`: the numbers behind the tables.
- `<model>.scores.jsonl`: one line per question with manny's command, the time it
  took and the verdict.
