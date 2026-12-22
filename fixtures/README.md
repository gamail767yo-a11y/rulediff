# Disposable calibration repository

The fixture creates an otherwise empty local repository with `refs/heads/baseline` and `refs/heads/candidate`. Every rule is an obviously synthetic marker for testing byte lengths and source selection. The recipe never opens an existing repository, downloads anything, or reads a Codex configuration. It requires POSIX shell, Git, and a filesystem with symlink support.

```sh
scratch=$(mktemp -d)
scratch=$(cd "$scratch" && pwd -P)
repo=$(sh fixtures/build.sh "$scratch/case")
cargo run -- compare --repo "$repo" --base refs/heads/baseline \
  --candidate refs/heads/candidate --directory services/editor/src/component \
  --budget 18 --format json
```

For that path, the root consumes 5 raw bytes in both revisions. `services/AGENTS.override.md` consumes 7 bytes and hides the edited adjacent `AGENTS.md`. At budget 18, `services/editor/AGENTS.md` receives the 6 bytes left and has the same visible prefix in both revisions despite a different committed suffix. Its descendants do not receive additional budget. At a large enough budget, the empty and whitespace-only overrides in `services/editor/src` both mask their normal files without consuming bytes. A sibling `services/viewer` rule is never part of the editor chain.

Other tracked cases cover missing versus empty (`services/absent`), removal (`services/remove`), selection change with identical contents (`services/switch`), partial multibyte input (`services/unicode`), a truncated blank prefix with budget available for a deeper rule (`services/whitespace/deep`), the 32 KiB default (`services/large/deep`), and a symlink which RuleDiff intentionally does not follow (`services/link`). The fixture tests all output formats without revealing its text marker or absolute path.

Behavior is scoped to Git snapshot rules. The official [AGENTS.md guide](https://learn.chatgpt.com/docs/agent-configuration/agents-md) documents root-to-target layering and the default budget. The [public Codex v0.179.0 implementation](https://github.com/openai/codex/blob/rust-v0.179.0/codex-rs/core/src/agents_md.rs) selects a regular file before filtering empty text and applies the accumulated limit to raw bytes before decoding. RuleDiff deliberately declines symlinks instead of copying live-runtime resolution. Neither Codex nor a model runs in these tests.
