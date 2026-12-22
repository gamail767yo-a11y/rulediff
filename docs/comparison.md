# Independent comparison: two committed trees, one directory

## What the upstream behavior is

[OpenAI's discovery guide](https://learn.chatgpt.com/docs/agent-configuration/agents-md)
describes separate global and project discovery. This tool models only the supported,
regular committed files on one caller-selected **repository-root-to-directory**
chain, not the whole runtime. The
[project scanner at Codex commit `ec29bc22` (2026-12-09)](https://github.com/openai/codex/blob/ec29bc224d01685e84c0886f2aa2b204bfa5db63/codex-rs/core/src/agents_md.rs#L150-L298)
walks ancestors root-first. It selects at most one candidate per directory,
with [override, standard, then configured fallback names](https://github.com/openai/codex/blob/ec29bc224d01685e84c0886f2aa2b204bfa5db63/codex-rs/core/src/agents_md.rs#L379-L420).
The selected override is not retried as a standard file when its contents turn
out to be blank. One raw-byte budget is debited for nonblank accepted prefixes
across the chain. Truncation precedes lossy UTF-8 decoding; the trim check tests
blankness and does not change accepted text. A cut can therefore leave a
whitespace-only prefix that costs nothing. Source-level truncation and
exhaustion warnings exist at the pinned commit; presentations can differ.
The [default settings](https://github.com/openai/codex/blob/ec29bc224d01685e84c0886f2aa2b204bfa5db63/codex-rs/config/defaults.toml)
set 32,768 bytes, empty fallback list, and `.git` marker.

Unlike the live scanner, this program does not read global settings, thread
data, worktree edits or custom project configuration, does not evaluate trust
or platform filesystem state, and does not follow target symlinks or submodules.
It can report an unknown state for unsupported tree entries rather than guess.
Budget zero in the static report can still enumerate selected committed file
metadata; upstream's [top-level loader](https://github.com/openai/codex/blob/ec29bc224d01685e84c0886f2aa2b204bfa5db63/codex-rs/core/src/agents_md.rs#L70-L96)
returns no project instructions for zero budget or an untrusted project. Facts
about static selection are not claims about a live prompt, rule interpretation,
or behavioral compliance.

One concrete use case: [vLLM issue #72297 (Dec 7, 2026)](https://github.com/vllm-project/vllm/issues/72297)
reports a 41,752-byte root-to-leaf chain against the default 32,768-byte budget.
[Codex issue #12115](https://github.com/openai/codex/issues/12115) has user reports
about nested scopes, including a December follow-up. Neither project was scanned
by this comparison, and this tool does not fix the reported runtime problems.

## What ran

The independent checker constructs four disposable Git fixtures, verifies their
explicit expected file modes, byte lengths and contents through `git ls-tree`
and `git show`, then runs the compiled user-facing Rust CLI. Expectations are
short, hand-calculated tables: the checker does not call production internals.
Each run verifies its report ignores a deliberate dirty checkout edit, omits an
invented payload marker and absolute fixture path, and leaves the working tree
unchanged. No agent is started.

| Fixture | Budget | Verified difference |
| --- | ---: | --- |
| Edit beyond cut | 10 B | Five root bytes leave five team bytes; changes in both the clipped tail and exhausted leaf do not change their visible prefixes. |
| Blank override frees budget | 6 B | After two root bytes, the first four override bytes are whitespace. The override shadows the standard team file, costs zero, and lets the leaf receive the four bytes instead. |
| Lossy cut and visible space | 4 B | Root spaces changed to a tab are visible; distinct initial UTF-8 bytes from the two team blobs both decode to a replacement character at the one-byte cut. |
| Exact exhaustion | 4 B | A four-byte root exhausts the budget exactly. Even the selected but empty team file is reported unconsumed by the static projection. Both refs agree. |

Observed on Linux/Git 2.47.3: **4/4** fixture pairs, **8/8** snapshot arms matched
the Git/manual oracle. The optional external lane compared all **8/8** arms
to the actual [agents-md-budget 0.1.0 reference](https://github.com/PranavMishra28/agents-md-budget/blob/v0.1.0/agents_md_budget.py)
(MIT) on the same materialized commits. Both tools agreed on selected relative
path/order, raw size, charged bytes, clipping and exhaustion after normalizing
labels. Its truncated-blank output maps to a blank state with `truncated`
set in this tool. The reference inspects one checkout and can emit dropped
text; we only run it on dummy inputs with `--no-config` and a temporary home,
then discard its text fields. Our pair-level changes have no equivalent output
in that tool; only the independent table checks those.

Run without third-party tools after building this package:

```sh
cargo build --locked
python3 -I scripts/compare.py ./target/debug/rulediff
```

Optional: review the linked reference, save that exact Python file locally, and
pass `--reference /path/to/agents_md_budget.py`. The checker validates its SHA-256
before running the isolated synthetic lane and does not download anything.

## Other related tools

- `git diff` shows edits between commits directly. It does not account for
  selection and budget in a particular directory; it is still the right tool
  for reviewing actual content changes.
- [driftcheck](https://github.com/kumar-miskin/driftcheck) lints instruction files
  for stale paths, commands and oversize documents. This tool compares two
  committed projections instead of linting rule text.
- [RuleReceipt](https://github.com/rulereceipt/rulereceipt) checks completed
  agent sessions against rules. This tool neither reads sessions nor says what
  an agent followed.
- [harnesspm](https://github.com/tenphi/harnesspm) manages agent harnesses and
  exposes budget visibility in project status. This program installs no
  harnesses, only projecting the selected committed trees.

There is no speed or overall Codex equivalence claim. Other software already
uses the name [`rulediff`](https://pkg.go.dev/github.com/dodobrands/aitriage/scripts/rulediff)
for an unrelated report comparison. The current package name is not a novelty claim.
