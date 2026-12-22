# Why 0.2 adds a candidate budget check

## Evidence from adjacent projects

- [vLLM #72297](https://github.com/vllm-project/vllm/issues/72297)
  (December 7, 2026) reports a 41,752-byte Rust instruction chain against
  Codex's default 32,768-byte limit. This is a reported case, not a claim that
  all projects hit the cap. Semantic inconsistency mentioned in that issue
  is outside the scope of this patch.
- [OpenAI Codex PR #59445](https://github.com/openai/codex/pull/59445) added
  warnings for project instruction byte limit cases. RuleDiff's check is
  for a committed candidate **before** code review or launch, not a replacement
  for these runtime warnings.
- [Codex #67950](https://github.com/openai/codex/issues/67950) (December 14)
  reports a transient filesystem read issue on resume. Static commits do not
  diagnose that. The report reinforces why unknown evidence must not be
  presented as a pass. [agents-md-budget](https://github.com/PranavMishra28/agents-md-budget/tree/v0.1.0)
  already exits nonzero on budget loss for one materialized checkout.

## Observable improvement

0.1 prints structured cutoff evidence but exit 0 says only that it produced a
report. 0.2 adds an opt-in candidate check that a normal CI job can enforce
without parsing JSON. Scope and output schema remain unchanged.

| Synthetic candidate scope | v0.1 | v0.2 with `--check-budget` |
| --- | --- | --- |
| Partial third file, later files skipped | 0, valid report | 1, same report |
| Exactly fitting root | 0, valid report | 0, same report |
| Exhausted budget with only selected zero-byte file left | 0, valid report | 0; no bytes missing |
| A clipped blank prefix | 0, valid report | 1; nonempty tail was clipped |
| Unsupported candidate committed symlink | 0, incomplete report | 3, still incomplete |
| Unsupported baseline, knowable candidate scope | 0, incomplete comparison | Candidate gate can pass; baseline remains unknown |

This flag checks byte loss in the **candidate**, regardless of whether the
baseline already had loss. It is not a regression-only check and intentionally
does not say the model followed the text. The independent [comparison](comparison.md)
still checks the static selection overlap with actual agents-md-budget.
RuleDiff still handles one directory, two local commits and its documented
subset of file kinds. It does not model runtime configuration and fallbacks,
trust, global or thread instructions, live filesystem problems, or symlink
resolution. There was no Codex session inspection, run, or hidden prompt access.
