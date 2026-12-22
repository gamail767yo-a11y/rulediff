"""Entry point of the GitHub composite action; no subprocess shell or raw CLI output."""
import os
from pathlib import Path
import subprocess
import sys


def main():
    root = Path(os.environ["GITHUB_WORKSPACE"]).resolve(strict=True)
    cli = Path(os.environ["GATE_CLI"]).resolve(strict=True)
    if not root.is_dir() or not cli.is_file():
        raise ValueError
    base, candidate = os.environ["GATE_BASE"], os.environ["GATE_CANDIDATE"]
    directory, budget = os.environ["GATE_DIRECTORY"], os.environ["GATE_BUDGET"]
    if not base or not candidate or not directory or not budget.isascii() or not budget.isdecimal():
        raise ValueError
    args = [str(cli), "compare", "--repo", str(root), "--base", base,
            "--candidate", candidate, "--directory", directory, "--budget", budget,
            "--format", "json", "--check-budget"]
    status = subprocess.run(args, cwd=root, env={"PATH": os.defpath},
                            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                            stderr=subprocess.DEVNULL, timeout=120, check=False).returncode
    labels = {0: "within-budget", 1: "over-budget", 2: "configuration-error", 3: "incomplete"}
    code = status if status in labels else 2
    verdict = labels[code]
    print("RuleDiff: " + verdict)
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        output.write("verdict=" + verdict + "\n")
    return code


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, KeyError, RuntimeError, subprocess.TimeoutExpired):
        print("Invalid action inputs, missing CLI, or execution limit reached.", file=sys.stderr)
        sys.exit(2)
