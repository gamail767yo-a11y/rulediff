# A changed instruction can still be invisible

The disposable calibration repository has two commits and an 18-byte budget for one directory. The root takes 5 bytes. An override takes 7 and masks an edited ordinary file. Only 6 bytes remain for the next file: its committed suffix changes, but its admitted prefix does not.

In the same comparison, an edit at the root **is** visible. A raw file diff correctly reports edits in all of these places; the projection answers which edits reach the selected directory under this budget. It does not establish what a running coding agent actually read.

[Build and compare both synthetic commits](../fixtures/README.md) · [What was cross-checked](../docs/comparison.md)
