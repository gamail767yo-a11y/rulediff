use rulediff::model::{Directory, Doc, Report, State};
use rulediff::projection::{compare, directory_chain, project, Projected};
use std::{cell::RefCell, collections::BTreeMap, convert::Infallible};

fn read<'a>(files: &'a [(&'a str, &'a [u8])], path: &str, limit: usize) -> Doc {
    files
        .iter()
        .find(|(k, _)| *k == path)
        .map_or(Doc::Missing, |(_, bytes)| {
            Doc::Regular {
                // An internal synthetic identity for these tests, never exported.
                object_id: format!("{bytes:?}"),
                size_bytes: bytes.len(),
                prefix: bytes[..limit.min(bytes.len())].to_vec(),
            }
        })
}

fn scan(dir: &str, budget: usize, files: &[(&str, &[u8])]) -> Projected {
    project(
        &directory_chain(dir).unwrap(),
        budget,
        |_| Ok::<_, Infallible>(Directory::Tree),
        |path, limit| Ok(read(files, path, limit)),
    )
    .unwrap()
}

fn report(dir: &str, budget: usize, a: &[(&str, &[u8])], b: &[(&str, &[u8])]) -> Report {
    compare(
        dir.into(),
        budget,
        scan(dir, budget, a),
        scan(dir, budget, b),
    )
}

#[test]
fn root_only_never_consults_unrequested_directory() {
    assert_eq!(directory_chain(".").unwrap(), vec!["."]);
    let r = report(".", 50, &[("side/AGENTS.md", b"unrelated")], &[]);
    assert!(r.changes.is_empty());
    assert_eq!(r.base.rows[0].state, State::Absent);
}
#[test]
fn nested_path_component_order_is_deterministic() {
    assert_eq!(
        directory_chain("packages/my api/日本").unwrap(),
        vec![".", "packages", "packages/my api", "packages/my api/日本"]
    );
}
#[test]
fn traversal_and_dot_components_are_not_normalized() {
    for invalid in ["../example", "foo/../bar", "./foo", "foo/./bar"] {
        assert!(directory_chain(invalid).is_err());
    }
}
#[test]
fn hidden_components_cannot_be_rule_targets() {
    for invalid in [".git", ".codex/sessions", "sample/.config"] {
        assert!(directory_chain(invalid).is_err());
    }
}
#[test]
fn empty_absolute_or_double_separators_are_not_relative_scope() {
    for invalid in ["", "/sample", "sample//deep", "sample/"] {
        assert!(directory_chain(invalid).is_err());
    }
}
#[test]
fn windows_drive_and_alt_separator_are_not_relative_git_paths() {
    for invalid in [r"C:\example", "C:example", r"code\examples"] {
        assert!(directory_chain(invalid).is_err());
    }
}
#[test]
fn control_and_bidi_layout_chars_are_not_disclosed() {
    for invalid in [
        "\u{202e}other",
        "bad\nfolder",
        "\u{2066}bad",
        "bad\u{2028}line",
    ] {
        let error = directory_chain(invalid).unwrap_err();
        assert_eq!(error, "expected a supported repository-relative directory");
        assert!(!error.contains(invalid));
    }
}
#[test]
fn depth_and_individual_component_are_bounded() {
    assert!(directory_chain(&vec!["ok"; 32].join("/")).is_ok());
    assert!(directory_chain(&vec!["ok"; 33].join("/")).is_err());
    assert!(directory_chain(&"x".repeat(255)).is_ok());
    assert!(directory_chain(&"x".repeat(256)).is_err());
}
#[test]
fn bounded_entire_path_is_counted_in_utf8_bytes() {
    let valid = ["é".repeat(120); 1]
        .into_iter()
        .cycle()
        .take(4)
        .collect::<Vec<_>>()
        .join("/");
    assert!(directory_chain(&valid).is_ok());
    assert!(directory_chain(&format!("{valid}/{}", "é".repeat(32))).is_err());
}
#[test]
fn normal_file_is_loaded_when_override_absent() {
    let r = report(".", 50, &[("AGENTS.md", b"base")], &[]);
    let row = &r.base.rows[0];
    assert_eq!(row.path.as_deref(), Some("AGENTS.md"));
    assert_eq!(row.state, State::Loaded);
    assert!(row.regular_present && !row.override_present);
}
#[test]
fn override_shadows_base_and_does_not_read_shadowed_bytes() {
    let calls = RefCell::new(vec![]);
    let files: &[(&str, &[u8])] = &[("AGENTS.override.md", b"take"), ("AGENTS.md", b"ignored")];
    let base = project(
        &directory_chain(".").unwrap(),
        12,
        |_| Ok::<_, Infallible>(Directory::Tree),
        |path, limit| {
            calls.borrow_mut().push((path.to_string(), limit));
            Ok(read(files, path, limit))
        },
    )
    .unwrap();
    let r = compare(".".into(), 12, base, scan(".", 12, &[]));
    let row = &r.base.rows[0];
    assert_eq!(row.path.as_deref(), Some("AGENTS.override.md"));
    assert!(row.regular_present && row.override_present);
    assert_eq!(r.base.used_bytes, 4);
    assert_eq!(
        calls.into_inner(),
        vec![
            ("AGENTS.override.md".to_string(), 12),
            ("AGENTS.md".to_string(), 0),
        ]
    );
}
#[test]
fn empty_override_selected_but_never_consumes_budget_or_falls_back() {
    let r = report(
        ".",
        50,
        &[
            ("AGENTS.md", b"visible if selected"),
            ("AGENTS.override.md", b""),
        ],
        &[],
    );
    assert_eq!(r.base.rows[0].state, State::Blank);
    assert_eq!(r.base.rows[0].path.as_deref(), Some("AGENTS.override.md"));
    assert_eq!(r.base.rows[0].size_bytes, Some(0));
    assert_eq!(r.base.used_bytes, 0);
}
#[test]
fn unicode_whitespace_blank_and_next_directory_can_spend_all_budget() {
    let r = report(
        "leaf",
        7,
        &[
            ("AGENTS.md", "\u{2003}\t\n".as_bytes()),
            ("leaf/AGENTS.md", b"onlyone"),
        ],
        &[],
    );
    assert_eq!(r.base.rows[0].state, State::Blank);
    assert_eq!(r.base.rows[1].loaded_bytes, 7);
    assert_eq!(r.base.remaining_bytes, 0);
}
#[test]
fn blank_truncated_prefix_does_not_contaminate_remaining_budget() {
    let r = report(
        "leaf",
        5,
        &[("AGENTS.md", b"     later"), ("leaf/AGENTS.md", b"child")],
        &[],
    );
    assert_eq!(r.base.rows[0].state, State::Blank);
    assert!(r.base.rows[0].truncated);
    assert_eq!(r.base.rows[0].loaded_bytes, 0);
    assert_eq!(r.base.rows[1].loaded_bytes, 5);
}
#[test]
fn budget_is_cumulative_and_consumed_root_first() {
    let r = report(
        "a/b",
        9,
        &[
            ("AGENTS.md", b"root"),
            ("a/AGENTS.md", b"abc"),
            ("a/b/AGENTS.md", b"leaf"),
        ],
        &[],
    );
    assert_eq!(
        r.base
            .rows
            .iter()
            .map(|row| row.loaded_bytes)
            .collect::<Vec<_>>(),
        vec![4, 3, 2]
    );
    assert!(r.base.rows[2].truncated);
    assert_eq!(r.base.remaining_bytes, 0);
}
#[test]
fn selected_file_after_empty_budget_is_not_loaded_blank_or_truncated() {
    let r = report(
        "a",
        4,
        &[("AGENTS.md", b"root"), ("a/AGENTS.md", b"later")],
        &[],
    );
    assert_eq!(r.base.rows[0].state, State::Loaded);
    assert!(!r.base.rows[0].truncated);
    assert_eq!(r.base.rows[1].path.as_deref(), Some("a/AGENTS.md"));
    assert_eq!(r.base.rows[1].state, State::BudgetExhausted);
    assert!(!r.base.rows[1].truncated);
}
#[test]
fn budget_zero_keeps_inventory_but_no_visible_drift() {
    let r = report(".", 0, &[("AGENTS.md", b"one")], &[("AGENTS.md", b"two")]);
    assert_eq!(r.base.rows[0].state, State::BudgetExhausted);
    assert_eq!(r.base.used_bytes, 0);
    assert_eq!(r.changes[0].raw_content_changed, Some(true));
    assert_eq!(r.changes[0].visible_prefix_changed, Some(false));
}
#[test]
fn prefix_cut_mid_utf8_codepoint_charges_only_observed_bytes() {
    let r = report(
        ".",
        1,
        &[("AGENTS.md", "雪".as_bytes())],
        &[("AGENTS.md", "好".as_bytes())],
    );
    assert_eq!(r.base.rows[0].loaded_bytes, 1);
    assert!(r.base.rows[0].truncated);
    assert_eq!(r.changes[0].raw_content_changed, Some(true));
    assert_eq!(r.changes[0].visible_prefix_changed, Some(false)); // same replacement char
}
#[test]
fn invalid_utf8_is_not_used_as_an_empty_sentinel() {
    let r = report(".", 1, &[("AGENTS.md", &[0xff])], &[]);
    assert_eq!(r.base.rows[0].state, State::Loaded);
    assert_eq!(r.base.used_bytes, 1);
    assert_eq!(r.changes[0].visible_prefix_changed, Some(true));
}
#[test]
fn actual_loaded_whitespace_is_not_removed_after_blank_check() {
    let r = report(
        ".",
        10,
        &[("AGENTS.md", b"set")],
        &[("AGENTS.md", b"set\n")],
    );
    assert_eq!(r.changes[0].visible_prefix_changed, Some(true));
}
#[test]
fn equal_visible_prefix_shows_tail_only_raw_content_drift() {
    let r = report(
        ".",
        3,
        &[("AGENTS.md", b"abctail-one")],
        &[("AGENTS.md", b"abctail-two")],
    );
    assert_eq!(r.changes[0].raw_content_changed, Some(true));
    assert_eq!(r.changes[0].visible_prefix_changed, Some(false));
}
#[test]
fn unchanged_leaf_becomes_partially_hidden_when_root_grows() {
    let r = report(
        "leaf",
        8,
        &[("AGENTS.md", b"root"), ("leaf/AGENTS.md", b"leaf")],
        &[("AGENTS.md", b"root++"), ("leaf/AGENTS.md", b"leaf")],
    );
    let child = &r.changes[1];
    assert_eq!(child.directory, "leaf");
    assert_eq!(child.raw_content_changed, Some(false));
    assert_eq!(child.visible_prefix_changed, Some(true));
    assert!(r.candidate.rows[1].truncated);
}
#[test]
fn same_bytes_at_different_precedence_source_is_selection_only() {
    let r = report(
        ".",
        32,
        &[("AGENTS.md", b"same")],
        &[("AGENTS.override.md", b"same"), ("AGENTS.md", b"other")],
    );
    assert!(r.changes[0].selection_changed);
    assert!(!r.changes[0].state_changed);
    assert_eq!(r.changes[0].raw_content_changed, Some(false));
    assert_eq!(r.changes[0].visible_prefix_changed, Some(false));
}
#[test]
fn absent_to_blank_changes_source_inventory_but_not_visible_instructions() {
    let r = report(".", 50, &[], &[("AGENTS.md", b"\n")]);
    assert_eq!(r.base.rows[0].state, State::Absent);
    assert_eq!(r.candidate.rows[0].state, State::Blank);
    assert_eq!(r.changes[0].raw_content_changed, Some(true));
    assert_eq!(r.changes[0].visible_prefix_changed, Some(false));
}
#[test]
fn hidden_base_content_does_not_enter_projected_changes() {
    let r = report(
        ".",
        50,
        &[
            ("AGENTS.md", b"private1"),
            ("AGENTS.override.md", b"visible"),
        ],
        &[
            ("AGENTS.md", b"private2"),
            ("AGENTS.override.md", b"visible"),
        ],
    );
    assert!(r.changes.is_empty());
}
#[test]
fn missing_scope_component_stops_lookup_for_its_descendants() {
    let calls = RefCell::new(vec![]);
    let scanned = project(
        &directory_chain("missing/child").unwrap(),
        50,
        |path| {
            Ok::<_, Infallible>(if path == "." {
                Directory::Tree
            } else {
                Directory::Missing
            })
        },
        |path, _| {
            calls.borrow_mut().push(path.to_string());
            Ok(Doc::Missing)
        },
    )
    .unwrap();
    let r = compare(
        "missing/child".into(),
        50,
        scanned,
        scan("missing/child", 50, &[]),
    );
    assert_eq!(calls.into_inner(), vec!["AGENTS.override.md", "AGENTS.md"]);
    assert!(r.complete);
    assert_eq!(r.base.rows[2].state, State::Absent);
}
#[test]
fn unsupported_scope_does_not_probe_through_symlink_or_submodule() {
    let requests = RefCell::new(vec![]);
    let scanned = project(
        &directory_chain("link/child").unwrap(),
        50,
        |path| {
            Ok::<_, Infallible>(if path == "." {
                Directory::Tree
            } else {
                Directory::Unsupported
            })
        },
        |path, _| {
            requests.borrow_mut().push(path.to_string());
            Ok(Doc::Missing)
        },
    )
    .unwrap();
    let r = compare(
        "link/child".into(),
        50,
        scanned,
        scan("link/child", 50, &[]),
    );
    assert!(!r.complete);
    assert_eq!(r.base.rows[1].state, State::Unsupported);
    assert_eq!(r.base.rows[2].state, State::UpstreamUnknown);
    assert_eq!(
        requests.into_inner(),
        vec!["AGENTS.override.md", "AGENTS.md"]
    );
    assert_eq!(r.changes[1].visible_prefix_changed, None);
}
#[test]
fn unsupported_override_never_falls_back_or_assumes_remaining_budget() {
    let seen = RefCell::new(BTreeMap::new());
    let files: &[(&str, &[u8])] = &[("AGENTS.md", b"root"), ("leaf/AGENTS.md", b"leaf")];
    let scanned = project(
        &directory_chain("leaf").unwrap(),
        12,
        |_| Ok::<_, Infallible>(Directory::Tree),
        |path, limit| {
            seen.borrow_mut().insert(path.to_string(), limit);
            Ok(if path == "AGENTS.override.md" {
                Doc::Unsupported
            } else {
                read(files, path, limit)
            })
        },
    )
    .unwrap();
    let r = compare("leaf".into(), 12, scanned, scan("leaf", 12, files));
    assert!(!r.complete);
    assert_eq!(r.base.rows[0].state, State::Unsupported);
    assert_eq!(r.base.rows[1].state, State::UpstreamUnknown);
    assert_eq!(r.changes[1].raw_content_changed, Some(false));
    assert_eq!(r.changes[1].visible_prefix_changed, None);
    assert_eq!(seen.into_inner()["leaf/AGENTS.md"], 0);
}
#[test]
fn unsupported_shadowed_lower_candidate_does_not_spoil_selected_result() {
    let scanned = project(
        &directory_chain(".").unwrap(),
        15,
        |_| Ok::<_, Infallible>(Directory::Tree),
        |path, limit| {
            Ok(if path == "AGENTS.md" {
                Doc::Unsupported
            } else {
                read(&[("AGENTS.override.md", b"visible")], path, limit)
            })
        },
    )
    .unwrap();
    let r = compare(".".into(), 15, scanned, scan(".", 15, &[]));
    assert!(r.complete);
    assert_eq!(r.base.rows[0].state, State::Loaded);
}
#[test]
fn insufficient_adapter_prefix_suppresses_visibility_instead_of_guessing() {
    let scanned = project(
        &directory_chain(".").unwrap(),
        10,
        |_| Ok::<_, Infallible>(Directory::Tree),
        |path, _| {
            Ok(if path == "AGENTS.md" {
                Doc::Regular {
                    object_id: "canary".to_string(),
                    size_bytes: 2,
                    prefix: vec![24],
                }
            } else {
                Doc::Missing
            })
        },
    )
    .unwrap();
    let r = compare(".".into(), 10, scanned, scan(".", 10, &[]));
    assert!(!r.complete);
    assert_eq!(r.base.rows[0].state, State::Unsupported);
    assert_eq!(r.changes[0].visible_prefix_changed, None);
    assert!(!serde_json::to_string(&r).unwrap().contains("canary"));
}
#[test]
fn provider_errors_propagate_without_a_partially_valid_projection() {
    let paths = directory_chain("a").unwrap();
    assert!(matches!(
        project(
            &paths,
            20,
            |_| Ok(Directory::Tree),
            |path, _: usize| if path == "a/AGENTS.md" {
                Err("unavailability")
            } else {
                Ok(Doc::Missing)
            }
        ),
        Err("unavailability")
    ));
}
#[test]
fn identical_known_tree_and_budget_permits_empty_change_list() {
    let content = &[("a/AGENTS.override.md", b"~~private-canary~~".as_slice())];
    let r = report("a", 5, content, content);
    assert!(r.complete);
    assert_eq!(r.base, r.candidate);
    assert!(r.changes.is_empty());
    let serialized = serde_json::to_string(&r).unwrap();
    assert!(!serialized.contains("private-canary"));
    assert!(!serialized.contains("object_id"));
}
