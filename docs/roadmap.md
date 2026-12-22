# Suggested GitHub issues

1. **Add an opt-in CI policy for visible instruction drift.** Preserve the existing compare exit behavior; let a separate policy command distinguish changed, unchanged, and unknown. Test that unsupported snapshots are never reported as unchanged.
2. **Support an explicitly supplied list of fallback basenames.** Keep the default unchanged, reject paths and protected names, and publish which fallback policy was applied. Do not discover live agent settings.
3. **Compare a bounded set of declared directories in one report.** Reuse verified metadata across common ancestors and give each target its own cumulative budget and completeness label. Keep path inventory limited to caller-supplied directories.
