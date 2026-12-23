# Public-repository case study: instruction byte budgets in Firstmate

**Measurement date:** 23 December 2026. **Independent local reproduction:** Firstmate does not use, endorse, or contribute to RuleDiff on the evidence presented here.

[Firstmate issue #560](https://github.com/kunchenguid/firstmate/issues/560) discusses reducing the size of its root instruction document, including a maintainer's September 2026 measurement of 80,364 bytes at a specific commit. The project works across multiple coding-agent harnesses. This case study asks a narrower question: how would RuleDiff's repository-only model of the public Codex default byte budget compare that snapshot with a more recent one?

We obtained both public Git commits and ran RuleDiff 0.2.1 built from [source commit `5fc728a`](https://github.com/gamail767yo-a11y/rulediff/commit/5fc728a856fbd5f358ba4928552d171795c605e4) on Linux x86-64. No Firstmate application, hooks, agents, instructions, or project scripts were run. No files were changed in either upstream repository. The input is the root directory at two pinned Git revisions, not a working-tree file or a runtime context capture.

## Observations

| Root instruction file | [September snapshot](https://github.com/kunchenguid/firstmate/blob/b518a256e89c4f3b4072670af5ac8ee5188672da/AGENTS.md) | [December snapshot](https://github.com/kunchenguid/firstmate/blob/ed7ea46a36af068badcd1c2adbcd268f3e75cd55/AGENTS.md) |
| --- | ---: | ---: |
| Full Git blob length | 80,364 bytes | 52,420 bytes |
| Admitted under 32,768-byte model | 32,768 bytes | 32,768 bytes |
| Clipped suffix | 47,596 bytes | 19,652 bytes |
| Truncated under this model | yes | yes |

The file became 27,944 bytes smaller (34.8% of the baseline length). Both snapshots selected the same regular root file, `AGENTS.md`; neither had a root `AGENTS.override.md`. Both projections were complete. The visible prefix changed as well as the full file. RuleDiff's `--check-budget` returned exit 1 for the *candidate*, because the chosen budget still clips 19,652 bytes.

This is an actual byte-level measurement, not a token count, proof of instruction compliance, an assessment of the merits of the refactoring, or an estimate of model runtime behavior. Firstmate and individual harnesses may use different budgets or loading rules. The measurements do not identify which guidance is semantically important or which instructions can be removed.

## Reproduce locally

Install the exact tested RuleDiff source revision with Git and Rust/Cargo (the checkout has a pinned toolchain):

```sh
git clone https://github.com/gamail767yo-a11y/rulediff.git
git -C rulediff checkout --detach 5fc728a856fbd5f358ba4928552d171795c605e4
(cd rulediff && cargo build --locked --release)
RULEDIFF="$PWD/rulediff/target/release/rulediff"
"$RULEDIFF" --version
```

Use a temporary Git repository containing the two exact public commits. The clone does not check out or run any Firstmate content; the separate fetches also work when main has advanced beyond the measured December commit.

```sh
base=b518a256e89c4f3b4072670af5ac8ee5188672da
candidate=ed7ea46a36af068badcd1c2adbcd268f3e75cd55
git clone --no-checkout --depth=2 --single-branch --no-tags --branch main \
  https://github.com/kunchenguid/firstmate.git firstmate-case
git -C firstmate-case fetch --depth=1 --no-tags origin "$base"
git -C firstmate-case fetch --depth=1 --no-tags origin "$candidate"
repo=$(cd firstmate-case && pwd -P)

# Independent raw object lengths (expected 80364 and 52420).
git -C "$repo" cat-file -s "$base:AGENTS.md"
git -C "$repo" cat-file -s "$candidate:AGENTS.md"

# Report any same-directory overrides; both snapshots contain only AGENTS.md
# among these two names.
git -C "$repo" ls-tree "$base" AGENTS.md AGENTS.override.md
git -C "$repo" ls-tree "$candidate" AGENTS.md AGENTS.override.md

status=0
"$RULEDIFF" compare --repo "$repo" \
  --base "$base" --candidate "$candidate" --directory . \
  --budget 32768 --check-budget || status=$?
printf 'RuleDiff exit: %s\n' "$status" # expected 1
```

Selected report lines from the actual run:

```text
Directory: .
Budget: 32768 bytes per snapshot
Projection: Complete

Base (Complete)
  32768 bytes loaded; 0 bytes remaining
  . | Loaded | AGENTS.md | file 80364 bytes; loaded 32768 bytes; truncated: yes; regular: yes; override: no

Candidate (Complete)
  32768 bytes loaded; 0 bytes remaining
  . | Loaded | AGENTS.md | file 52420 bytes; loaded 32768 bytes; truncated: yes; regular: yes; override: no

Changed or unknown projection rows
  . | selection: Unchanged; state: Unchanged; committed content: Changed; loaded prefix: Changed
```

RuleDiff prints no instruction contents. No Firstmate source or instruction text is reproduced here; the figures are observations of public metadata. The pinned source files remain in their original repository.

## Optional use in a project's own CI

For a team that has selected a documented byte budget, run RuleDiff on the trusted local checkout's baseline and candidate commit IDs, with the project-specific directory and `--budget N`. Start with informational reports if there are known existing budget overruns; agree on the budget before enabling a required gate. If gating, preserve failure for exit 1 (over budget), exit 3 (inconclusive projection), and any argument/configuration error. See the [CI example](../README.md#use-the-budget-gate-in-ci) and [RuleDiff's modeled scope](../README.md#what-the-projection-measures). The model is not a substitute for project-specific tests or review of the meaning and safety of any instruction changes.

## Sources

- [Firstmate #560: instruction-file size discussion](https://github.com/kunchenguid/firstmate/issues/560)
- [Firstmate baseline Git revision](https://github.com/kunchenguid/firstmate/commit/b518a256e89c4f3b4072670af5ac8ee5188672da), [candidate Git revision](https://github.com/kunchenguid/firstmate/commit/ed7ea46a36af068badcd1c2adbcd268f3e75cd55)
- [OpenAI AGENTS.md discovery guide](https://learn.chatgpt.com/docs/agent-configuration/agents-md)
- [RuleDiff source at the tested revision](https://github.com/gamail767yo-a11y/rulediff/tree/5fc728a856fbd5f358ba4928552d171795c605e4)
