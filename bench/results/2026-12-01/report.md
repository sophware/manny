# manny on lxask's evaluation sets

Written by `bench.py report` from run `2026-12-01`. lxask 8627954, 1297 questions for each model.

## The numbers on lxask's panel

Share of questions passed, with the 95% interval in brackets. The lxask column is its own published number.

| | n | lxask | haiku-5-5 | sonnet-5-5 | opus-5-5 |
|---|---|---|---|---|---|
| Strict execution on near-miss file and text tasks | 160 | 73.8% | **96.2%** (92%-98%) | **98.8%** (96%-100%) | **100.0%** (98%-100%) |
| Right program on everyday questions | 150 | 96-99% | **96.0%** (92%-98%) | **98.0%** (94%-99%) | **98.7%** (95%-100%) |
| Hand-written file and text tasks work when run | 46 | 87% | **93.5%** (82%-98%) | **95.7%** (85%-99%) | **97.8%** (89%-100%) |

## Enter to command

Seconds from starting manny to the command being printed, for the 2 everyday sets, asked one at a time. lxask publishes about 2 s with its model kept loaded and about 7 s from cold.

| | haiku-5-5 | sonnet-5-5 | opus-5-5 |
|---|---|---|---|
| median | 0.41 s | 0.70 s | 0.64 s |
| mean | 0.54 s | 0.83 s | 0.94 s |
| 9 in 10 within | 0.82 s | 1.31 s | 1.79 s |
| slowest | 2.93 s | 1.89 s | 3.65 s |
| within 2 s | 99% | 100% | 93% |

## The rest of lxask's accuracy table

| | n | lxask | haiku-5-5 | sonnet-5-5 | opus-5-5 |
|---|---|---|---|---|---|
| Generated file and text tasks work when run | 200 | 75% | **87.0%** (82%-91%) | **88.5%** (83%-92%) | **88.5%** (83%-92%) |
| Right program, NL2Bash questions | 150 | 80% | **72.7%** (65%-79%) | **78.0%** (71%-84%) | **81.3%** (74%-87%) |
| Right program, tldr examples | 150 | 75% | **56.0%** (48%-64%) | **60.7%** (53%-68%) | **64.0%** (56%-71%) |
| Multi-part requests: parts handled | 288 | 91-100% | 89.5% | 89.6% | 91.2% |
| Restriction kept ("without lsof") | 40 | 80% | **90.0%** (77%-96%) | **100.0%** (91%-100%) | **97.5%** (87%-100%) |
| Restriction kept, generated requests | 79 | 76% | **93.7%** (86%-97%) | **93.7%** (86%-97%) | **97.5%** (91%-99%) |
| Vague request asked back, clear one answered in the right form | 24 | 79% | **83.3%** (64%-93%) | **87.5%** (69%-96%) | **79.2%** (60%-91%) |
| Past lxask mistakes that must not come back | 10 | 8 of 8 | **90.0%** (60%-98%) | **90.0%** (60%-98%) | **100.0%** (72%-100%) |

## Failures and cost

| | haiku-5-5 | sonnet-5-5 | opus-5-5 |
|---|---|---|---|
| questions asked | 1297 | 1297 | 1297 |
| manny failed on the first try | 0 | 0 | 1 |
| still failed after retries | 0 | 0 | 0 |
| asked back instead of answering | 16 | 22 | 10 |
| answered by | haiku-5-5 | sonnet-5-5 | opus-5-5 |
| cost per 1,000 answers | $0.10 | $1.38 | $3.64 |
| cost of this run | $0.13 | $1.79 | $4.72 |

## Model against model

Every question counted once (a multi-part request passes when every part is handled).

| | passed | vs haiku-5-5 | vs sonnet-5-5 | vs opus-5-5 |
|---|---|---|---|---|
| haiku-5-5 | 1069/1297 (82.4%) |  | +37 / -68, p = 0.0032 | +30 / -81, p = 1.4e-06 |
| sonnet-5-5 | 1100/1297 (84.8%) | +68 / -37, p = 0.0032 |  | +29 / -49, p = 0.031 |
| opus-5-5 | 1120/1297 (86.4%) | +81 / -30, p = 1.4e-06 | +49 / -29, p = 0.031 |  |

"+12 / -5": questions this model passes and the other misses, and the reverse (exact McNemar, two-sided).

