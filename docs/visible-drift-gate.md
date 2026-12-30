# CI gate for modeled visible instruction drift

The development CLI offers `--check-visible-drift` for a comparison of two
explicit committed Git revisions, a selected directory and one cumulative
byte budget. Use it when reviewing whether the instruction contribution at
any selected directory level would change under RuleDiff's static model.
This is not a semantic analysis or proof of what a running coding agent
loaded, interpreted, or obeyed.

```sh
scratch=$(mktemp -d)
scratch=$(cd "$scratch" && pwd -P)
repo=$(sh fixtures/build.sh "$scratch/case")
rulediff compare --repo "$repo" \
  --base refs/heads/baseline --candidate refs/heads/candidate \
  --directory services/editor/src/component --budget 32768 \
  --format json --check-visible-drift
```

This is the repository's synthetic public fixture. The root and editor
selected visible content differ, so the command exits 1 even though the
candidate fits the budget. At a smaller 18-byte budget the root still
differs. A raw-only edit entirely beyond the cutoff or a masked ordinary
instruction does not count as visible drift. A blank selected override
makes the same no-text contribution as an empty selection, even if its
file bytes or selection metadata change. Comparison is at individual
root-to-target directory levels, not a flattened concatenated prompt.

| Exit | Meaning with `--check-visible-drift` |
| --- | --- |
| 0 | Both projections are complete and no selected visible contribution differs. |
| 1 | Both projections are complete and at least one selected visible contribution differs. |
| 2 | Invalid arguments or a failure producing a report. |
| 3 | Either projection is incomplete; no full-scope verdict. |

The same text, JSON or HTML report is written to stdout as without a gate.
Only the opt-in exit status and a fixed stderr diagnostic change. The
report includes repository-relative file names, not instruction text or
object IDs; review it before sharing. An unsupported symlink or other
incomplete projection returns 3 even if a known earlier contribution differs.
The gate adds no new report fields. If explicit `--fallback` basenames are
supplied, the gate evaluates that same opt-in projection (including the
existing fallback metadata), not the default-name projection. This option is mutually exclusive with
`--check-budget`; use separate checks when both policies matter.

The [long AGENTS.md user report](https://github.com/openai/codex/issues/43075)
and [nested discovery discussion](https://github.com/openai/codex/issues/12115)
illustrate why a raw file edit is different from a modeled visible change.
The more recent [Desktop reproduction report](https://github.com/openai/codex/issues/71285)
carefully distinguishes inaccurate model recitation from actual missing
context; RuleDiff cannot diagnose those runtime symptoms. Current upstream
[Codex project instruction code](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/core/src/agents_md.rs)
includes budget warnings, so the value here is static pre-merge comparison,
not a claim that every current client silently truncates instructions.
