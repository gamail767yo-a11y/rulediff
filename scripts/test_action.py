"""Smoke the action's gate entry point against disposable synthetic repositories."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
CLI = str(Path(sys.argv[1]).resolve(strict=True))

def check(work, temp, code, verdict, **inputs):
    out = temp / "output"
    out.write_text("")
    env = dict(os.environ, GITHUB_WORKSPACE=str(work), GITHUB_OUTPUT=str(out), GATE_CLI=CLI, **inputs)
    result = subprocess.run([sys.executable, "-I", str(ROOT / "scripts/action_gate.py")], env=env,
                            cwd=work, capture_output=True, text=True, check=False)
    assert result.returncode == code, (result.returncode, result.stdout, result.stderr)
    assert out.read_text() == "verdict=" + verdict + "\n", out.read_text()
    assert result.stdout.strip().endswith(": " + verdict) and not result.stderr, result
    assert "private-value" not in result.stdout + result.stderr

with tempfile.TemporaryDirectory() as name:
    temp = Path(name)
    fixture = subprocess.check_output(["sh", str(ROOT / "fixtures/build.sh"), str(temp / "data")], text=True)
    work = Path(fixture.strip())
    cfg = dict(GATE_BASE="refs/heads/baseline", GATE_CANDIDATE="refs/heads/candidate",
               GATE_DIRECTORY="services/editor/src/component", GATE_BUDGET="32768")
    check(work, temp, 0, "within-budget", **cfg)
    cfg["GATE_BUDGET"] = "18"
    check(work, temp, 1, "over-budget", **cfg)
    cfg.update(GATE_DIRECTORY="services/link", GATE_CANDIDATE="refs/heads/baseline", GATE_BASE="refs/heads/candidate")
    check(work, temp, 3, "incomplete", **cfg)
    cfg["GATE_BASE"] = "refs/heads/missing"
    check(work, temp, 2, "configuration-error", **cfg)
print("4 synthetic RuleDiff action cases passed")
