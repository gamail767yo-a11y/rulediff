"""Native Windows compatibility probe using only test-owned synthetic Git data."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def run(args, **kwargs):
    return subprocess.run(args, check=True, capture_output=True, **kwargs)


def git(repo, *args):
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull,
               GIT_TERMINAL_PROMPT="0", GIT_AUTHOR_NAME="Synthetic Fixture",
               GIT_AUTHOR_EMAIL="fixture@example.invalid",
               GIT_COMMITTER_NAME="Synthetic Fixture",
               GIT_COMMITTER_EMAIL="fixture@example.invalid")
    return run(["git", "-C", str(repo), "-c", "core.autocrlf=false",
                "-c", "commit.gpgSign=false", "-c", "core.hooksPath=" + str(repo / "empty-hooks"),
                *args], env=env)


def create_junction(alias, target):
    if os.name == "nt":
        run(["cmd.exe", "/d", "/c", "mklink", "/J", str(alias), str(target)])
    else:
        alias.symlink_to(target, target_is_directory=True)


def remove_alias(alias):
    if os.name == "nt":
        os.rmdir(alias)
    else:
        alias.unlink()


binary = str(Path(sys.argv[1]).resolve(strict=True))
print(run([binary, "--version"]).stdout.decode().strip())
with tempfile.TemporaryDirectory(prefix="windows-probe-") as temp:
    root = Path(temp)
    repo = root / "fixture repo"
    repo.mkdir()
    (repo / "empty-hooks").mkdir()
    git(repo, "init", "--quiet", "--initial-branch=baseline", "--object-format=sha1")
    (repo / "AGENTS.md").write_bytes(b"base note\n")
    git(repo, "add", "AGENTS.md")
    git(repo, "commit", "--quiet", "-m", "synthetic baseline")
    git(repo, "switch", "--quiet", "-c", "candidate")
    (repo / "AGENTS.md").write_bytes(b"candidate note\n")
    git(repo, "add", "AGENTS.md")
    git(repo, "commit", "--quiet", "-m", "synthetic candidate")

    def compare(path, budget):
        return subprocess.run(
            [binary, "compare", "--repo", str(path), "--base", "refs/heads/baseline",
             "--candidate", "refs/heads/candidate", "--directory", ".", "--budget",
             str(budget), "--format", "json", "--check-budget"], capture_output=True)

    full = compare(repo, 32768)
    assert full.returncode == 0, full.stderr
    report = json.loads(full.stdout)
    assert report["schema_version"] == 1 and report["complete"] is True
    assert report["base"]["used_bytes"] == 10
    assert report["candidate"]["used_bytes"] == 15
    clipped = compare(repo, 5)
    assert clipped.returncode == 1, clipped.stderr
    assert json.loads(clipped.stdout)["candidate"]["used_bytes"] == 5

    # A reparse-point/junction repository alias must not be treated as a real path.
    # Exercise the same rule with a synthetic symlink on Unix for development.
    alias = root / "alias"
    create_junction(alias, repo)
    try:
        rejected = compare(alias, 32768)
        assert rejected.returncode != 0, "Accepted a linked repository root"
    finally:
        remove_alias(alias)
    assert (repo / "AGENTS.md").read_bytes() == b"candidate note\n"
    print("Native Git comparison, byte-budget gate and linked-root rejection passed")
