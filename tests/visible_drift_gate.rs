//! Exercise the public gate against disposable, synthetic committed rule files.
#![cfg(unix)]

use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_rulediff");
const RECIPE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/build.sh");
const BASE: &str = "refs/heads/baseline";
const CANDIDATE: &str = "refs/heads/candidate";
const HIDDEN: &str = "refs/heads/hidden";
const BLANK: &str = "refs/heads/blank";
const EDITOR: &str = "services/editor/src/component";
const GATE: &str = "--check-visible-drift";
static SERIAL: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    temporary: PathBuf,
    setup: PathBuf,
    repo: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let parent = std::env::temp_dir().canonicalize().unwrap();
        let temporary = loop {
            let next = parent.join(format!(
                "rulediff-visible-drift-{}-{}",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&next) {
                Ok(()) => break next,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("fixture directory: {e}"),
            }
        };
        let setup = temporary.join("synthetic case with spaces");
        let fixture = Self { repo: setup.join("repo"), setup, temporary };
        let built = Command::new("sh").arg(RECIPE).arg(&fixture.setup).output().unwrap();
        assert!(built.status.success(), "synthetic fixture construction failed");

        // Each extra commit changes only the intended synthetic inputs.
        fixture.git(&["checkout", "-q", "-b", "hidden", BASE]);
        fs::write(fixture.repo.join("services/AGENTS.md"), "PRIVATE_CANARY_MASKED_EDIT\n").unwrap();
        fs::write(fixture.repo.join("services/editor/AGENTS.md"), "first\nPRIVATE_CANARY_SUFFIX\n").unwrap();
        fixture.git(&["add", "--all"]);
        fixture.git(&["commit", "-q", "-m", "Hidden changes only"]);

        fixture.git(&["checkout", "-q", "-b", "blank", BASE]);
        fs::write(fixture.repo.join("services/editor/src/AGENTS.override.md"), " \t\n").unwrap();
        fixture.git(&["add", "--all"]);
        fixture.git(&["commit", "-q", "-m", "Blank override only"]);
        fixture
    }

    fn git(&self, args: &[&str]) {
        let result = Command::new("git")
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", self.setup.join("synthetic-home"))
            .env("LC_ALL", "C")
            .env("TZ", "UTC")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "Synthetic Fixture")
            .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
            .env("GIT_COMMITTER_NAME", "Synthetic Fixture")
            .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
            .env("GIT_AUTHOR_DATE", "2001-01-01T00:00:00Z")
            .env("GIT_COMMITTER_DATE", "2001-01-01T00:00:00Z")
            .arg("-c").arg("gc.auto=0")
            .arg("-c").arg("core.autocrlf=false")
            .arg("-c").arg(format!("core.hooksPath={}", self.setup.join("empty-template").display()))
            .arg("-C").arg(&self.repo)
            .args(args).output().unwrap();
        assert!(result.status.success(), "synthetic Git setup failed");
    }

    fn run(&self, base: &str, candidate: &str, scope: &str, budget: usize, format: &str, flags: &[&str]) -> Output {
        Command::new(BIN)
            .arg("compare").arg("--repo").arg(&self.repo)
            .args(["--base", base, "--candidate", candidate, "--directory", scope, "--format", format])
            .arg("--budget").arg(budget.to_string())
            .args(flags)
            .current_dir(&self.temporary)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", self.setup.join("synthetic-home"))
            .env("LC_ALL", "C")
            .output().unwrap()
    }

    fn expect(&self, base: &str, candidate: &str, scope: &str, budget: usize, format: &str, expected: i32) -> Output {
        let plain = self.run(base, candidate, scope, budget, format, &[]);
        let gated = self.run(base, candidate, scope, budget, format, &[GATE]);
        assert_eq!(plain.status.code(), Some(0));
        assert!(plain.stderr.is_empty());
        assert_eq!(gated.status.code(), Some(expected));
        assert_eq!(gated.stdout, plain.stdout);
        match expected {
            0 => assert!(gated.stderr.is_empty()),
            1 => assert!(String::from_utf8_lossy(&gated.stderr).contains("visible projected instructions changed")),
            3 => assert_eq!(gated.stderr.as_slice(), b"rulediff: visible drift check is inconclusive\n"),
            _ => panic!("unexpected expected status"),
        }
        for bytes in [&gated.stdout, &gated.stderr] {
            let text = String::from_utf8_lossy(bytes);
            assert!(!text.contains("PRIVATE_CANARY"));
            assert!(!text.contains("SYNTHETIC_RULEDIFF_TEXT_CANARY"));
            assert!(!text.contains("SYNTHETIC_RULEDIFF_NEW_TEXT_CANARY"));
        }
        gated
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.temporary);
    }
}

#[test]
fn changed_root_fails_even_when_candidate_budget_fits_and_output_bytes_are_unchanged() {
    let f = Fixture::new();
    for format in ["json", "html", "text"] {
        f.expect(BASE, CANDIDATE, ".", 32_768, format, 1);
    }
    assert_eq!(f.run(BASE, CANDIDATE, ".", 32_768, "json", &["--check-budget"]).status.code(), Some(0));
    f.expect(BASE, CANDIDATE, "services/canary", 32_768, "json", 1);
}

#[test]
fn masked_and_clipped_edits_are_not_visible_drift_but_full_suffix_is() {
    let f = Fixture::new();
    f.expect(BASE, HIDDEN, "services", 32_768, "json", 0);
    let gated = f.expect(BASE, HIDDEN, EDITOR, 18, "json", 0);
    let report: Value = serde_json::from_slice(&gated.stdout).unwrap();
    assert!(report["changes"].as_array().unwrap().iter().any(|change|
        change["directory"] == "services/editor"
        && change["raw_content_changed"] == true
        && change["visible_prefix_changed"] == false));
    f.expect(BASE, HIDDEN, EDITOR, 32_768, "json", 1);
    assert_eq!(f.run(BASE, HIDDEN, EDITOR, 18, "json", &["--check-budget"]).status.code(), Some(1));
}

#[test]
fn blank_override_same_commit_and_zero_budget_remain_no_visible_drift() {
    let f = Fixture::new();
    let gated = f.expect(BASE, BLANK, EDITOR, 32_768, "json", 0);
    let report: Value = serde_json::from_slice(&gated.stdout).unwrap();
    assert!(report["changes"].as_array().unwrap().iter().any(|change|
        change["directory"] == "services/editor/src"
        && change["raw_content_changed"] == true
        && change["visible_prefix_changed"] == false));
    f.expect(BASE, BASE, EDITOR, 32_768, "json", 0);
    f.expect(BASE, CANDIDATE, EDITOR, 0, "json", 0);
}

#[test]
fn unsupported_scope_is_inconclusive_in_both_directions_even_with_known_root_change() {
    let f = Fixture::new();
    f.expect(BASE, CANDIDATE, "services/link", 32_768, "json", 3);
    f.expect(CANDIDATE, BASE, "services/link", 32_768, "json", 3);
    f.expect(BASE, BASE, "services/link", 32_768, "json", 3);
}

#[test]
fn duplicate_and_conflicting_gates_fail_without_a_report() {
    let f = Fixture::new();
    for flags in [[GATE, GATE], [GATE, "--check-budget"], ["--check-budget", GATE]] {
        let result = f.run(BASE, CANDIDATE, ".", 32_768, "json", &flags);
        assert_eq!(result.status.code(), Some(2));
        assert!(result.stdout.is_empty());
        assert_eq!(result.stderr.as_slice(), b"rulediff: invalid arguments; use --help\n");
    }
}

#[test]
fn visible_drift_gate_honors_explicit_fallbacks_and_their_budget() {
    let f = Fixture::new();
    f.git(&["checkout", "-q", "-b", "custom-only", BASE]);
    fs::write(f.repo.join("services/custom/TEAM_GUIDE.md"), "TEAM5678\n").unwrap();
    f.git(&["add", "--all"]);
    f.git(&["commit", "-q", "-m", "Custom-only visible change"]);
    let custom = "refs/heads/custom-only";
    for (budget, expected) in [(50, 1), (16, 0)] {
        let plain = f.run(BASE, custom, "services/custom", budget, "json", &["--fallback", "TEAM_GUIDE.md"]);
        let gated = f.run(BASE, custom, "services/custom", budget, "json", &["--fallback", "TEAM_GUIDE.md", GATE]);
        assert_eq!(plain.status.code(), Some(0));
        assert_eq!(gated.status.code(), Some(expected));
        assert_eq!(plain.stdout, gated.stdout);
        let report: Value = serde_json::from_slice(&gated.stdout).unwrap();
        assert_eq!(report["fallback_names"], serde_json::json!(["TEAM_GUIDE.md"]));
    }
    f.expect(BASE, custom, "services/custom", 50, "json", 0);
}
