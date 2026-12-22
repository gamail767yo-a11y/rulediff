# RuleDiff

**[▶ Watch the short video walkthrough (MP4)](https://github.com/gamail767yo-a11y/rulediff/releases/download/v0.2.0/rulediff-motion.mp4)**

[View the recorded comparison — no installation](https://gamail767yo-a11y.github.io/rulediff/) · [Download latest release](https://github.com/gamail767yo-a11y/rulediff/releases/latest)

**Review which repository instructions would change for a chosen directory.**

RuleDiff is a local Rust CLI for comparing a specific repository’s
instruction files across two explicitly selected local Git revisions. It models
a scoped instruction-discovery rule over those repository snapshots and
reports the differences without starting a coding agent.

This is **static evidence** about files selected under the model, not
evidence that an active agent loaded, interpreted, or obeyed them.
RuleDiff does not inspect an agent session, personal instructions, private
runtime files or prompt history. It does not execute instruction text,
invoke hooks, clone/fetch repositories or change the working tree.

## Use as a GitHub Action

Add `uses: gamail767yo-a11y/rulediff@e2231761e37cf00ee8d0ed324817b9194cc8b8d6` after a full checkout. On pull requests the default revisions are the event's base and head commits. On ordinary pushes they are the previous and current commit. With manual events, new branches, missing history, or unusual refs, pass two existing local commits explicitly through `with.base` and `with.candidate`; unavailable revisions fail, not pass.

```yaml
name: Instruction byte budget
on: [pull_request]
permissions: { contents: read }
jobs:
  check:
    runs-on: ubuntu-24.04
    timeout-minutes: 10
    steps:
      - uses: actions/checkout@11bd71901bbe5b1630ceea73d27597364c9af683 # v4.2.2
        with: { fetch-depth: 0, persist-credentials: false }
      - uses: gamail767yo-a11y/rulediff@e2231761e37cf00ee8d0ed324817b9194cc8b8d6
        with:
          directory: .
          budget: '32768'
```

The action builds only its own pinned source with the committed Cargo.lock. Requires Linux, Bash, Git, Python 3 and stable Rust 1.85+; the first build downloads locked crates. No tokens, write permissions, instruction execution, automatic uploads or raw report output. Use a clean ordinary checkout, not a linked worktree or a repo using external Git config includes. Do not supply secrets or use `pull_request_target`.

The step succeeds only for `within-budget`; `over-budget`, `configuration-error` and `incomplete` fail. The optional `verdict` output exposes that fixed label when the CLI runs. This checks only the **candidate byte budget for one scope**, not semantic correctness, agent behavior, or approval of PR changes. To inspect differences, run the CLI locally. Pin third-party actions to reviewed full commit SHAs as shown; inspect updates before changing the pin.

## Why a raw file diff is not enough

The committed synthetic fixture for `services/editor/src/component` makes two easily missed cases reproducible. With an 18-byte budget:

| Source (in order) | Baseline | Candidate |
| --- | --- | --- |
| Root `AGENTS.md` | 5 bytes, visible text | 5 bytes, changed visible text |
| `services/AGENTS.override.md` | 7 bytes, masks ordinary file | 7 bytes, unchanged; edited ordinary file stays masked |
| `services/editor/AGENTS.md` | 6 bytes admitted | 6 bytes admitted; different suffix is clipped |
| Deeper levels | no bytes left | no bytes left |

A raw Git diff identifies edited files; RuleDiff explains which selected source and visible prefix differ in the chosen scope. This table summarizes the **included synthetic fixture**, not a live agent run. [Reproduce it](#try-it-on-the-synthetic-calibration-repository) · [Fixture details](fixtures/README.md) · [Independent comparison](docs/comparison.md).

## Build from source

Use Git on PATH and the Rust/Cargo toolchain pinned by the checkout to
1.100.1. The crate declares Rust 1.85 as its minimum. From the extracted
source directory:

```sh
git clone https://github.com/gamail767yo-a11y/rulediff.git
cd rulediff
cargo build --locked
cargo run --locked -- compare \
  --repo /absolute/path/to/your-checkout \
  --base refs/heads/main --candidate HEAD \
  --directory services/payments
```

Provide the physical root of one trusted local checkout with an ordinary
`.git/` directory. Bare repositories, linked-worktree pointer files, alternate
object stores and external Git config includes are not supported. The target is a
repository-relative directory inside the two committed snapshots; it is not
a filesystem path to scan. `.` selects the snapshot root. Use explicit local
branch or tag refs (for example `refs/heads/main` or `refs/tags/v1`) or
`HEAD`, or a full local commit object ID. Do not pass URLs, arbitrary Git
revision expressions or a working-tree diff. The comparisons are between
committed objects, so uncommitted instruction edits are not included.
A local source install is also available with `cargo install --path . --locked`;
the resulting executable is `rulediff`.

Add `--format json` for a structured report or
`--format html > rulediff-report.html` for a standalone local report. Text is
the default. Without a gate, exit **0** means a report was produced, even if
a change was found or the comparison is incomplete. Exit **2** means invalid
arguments or input that prevents a report.

For pre-merge checks, add `--check-budget`. Exit **1** means that the
candidate projection clipped a file or skipped a selected non-empty file
because the budget ran out. Exit **3** means the candidate scope is incomplete
and a budget verdict would be a guess. Exit **0** with this flag means neither
condition applies in the chosen candidate scope. The report is still written
to stdout for exits 1 and 3; the diagnostic goes to stderr. This is a candidate
budget check, not a check for differences from the baseline, semantic conflicts,
or actual runtime loading. See the [0.2 investigation](docs/updates-0.2.md).

### Use the budget gate in CI

Run this Bash step from the root of a trusted local checkout with `rulediff`
on PATH. Set `RULEDIFF_BASE` and `RULEDIFF_CANDIDATE` to commits or refs
that already exist in that checkout, and `RULEDIFF_DIRECTORY` to the
repository-relative scope to check.

```bash
set -eu
repo=$(pwd -P)
report_dir=$(mktemp -d "${TMPDIR:-/tmp}/rulediff-ci.XXXXXX")
report_dir=$(cd "$report_dir" && pwd -P)
report="$report_dir/report.json"

status=0
rulediff compare --repo "$repo" \
  --base "${RULEDIFF_BASE:-refs/heads/main}" \
  --candidate "${RULEDIFF_CANDIDATE:-HEAD}" \
  --directory "${RULEDIFF_DIRECTORY:-services/payments}" \
  --budget "${RULEDIFF_BUDGET:-32768}" --format json --check-budget \
  > "$report" || status=$?

case "$status" in
  0) printf 'Candidate is within budget.\n' ;;
  1) printf 'Candidate exceeds its budget; inspect the local report.\n' >&2 ;;
  3) printf 'Candidate scope is incomplete; no budget verdict.\n' >&2 ;;
  *) printf 'RuleDiff failed (exit %s); a report may not be available.\n' "$status" >&2 ;;
esac
printf 'Local report path: %s\n' "$report"
exit "$status"
```

Exit 1 and exit 3 both fail the step and retain the JSON report for local
inspection. Do not configure automatic artifact uploads for this path:
reports can contain private repository-relative filenames. This gates only
the candidate byte budget, not the meaning of the instructions or whether an
agent will load them at runtime.

With the [synthetic fixture below](#try-it-on-the-synthetic-calibration-repository),
set the base to `refs/heads/baseline`, candidate to `refs/heads/candidate`, scope
to `services/editor/src/component`, and budget to 18. RuleDiff reports
`rulediff: candidate budget clipped or skipped bytes in 3 selected file(s)`
and exits 1. Set the scope to `services/link` and swap the refs so that the
baseline snapshot's unsupported entry is in the candidate. RuleDiff reports
`rulediff: candidate budget check is inconclusive` and exits 3.

## Try it on the synthetic calibration repository

```sh
scratch=$(mktemp -d "${TMPDIR:-/tmp}/rulediff-demo.XXXXXX")
scratch=$(cd "$scratch" && pwd -P)
repo=$(sh fixtures/build.sh "$scratch/case")
cargo run --locked -- compare --repo "$repo" \
  --base refs/heads/baseline --candidate refs/heads/candidate \
  --directory services/editor/src/component --budget 18 --format html \
  > "$scratch/report.html"
```

Open `report.html` locally. This creates a fresh, disposable Git repository
with invented rules, not a copy of your project. The [fixture notes](fixtures/README.md)
explain why one raw instruction has a committed edit beyond the cutoff while its visible
prefix is unchanged. The fixture generator writes only that new test
repository; RuleDiff itself reads already committed data.

## What the projection measures

1. Walk from the committed repository root down to the chosen directory.
   At each level, select the first supported regular file in this order:
   `AGENTS.override.md`, then `AGENTS.md`. A blank selected override masks
   that directory's ordinary file and contributes no instruction text. An
   unsupported entry can make the selection unknown instead of falling back.
2. Apply one cumulative project byte budget in root-to-target order.
   The default is **32,768 bytes**; `--budget N` selects an explicit budget
   up to 1 MiB. A prefix is cut at byte boundaries before lossy UTF-8 decoding;
   the whitespace check only decides whether a prefix is blank. A blank contribution uses no budget. Large inputs beyond the
   8 MiB per-file limit are marked unsupported, not silently treated as empty.
3. Compare selected sources and the visible modeled text between the two
   committed snapshots. RuleDiff never prints instruction text, lines or
   object IDs. Reports can contain selected repository-relative filenames,
   which may themselves be sensitive.

This is a deliberately small **repository-only** projection. It does not
follow instruction-file symlinks or Git submodules. Reports distinguish
unknown evidence from a definite selection or content change. It does not
read or guess custom project markers, fallback filenames, personal/global
configuration, session inputs, agent priority decisions, or branch-specific
uncommitted edits. It does not normalize or validate the intended meaning of
instructions.

## Related tools and motivation

[OpenAI’s current AGENTS.md guide](https://learn.chatgpt.com/docs/agent-configuration/agents-md)
describes project discovery from the Git root toward the working directory,
choosing at most one file at a directory level, with an override name
before the ordinary file. It also describes separate personal guidance,
configurable fallback names, and a combined size limit. The
[public selector and reader pinned for this comparison](https://github.com/openai/codex/blob/ec29bc224d01685e84c0886f2aa2b204bfa5db63/codex-rs/core/src/agents_md.rs)
distinguish choosing a file from skipping a blank contribution; the same
directory's lower-priority file does not automatically get a second choice.
See the [upstream empty-override report](https://github.com/openai/codex/issues/54755)
for this boundary. The selected-repo model does not claim to cover every
client setting or runtime source.

[Codex issue #67223](https://github.com/openai/codex/issues/67223) is a
December 2026 user report about the app apparently not following expected
instructions and confirmations. It motivates separating what is written
and selected from what an agent actually does. RuleDiff does not reproduce,
diagnose or fix that report.

A source file diff is useful when you know which file is in play.
[agents-md-doctor](https://github.com/ItsHege/agents-md-doctor) also explains local selection and byte budgets,
and [agnix](https://github.com/agent-sh/agnix) lints several agent configuration
formats. [Agent Relay Check](https://github.com/openai/codex/discussions/56176)
describes inspection and fresh-session before/after checks that use Codex
itself. RuleDiff's narrower job is a local Git-snapshot comparison for one
selected directory, without invoking Codex or running an agent. It is not
the first instruction diagnostic or a general linter.

Run `cargo test --locked` for the synthetic tests. See the [reproducible comparison](docs/comparison.md) for the measured overlap with a Git/manual reference and a separate budget tool. With Python 3 you can
also run `python3 scripts/compare.py target/debug/rulediff` after a debug
build to check the independent hand-calculated cases.

[Contributing](CONTRIBUTING.md) · [Suggested issues](docs/roadmap.md) · [MIT License](LICENSE).
