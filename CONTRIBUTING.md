# Contributing to RuleDiff

Start with the smallest **synthetic** Git repository that reproduces a difference. Include the requested directory, the two local refs, the byte budget, and the expected selection or visibility change. Do not paste real instruction text, credentials, home configuration, or agent transcript data. A report can still show repository-relative filenames; inspect it before sharing.

1. Run `cargo fmt --check` and `cargo test --locked`.
2. Verify the change through `rulediff compare`, not only an internal helper.
3. For changes to selection logic, link a specific public upstream source revision and test both the matching default and an out-of-scope case. Never claim that static checks prove agent behavior.
4. Keep all tests local and disposable. Production code must not execute Markdown, contact a model, alter the repository, or discover user configuration.

Contributions are accepted under the MIT License.
