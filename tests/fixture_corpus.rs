//! Public CLI calibration on two commits of a test-owned synthetic repository.
#![cfg(unix)]

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_rulediff");
const RECIPE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/build.sh");
const BASE: &str = "refs/heads/baseline";
const CANDIDATE: &str = "refs/heads/candidate";
const EDITOR: &str = "services/editor/src/component";
static SERIAL: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    temporary: PathBuf,
    setup: PathBuf,
    repo: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let system_tmp = std::env::temp_dir().canonicalize().unwrap();
        let temporary = loop {
            let next = system_tmp.join(format!(
                "rulediff-test-{}-{}",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&next) {
                Ok(()) => break next,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("fixture directory: {e}"),
            }
        };
        let setup = temporary.join("synthetic calibration with spaces");
        let fixture = Self {
            repo: setup.join("repo"),
            setup,
            temporary,
        };
        let built = Command::new("sh")
            .arg(RECIPE)
            .arg(&fixture.setup)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "generate fixture: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        fixture
    }

    fn command(
        &self,
        base: &str,
        candidate: &str,
        directory: &str,
        budget: Option<usize>,
        format: &str,
    ) -> Command {
        let mut cli = Command::new(BIN);
        cli.arg("compare")
            .arg("--repo")
            .arg(&self.repo)
            .args([
                "--base",
                base,
                "--candidate",
                candidate,
                "--directory",
                directory,
                "--format",
                format,
            ])
            .current_dir(&self.temporary)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", self.setup.join("synthetic-home"))
            .env("LC_ALL", "C");
        if let Some(amount) = budget {
            cli.args(["--budget", &amount.to_string()]);
        }
        cli
    }

    fn json(&self, directory: &str, budget: Option<usize>) -> Value {
        let output = self
            .command(BASE, CANDIDATE, directory, budget, "json")
            .output()
            .unwrap();
        as_json(output)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.temporary);
    }
}

fn as_json(output: Output) -> Value {
    assert!(
        output.status.success(),
        "CLI exit {:?}: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    let decoded: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(decoded["schema_version"], 1);
    decoded
}

fn named<'a>(items: &'a Value, directory: &str) -> Option<&'a Value> {
    items
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["directory"] == directory)
}

fn row<'a>(report: &'a Value, side: &str, directory: &str) -> &'a Value {
    named(&report[side]["rows"], directory)
        .unwrap_or_else(|| panic!("missing row: {side}/{directory}"))
}

fn change<'a>(report: &'a Value, directory: &str) -> &'a Value {
    named(&report["changes"], directory).unwrap_or_else(|| panic!("missing change: {directory}"))
}

#[test]
fn checkout_root_then_each_ancestor_then_target_are_examined_in_order() {
    let f = Fixture::new();
    let report = f.json(EDITOR, None);
    let actual: Vec<_> = report["base"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["directory"].as_str().unwrap())
        .collect();
    assert_eq!(
        actual,
        [
            ".",
            "services",
            "services/editor",
            "services/editor/src",
            EDITOR
        ]
    );
    assert_eq!(report["complete"], true);
}

#[test]
fn root_change_with_identical_source_size_is_detected_without_printing_fragments() {
    let f = Fixture::new();
    let report = f.json(".", None);
    assert_eq!(row(&report, "base", ".")["size_bytes"], 5);
    assert_eq!(row(&report, "candidate", ".")["size_bytes"], 5);
    assert_eq!(change(&report, ".")["raw_content_changed"], true);
    assert_eq!(change(&report, ".")["visible_prefix_changed"], true);
    assert_eq!(change(&report, ".")["selection_changed"], false);
}

#[test]
fn sibling_instructions_do_not_participate_in_editor_chain() {
    let f = Fixture::new();
    let report = f.json(EDITOR, None);
    assert!(named(&report["base"]["rows"], "services/viewer").is_none());
    assert!(named(&report["changes"], "services/viewer").is_none());
    let own_view = f.json("services/viewer", None);
    assert_eq!(
        change(&own_view, "services/viewer")["raw_content_changed"],
        true
    );
}

#[test]
fn ordinary_edit_is_masked_when_the_existing_override_stays_the_same() {
    let f = Fixture::new();
    let report = f.json(EDITOR, None);
    for side in ["base", "candidate"] {
        let services = row(&report, side, "services");
        assert_eq!(services["path"], "services/AGENTS.override.md");
        assert_eq!(services["regular_present"], true);
        assert_eq!(services["override_present"], true);
        assert_eq!(services["size_bytes"], 7);
    }
    if let Some(edited) = named(&report["changes"], "services") {
        assert_eq!(edited["raw_content_changed"], false);
        assert_eq!(edited["visible_prefix_changed"], false);
    }
}

#[test]
fn full_budget_reveals_nested_selected_change_after_same_prefix() {
    let f = Fixture::new();
    let report = f.json(EDITOR, None);
    assert_eq!(row(&report, "base", "services/editor")["loaded_bytes"], 15);
    assert_eq!(
        change(&report, "services/editor")["raw_content_changed"],
        true
    );
    assert_eq!(
        change(&report, "services/editor")["visible_prefix_changed"],
        true
    );
}

#[test]
fn empty_override_is_selected_and_never_loads_nonempty_ordinary_neighbor() {
    let f = Fixture::new();
    let report = f.json(EDITOR, None);
    let base = row(&report, "base", "services/editor/src");
    assert_eq!(base["path"], "services/editor/src/AGENTS.override.md");
    assert_eq!(base["regular_present"], true);
    assert_eq!(base["state"], "blank");
    assert_eq!(base["size_bytes"], 0);
    assert_eq!(base["loaded_bytes"], 0);
}

#[test]
fn blank_override_raw_edit_is_not_reported_as_visible_change() {
    let f = Fixture::new();
    let report = f.json(EDITOR, None);
    let candidate = row(&report, "candidate", "services/editor/src");
    assert_eq!(candidate["state"], "blank");
    assert_eq!(candidate["size_bytes"], 3);
    assert_eq!(candidate["loaded_bytes"], 0);
    let edited = change(&report, "services/editor/src");
    assert_eq!(edited["raw_content_changed"], true);
    assert_eq!(edited["visible_prefix_changed"], false);
    assert_eq!(edited["state_changed"], false);
}

#[test]
fn blank_only_layer_does_not_deduct_budget_from_next_nonblank_layer() {
    let f = Fixture::new();
    let report = f.json(EDITOR, Some(30));
    for side in ["base", "candidate"] {
        assert_eq!(row(&report, side, "services/editor/src")["loaded_bytes"], 0);
        assert_eq!(row(&report, side, EDITOR)["loaded_bytes"], 3);
        assert_eq!(row(&report, side, EDITOR)["truncated"], true);
        assert_eq!(report[side]["used_bytes"], 30);
    }
}

#[test]
fn truncated_identical_prefix_can_hide_real_selected_suffix_change() {
    let f = Fixture::new();
    let report = f.json(EDITOR, Some(18));
    assert_eq!(report["budget_bytes"], 18);
    assert_eq!(report["base"]["used_bytes"], 18);
    assert_eq!(report["base"]["remaining_bytes"], 0);
    let file = row(&report, "base", "services/editor");
    assert_eq!(file["loaded_bytes"], 6);
    assert_eq!(file["truncated"], true);
    let comparison = change(&report, "services/editor");
    assert_eq!(comparison["raw_content_changed"], true);
    assert_eq!(comparison["visible_prefix_changed"], false);
    assert_eq!(row(&report, "base", EDITOR)["state"], "budget_exhausted");
}

#[test]
fn exact_budget_boundary_keeps_whole_file_and_marks_only_later_layers_exhausted() {
    let f = Fixture::new();
    let report = f.json(EDITOR, Some(27));
    let file = row(&report, "base", "services/editor");
    assert_eq!(file["size_bytes"], 15);
    assert_eq!(file["loaded_bytes"], 15);
    assert_eq!(file["truncated"], false);
    assert_eq!(
        row(&report, "base", "services/editor/src")["state"],
        "budget_exhausted"
    );
    assert_eq!(report["base"]["remaining_bytes"], 0);
}

#[test]
fn default_limit_is_32768_raw_bytes_including_paths_preceding_large_file() {
    let f = Fixture::new();
    let report = f.json("services/large/deep", None);
    assert_eq!(report["budget_bytes"], 32768);
    let large = row(&report, "base", "services/large");
    assert_eq!(large["size_bytes"], 32780);
    assert_eq!(large["loaded_bytes"], 32756);
    assert_eq!(large["truncated"], true);
    assert_eq!(
        row(&report, "base", "services/large/deep")["state"],
        "budget_exhausted"
    );
}

#[test]
fn utf8_partial_prefix_charges_one_raw_byte_not_unicode_scalar_length() {
    let f = Fixture::new();
    let report = f.json("services/unicode", Some(13));
    for side in ["base", "candidate"] {
        let doc = row(&report, side, "services/unicode");
        assert_eq!(doc["size_bytes"], 6);
        assert_eq!(doc["loaded_bytes"], 1);
        assert_eq!(doc["truncated"], true);
        assert_eq!(doc["state"], "loaded");
    }
    assert_eq!(
        change(&report, "services/unicode")["raw_content_changed"],
        true
    );
    assert_eq!(
        change(&report, "services/unicode")["visible_prefix_changed"],
        false
    );
}

#[test]
fn budget_truncation_can_leave_a_blank_prefix_without_consuming_its_raw_bytes() {
    let f = Fixture::new();
    let report = f.json("services/whitespace/deep", Some(15));
    for side in ["base", "candidate"] {
        let blank = row(&report, side, "services/whitespace");
        assert_eq!(blank["state"], "blank");
        assert_eq!(blank["truncated"], true);
        assert_eq!(blank["loaded_bytes"], 0);
        assert_eq!(
            row(&report, side, "services/whitespace/deep")["loaded_bytes"],
            3
        );
        assert_eq!(report[side]["remaining_bytes"], 0);
    }
}

#[test]
fn missing_file_and_zero_byte_selection_are_distinct_observed_states() {
    let f = Fixture::new();
    let report = f.json("services/absent", None);
    assert_eq!(row(&report, "base", "services/absent")["state"], "absent");
    assert!(row(&report, "base", "services/absent")["path"].is_null());
    assert_eq!(
        row(&report, "candidate", "services/absent")["state"],
        "blank"
    );
    assert_eq!(
        change(&report, "services/absent")["selection_changed"],
        true
    );
    assert_eq!(
        change(&report, "services/absent")["visible_prefix_changed"],
        false
    );
}

#[test]
fn deleted_selected_rule_is_absent_and_no_longer_contributes_visible_text() {
    let f = Fixture::new();
    let report = f.json("services/remove", None);
    assert_eq!(row(&report, "base", "services/remove")["state"], "loaded");
    assert_eq!(
        row(&report, "candidate", "services/remove")["state"],
        "absent"
    );
    assert_eq!(
        change(&report, "services/remove")["visible_prefix_changed"],
        true
    );
}

#[test]
fn switching_filename_to_override_reports_selection_drift_even_with_identical_data() {
    let f = Fixture::new();
    let report = f.json("services/switch", None);
    assert_eq!(
        row(&report, "base", "services/switch")["path"],
        "services/switch/AGENTS.md"
    );
    assert_eq!(
        row(&report, "candidate", "services/switch")["path"],
        "services/switch/AGENTS.override.md"
    );
    let moved = change(&report, "services/switch");
    assert_eq!(moved["selection_changed"], true);
    assert_eq!(moved["raw_content_changed"], false);
    assert_eq!(moved["visible_prefix_changed"], false);
}

#[test]
fn symlink_override_is_not_followed_or_treated_as_proven_absence() {
    let f = Fixture::new();
    let report = f.json("services/link", None);
    assert_eq!(
        row(&report, "base", "services/link")["state"],
        "unsupported"
    );
    assert_eq!(
        row(&report, "candidate", "services/link")["state"],
        "loaded"
    );
    assert_eq!(report["complete"], false);
    assert!(change(&report, "services/link")["visible_prefix_changed"].is_null());
}

#[test]
fn directory_named_as_an_override_is_not_a_supported_rule_file() {
    let f = Fixture::new();
    let report = f.json("services/tree", None);
    assert_eq!(
        row(&report, "base", "services/tree")["path"],
        "services/tree/AGENTS.md"
    );
    assert_eq!(row(&report, "base", "services/tree")["state"], "loaded");
    assert_eq!(report["complete"], true);
}

#[test]
fn explicitly_selecting_a_non_directory_is_an_incomplete_snapshot() {
    let f = Fixture::new();
    let path = "services/editor/AGENTS.md";
    let report = f.json(path, None);
    assert_eq!(row(&report, "base", path)["state"], "unsupported");
    assert_eq!(report["complete"], false);
}

#[test]
fn explicit_snapshot_refs_and_matching_head_resolve_to_same_projection() {
    let f = Fixture::new();
    let branch = f.json(EDITOR, Some(18));
    let head = as_json(
        f.command(BASE, "HEAD", EDITOR, Some(18), "json")
            .output()
            .unwrap(),
    );
    assert_eq!(head, branch);
}

#[test]
fn committed_snapshots_do_not_follow_uncommitted_checkout_rules() {
    let f = Fixture::new();
    let before = f.json(EDITOR, None);
    fs::write(f.repo.join("AGENTS.md"), b"SYNTHETIC_UNCOMMITTED_CANARY\n").unwrap();
    fs::remove_file(f.repo.join("services/editor/src/AGENTS.override.md")).unwrap();
    assert_eq!(f.json(EDITOR, None), before);
}

#[test]
fn foreign_synthetic_runtime_and_home_are_not_part_of_report() {
    let f = Fixture::new();
    let private = f.setup.join("synthetic-home/fake-codex-home");
    fs::create_dir(&private).unwrap();
    fs::write(
        private.join("AGENTS.override.md"),
        b"SYNTHETIC_HOME_CANARY\n",
    )
    .unwrap();
    fs::write(private.join("config.toml"), b"project_doc_max_bytes = 1\n").unwrap();
    let measured = as_json(
        f.command(BASE, CANDIDATE, EDITOR, None, "json")
            .env("CODEX_HOME", private)
            .output()
            .unwrap(),
    );
    assert_eq!(measured, f.json(EDITOR, None));
    assert_eq!(measured["budget_bytes"], 32768);
}

#[test]
fn no_report_format_contains_any_rule_body_or_selected_commit_identifier() {
    let f = Fixture::new();
    let ref_file = fs::read_to_string(f.repo.join(".git/refs/heads/baseline")).unwrap();
    for format in ["text", "json", "html"] {
        let out = f
            .command(BASE, CANDIDATE, "services/canary", None, format)
            .output()
            .unwrap();
        assert!(out.status.success());
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.contains("AGENTS.md"));
        assert!(!text.contains("SYNTHETIC_RULEDIFF_TEXT_CANARY"));
        assert!(!text.contains("SYNTHETIC_RULEDIFF_NEW_TEXT_CANARY"));
        assert!(!text.contains(ref_file.trim()));
        assert!(!text.contains(f.repo.to_str().unwrap()));
    }
}

#[test]
fn git_refs_index_config_and_fixture_files_are_not_modified_by_comparison() {
    let f = Fixture::new();
    let paths = [
        ".git/HEAD",
        ".git/index",
        ".git/config",
        ".git/refs/heads/baseline",
        ".git/refs/heads/candidate",
        "AGENTS.md",
        "services/editor/AGENTS.md",
        "services/editor/src/AGENTS.override.md",
    ];
    let collect = |repo: &Path| {
        paths
            .iter()
            .map(|path| {
                let path = repo.join(path);
                let stat = fs::metadata(&path).unwrap();
                (
                    fs::read(path).unwrap(),
                    stat.modified().unwrap(),
                    stat.permissions(),
                )
            })
            .collect::<Vec<_>>()
    };
    let before = collect(&f.repo);
    for format in ["text", "json", "html"] {
        let result = f
            .command(BASE, CANDIDATE, EDITOR, Some(18), format)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    assert_eq!(collect(&f.repo), before);
}

#[test]
fn opt_in_budget_gate_returns_one_without_mutating_json_for_real_cut() {
    let f = Fixture::new();
    let default = f
        .command(BASE, CANDIDATE, EDITOR, Some(18), "json")
        .output()
        .unwrap();
    let gated = f
        .command(BASE, CANDIDATE, EDITOR, Some(18), "json")
        .arg("--check-budget")
        .output()
        .unwrap();
    assert!(default.status.success());
    assert_eq!(Some(1), gated.status.code());
    assert_eq!(default.stdout, gated.stdout);
    assert_eq!(
        b"rulediff: candidate budget clipped or skipped bytes in 3 selected file(s)\n",
        gated.stderr.as_slice()
    );
}

#[test]
fn budget_gate_exact_fit_has_no_failure_or_warnings() {
    let f = Fixture::new();
    let gated = f
        .command(BASE, CANDIDATE, ".", Some(5), "json")
        .arg("--check-budget")
        .output()
        .unwrap();
    let report = as_json(gated);
    assert_eq!(report["candidate"]["remaining_bytes"], 0);
}

#[test]
fn skipped_zero_byte_blob_is_not_byte_loss() {
    let f = Fixture::new();
    let result = f
        .command(BASE, CANDIDATE, "services/absent", Some(12), "json")
        .arg("--check-budget")
        .output()
        .unwrap();
    let report = as_json(result);
    assert_eq!(
        row(&report, "candidate", "services/absent")["state"],
        "budget_exhausted"
    );
    assert_eq!(
        row(&report, "candidate", "services/absent")["size_bytes"],
        0
    );
}

#[test]
fn budget_gate_flags_cut_even_when_its_kept_prefix_was_whitespace_only() {
    let f = Fixture::new();
    let result = f
        .command(BASE, CANDIDATE, "services/whitespace", Some(15), "json")
        .arg("--check-budget")
        .output()
        .unwrap();
    assert_eq!(Some(1), result.status.code());
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    let selected = row(&report, "candidate", "services/whitespace");
    assert_eq!(selected["state"], "blank");
    assert_eq!(selected["truncated"], true);
    assert_eq!(selected["loaded_bytes"], 0);
}

#[test]
fn gate_uses_candidate_completeness_not_unknown_baseline() {
    let f = Fixture::new();
    let report = as_json(
        f.command(BASE, CANDIDATE, "services/link", None, "json")
            .arg("--check-budget")
            .output()
            .unwrap(),
    );
    assert_eq!(report["base"]["complete"], false);
    assert_eq!(report["candidate"]["complete"], true);
}

#[test]
fn incomplete_candidate_is_not_categorized_as_a_budget_pass() {
    let f = Fixture::new();
    let result = f
        .command(CANDIDATE, BASE, "services/link", None, "json")
        .arg("--check-budget")
        .output()
        .unwrap();
    assert_eq!(Some(3), result.status.code());
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["candidate"]["complete"], false);
    assert_eq!(
        b"rulediff: candidate budget check is inconclusive\n",
        result.stderr.as_slice()
    );
}

#[test]
fn budget_gate_does_not_disclose_payload_under_zero_budget() {
    let f = Fixture::new();
    let result = f
        .command(BASE, CANDIDATE, "services/canary", Some(0), "html")
        .arg("--check-budget")
        .output()
        .unwrap();
    assert_eq!(Some(1), result.status.code());
    let stdout = String::from_utf8(result.stdout).unwrap();
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert!(stdout.contains("</html>"));
    assert!(!stdout.contains("SYNTHETIC_RULEDIFF_NEW_TEXT_CANARY"));
    assert!(!stderr.contains("SYNTHETIC_RULEDIFF_NEW_TEXT_CANARY"));
}

#[test]
fn duplicate_gate_flag_is_an_input_error_before_any_report() {
    let f = Fixture::new();
    let result = f
        .command(BASE, CANDIDATE, EDITOR, None, "json")
        .args(["--check-budget", "--check-budget"])
        .output()
        .unwrap();
    assert_eq!(Some(2), result.status.code());
    assert!(result.stdout.is_empty());
}


#[test]
fn explicit_fallbacks_project_custom_names_without_reading_runtime_config() {
    let f = Fixture::new();
    let dir = "services/custom";
    let default = f.json(dir, Some(50));
    assert!(default.get("fallback_names").is_none());
    assert_eq!(default["candidate"]["rows"][2]["state"], "absent");

    let run = |dir: &str, budget: usize, order: &[&str], format: &str| {
        let mut cli = f.command(BASE, CANDIDATE, dir, Some(budget), format);
        for name in order { cli.args(["--fallback", name]); }
        cli.output().unwrap()
    };
    let order = ["TEAM_GUIDE.md", "STYLE.md"];
    let projected = as_json(run(dir, 50, &order, "json"));
    assert_eq!(projected["fallback_names"], serde_json::json!(order));
    assert_eq!(projected["candidate"]["rows"][2]["path"], "services/custom/TEAM_GUIDE.md");
    assert_eq!(projected["candidate"]["rows"][2]["loaded_bytes"], 9);
    assert_eq!(named(&projected["changes"], dir).unwrap()["visible_prefix_changed"], true);

    let reverse = as_json(run(dir, 50, &["STYLE.md", "TEAM_GUIDE.md"], "json"));
    assert_eq!(reverse["candidate"]["rows"][2]["path"], "services/custom/STYLE.md");
    assert!(named(&reverse["changes"], dir).is_none());
    let clipped = as_json(run(dir, 16, &order, "json"));
    assert_eq!(clipped["candidate"]["rows"][2]["loaded_bytes"], 4);
    assert_eq!(clipped["candidate"]["rows"][2]["truncated"], true);
    assert_eq!(named(&clipped["changes"], dir).unwrap()["visible_prefix_changed"], false);

    let deep = as_json(run("services/custom/deep", 50, &order, "json"));
    assert_eq!(deep["candidate"]["rows"][3]["path"], "services/custom/deep/AGENTS.md");
    assert!(named(&deep["changes"], "services/custom/deep").is_none());

    let blank = as_json(run("services/custom/blank", 50, &order, "json"));
    assert_eq!(blank["candidate"]["rows"][3]["path"], "services/custom/blank/TEAM_GUIDE.md");
    assert_eq!(blank["candidate"]["rows"][3]["state"], "blank");
    let linked = as_json(run("services/custom/linked", 50, &order, "json"));
    assert_eq!(linked["candidate"]["rows"][3]["path"], "services/custom/linked/TEAM_GUIDE.md");
    assert_eq!(linked["candidate"]["rows"][3]["state"], "unsupported");
    assert_eq!(linked["complete"], false);

    for (scope, budget, expected) in [(dir, 16, 1), (dir, 50, 0), ("services/custom/linked", 50, 3)] {
        let output = f.command(BASE, CANDIDATE, scope, Some(budget), "json")
            .args(["--fallback", "TEAM_GUIDE.md", "--fallback", "STYLE.md", "--check-budget"])
            .output().unwrap();
        assert_eq!(output.status.code(), Some(expected));
        assert!(!output.stdout.is_empty());
    }

    for format in ["json", "text", "html"] {
        let output = run(dir, 50, &order, format);
        assert!(output.status.success());
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(stdout.contains("TEAM_GUIDE.md"));
        assert!(stdout.contains("STYLE.md"));
        assert!(!stdout.contains("TEAM1234") && !stdout.contains("TEAM5678"));
    }
}

#[test]
fn explicit_fallbacks_reject_unsafe_names_and_duplicates_before_report() {
    let f = Fixture::new();
    for args in [
        vec!["../TEAM.md"], vec!["sub/TEAM.md"], vec!["C:TEAM.md"],
        vec![".hidden.md"], vec!["AGENTS.md"], vec!["agents.md"],
        vec!["AGENTS.override.md"], vec!["CON.md"], vec!["notes.txt"],
        vec![r"sub\TEAM.md"], vec!["TEAM.md", "team.md"],
        vec!["A.md","B.md","C.md","D.md","E.md","F.md","G.md","H.md","I.md"],
    ] {
        let mut cli = f.command(BASE, CANDIDATE, ".", None, "json");
        for name in args { cli.args(["--fallback", name]); }
        let output = cli.output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
    }
}
