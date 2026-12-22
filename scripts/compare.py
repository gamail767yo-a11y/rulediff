#!/usr/bin/env python3
"""Independent public-CLI fixture comparison; never inspect a real Git checkout."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = "AGENTS.md"
TEAM = "team/AGENTS.md"
TEAM_OVERRIDE = "team/AGENTS.override.md"
LEAF = "team/leaf/AGENTS.md"
SIBLING = "team/sibling/AGENTS.md"
CANARY = b"SYNTHETIC_RULE_PAYLOAD_NOT_IN_REPORT"
NAME = "team/leaf"
REFERENCE_SHA256 = "006c8c6d9316ab772ef79f3f796822a7aaff250715374ed1ada67b408e2163e3"
BASE, CANDIDATE = "refs/heads/baseline", "refs/heads/candidate"


def run(args, env, *, cwd=None, allowed=(0,), stdin=None):
    result = subprocess.run(
        [str(a) for a in args], input=stdin, stdout=subprocess.PIPE,
        stderr=subprocess.PIPE, cwd=cwd, env=env, timeout=10, check=False,
    )
    if result.returncode not in allowed:
        raise RuntimeError(f"{Path(args[0]).name} failed (exit {result.returncode})")
    return result.stdout


def verify(actual, expected, label):
    if actual != expected:
        # This script handles only authored dummy values, but its failures also
        # deliberately omit payloads, absolute paths and hashes.
        raise RuntimeError(f"comparison mismatch: {label}")


def row(directory, path, size, loaded, state, cut=False, *, both=False):
    return {
        "directory": directory, "path": path, "size_bytes": size, "loaded_bytes": loaded,
        "state": state, "truncated": cut, "regular_present": bool(path) and (
            both or not path.endswith(".override.md")
        ),
        "override_present": bool(path) and path.endswith(".override.md"),
    }


def change(directory, *, selection=False, state=False, raw=True, visible=False):
    return {"directory": directory, "selection_changed": selection,
            "state_changed": state, "raw_content_changed": raw,
            "visible_prefix_changed": visible}


# Explicit expected static scan from manual byte arithmetic, not a reimplementation
# of the program. Far-side strings/Git modes are only scaffolding for fixtures.
SCENARIOS = {
    "edit-beyond-cut": (
        10,
        {ROOT: b"ROOT\n", TEAM: b"ABCDE-base", LEAF: CANARY + b"-a", SIBLING: b"a"},
        {ROOT: b"ROOT\n", TEAM: b"ABCDE-candidate", LEAF: CANARY + b"-b", SIBLING: b"b"},
        [row(".", ROOT, 5, 5, "loaded"), row("team", TEAM, 10, 5, "loaded", True),
         row(NAME, LEAF, 38, 0, "budget_exhausted")],
        [row(".", ROOT, 5, 5, "loaded"), row("team", TEAM, 15, 5, "loaded", True),
         row(NAME, LEAF, 38, 0, "budget_exhausted")],
        [change("team"), change(NAME)],
    ),
    "blank-override-frees-budget": (
        6,
        {ROOT: b"R\n", TEAM: b"TEAM\n", LEAF: b"LEAF-abcdef"},
        {ROOT: b"R\n", TEAM: b"TEAM\n", TEAM_OVERRIDE: b" \t\n   x", LEAF: b"LEAF-abcdef"},
        [row(".", ROOT, 2, 2, "loaded"), row("team", TEAM, 5, 4, "loaded", True),
         row(NAME, LEAF, 11, 0, "budget_exhausted")],
        [row(".", ROOT, 2, 2, "loaded"),
         row("team", TEAM_OVERRIDE, 7, 0, "blank", True, both=True),
         row(NAME, LEAF, 11, 4, "loaded", True)],
        [change("team", selection=True, state=True, visible=True),
         change(NAME, state=True, raw=False, visible=True)],
    ),
    "lossy-byte-cut-and-visible-space": (
        4,
        {ROOT: b"x \n", TEAM: "éZ\n".encode(), SIBLING: b"a"},
        {ROOT: b"x\t\n", TEAM: "£Z\n".encode(), SIBLING: b"b"},
        [row(".", ROOT, 3, 3, "loaded"), row("team", TEAM, 4, 1, "loaded", True),
         row(NAME, None, None, 0, "absent")],
        [row(".", ROOT, 3, 3, "loaded"), row("team", TEAM, 4, 1, "loaded", True),
         row(NAME, None, None, 0, "absent")],
        [change(".", visible=True), change("team")],
    ),
    "exact-exhaustion": (
        4,
        {ROOT: b"root", TEAM: b"", LEAF: b"LAST"},
        {ROOT: b"root", TEAM: b"", LEAF: b"LAST"},
        [row(".", ROOT, 4, 4, "loaded"), row("team", TEAM, 0, 0, "budget_exhausted"),
         row(NAME, LEAF, 4, 0, "budget_exhausted")],
        [row(".", ROOT, 4, 4, "loaded"), row("team", TEAM, 0, 0, "budget_exhausted"),
         row(NAME, LEAF, 4, 0, "budget_exhausted")],
        [],
    ),
}


def create_case(repo, scenario, env):
    git = ["git", "-C", repo]
    run([*git, "init", "-q", "-b", "baseline"], env)
    known_paths = set()
    for variant, files in [("baseline", scenario[1]), ("candidate", scenario[2])]:
        if variant == "candidate":
            run([*git, "switch", "-q", "-c", variant], env)
        # Persist the explicit requested CWD even when no instruction is selected.
        entries = {"team/leaf/fixture-anchor.txt": b"sandbox fixture", **files}
        for stale in known_paths - entries.keys():
            (repo / stale).unlink()
        for name, data in entries.items():
            path = repo / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        known_paths = set(entries)
        run([*git, "add", "--all"], env)
        run([*git, "commit", "-q", "--allow-empty", "-m", variant], env)
    # A change in the working tree is deliberately not in either ref.
    (repo / ROOT).write_bytes(CANARY + b"-dirty")


def verify_git(raw, git, ref, rows, env, label):
    listed = run([*git, "ls-tree", "-r", "-l", "-z", ref], env)
    index = {}
    for item in listed.split(b"\0"):
        if item:
            header, name = item.split(b"\t", 1)
            mode, kind, _object_id, size = header.split()
            index[name.decode()] = (mode, kind, int(size))
    for selected in rows:
        path = selected["path"]
        if path:
            verify(index[path], (b"100644", b"blob", selected["size_bytes"]), label + "/git-tree")
            content = run([*git, "show", f"{ref}:{path}"], env)
            verify(content, raw[path], label + "/git-blob")


def compare_reference(reference, repo, ref, budget, expected, env, label):
    # Materialize exactly one authored commit in our disposable fixture.
    # The original/reference receives the same committed bytes as the candidate.
    run(["git", "-C", repo, "restore", "--source", ref, "--staged", "--worktree", "--", "."], env)
    buf = run([sys.executable, "-I", reference, "--cwd", repo / NAME,
               "--budget", str(budget), "--no-config", "--json"], env, allowed=(0, 1))
    result = json.loads(buf)
    # Its JSON also includes dropped text; discard it and report only comparable metadata.
    measured = []
    for item in result["docs"]:
        status = item["status"]
        if status == "dropped":
            ours = "budget_exhausted"
        elif status == "skipped-empty" or (status == "truncated" and item["loaded_bytes"] == 0):
            ours = "blank"
        else:
            ours = "loaded"
        measured.append((
            str(Path(item["path"]).relative_to(repo)), item["size"], item["loaded_bytes"],
            ours, status == "truncated",
        ))
    wanted = [(item["path"], item["size_bytes"], item["loaded_bytes"],
               item["state"], item["truncated"]) for item in expected if item["path"] is not None]
    verify(measured, wanted, label + "/reference-rows")
    verify(result["total"], sum(item["loaded_bytes"] for item in expected), label + "/reference-total")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, help="already built RuleDiff binary")
    parser.add_argument("--reference", type=Path,
                        help="optional previously reviewed agents-md-budget 0.1.0 script")
    opts = parser.parse_args()
    binary = opts.binary.resolve(strict=True)
    reference = opts.reference.resolve(strict=True) if opts.reference else None
    if reference:
        verify(hashlib.sha256(reference.read_bytes()).hexdigest(), REFERENCE_SHA256, "reference-digest")
    notes = []
    lane_count = 0
    with tempfile.TemporaryDirectory(prefix="agent-docs-baseline-") as scratch:
        root = Path(scratch).resolve()
        home = root / "home"
        home.mkdir()
        env = {
            "HOME": str(home), "USERPROFILE": str(home), "XDG_CONFIG_HOME": str(home),
            "CODEX_HOME": str(home / "codex"), "PATH": os.defpath,
            "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull,
            "GIT_TERMINAL_PROMPT": "0", "GIT_ATTR_NOSYSTEM": "1",
            "GIT_AUTHOR_NAME": "Synthetic Fixture", "GIT_AUTHOR_EMAIL": "synthetic@example.invalid",
            "GIT_COMMITTER_NAME": "Synthetic Fixture", "GIT_COMMITTER_EMAIL": "synthetic@example.invalid",
            "LC_ALL": "C",
        }
        for label, scenario in SCENARIOS.items():
            budget, base, candidate, base_rows, candidate_rows, changes = scenario
            fixture = root / label
            fixture.mkdir()
            create_case(fixture, scenario, env)
            git = ["git", "-C", fixture]
            for ref, raw, rows in [(BASE, base, base_rows), (CANDIDATE, candidate, candidate_rows)]:
                verify_git(raw, git, ref, rows, env, label)
            argv = [binary, "compare", "--repo", fixture, "--base", BASE,
                    "--candidate", CANDIDATE, "--directory", NAME, "--budget", str(budget)]
            argv.extend(["--format", "json"])
            before = run([*git, "status", "--porcelain=v1"], env)
            buf = run(argv, env)
            verify(run([*git, "status", "--porcelain=v1"], env), before, label + "/checkout-untouched")
            if CANARY in buf or str(fixture).encode() in buf:
                raise RuntimeError("non-redacted product report in fixture")
            result = json.loads(buf)
            verify(result["schema_version"], 1, label + "/schema")
            verify(result["directory"], NAME, label + "/directory")
            verify(result["budget_bytes"], budget, label + "/budget")
            verify(result["complete"], True, label + "/complete")
            verify(result["changes"], changes, label + "/changes")
            for arm, ref, rows in [("base", BASE, base_rows), ("candidate", CANDIDATE, candidate_rows)]:
                used = sum(r["loaded_bytes"] for r in rows)
                verify(result[arm], {"rows": rows, "used_bytes": used,
                                     "remaining_bytes": budget - used, "complete": True}, label + "/" + arm)
                if reference:
                    compare_reference(reference, fixture, ref, budget, rows, env, label + "/" + arm)
                    lane_count += 1
            notes.append({"fixture": label, "budget_bytes": budget, "change_rows": len(changes),
                          "base_used": result["base"]["used_bytes"],
                          "candidate_used": result["candidate"]["used_bytes"]})
    print(json.dumps({
        "method": "hand-computed fixture expectations plus Git tree/byte checks",
        "fixture_pairs_passed": len(notes), "snapshot_arms_verified": len(notes) * 2,
        "reference_arms_verified": lane_count, "results": notes,
    }, indent=2))


if __name__ == "__main__":
    main()
