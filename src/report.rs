use std::fmt::Write;

use serde_json::{json, Value};

use crate::model::{Change, Report, Row, Snapshot, State};

const REDACTED: &str = "(non-relative or unsafe path omitted)";
const SCOPE: &str = "Projection from explicitly selected committed files and the supported public default lookup rules.";
const NOTICE: &str = "A changed source, byte count, or visible prefix is not evidence about instruction meaning, execution, or model behavior.";
const PRIVATE: &str =
    "No instruction bodies, digests, absolute paths, or host diagnostics are included.";
const LIMIT: &str = "Unsupported or unresolved inputs are not assumed absent and may keep downstream evidence unknown.";

fn safe_path(value: &str) -> &str {
    if value == "." {
        return ".";
    }
    let bytes = value.as_bytes();
    let windows_drive = bytes.len() > 1 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if value.is_empty()
        || windows_drive
        || value.contains('\\')
        || value
            .split('/')
            .any(|segment| matches!(segment, "" | "." | ".."))
        || value.chars().any(|c| {
            c.is_control()
                || matches!(
                    c,
                    '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'
                )
        })
    {
        REDACTED
    } else {
        value
    }
}

fn text_path(value: &str) -> String {
    let mut out = String::new();
    for c in safe_path(value).chars() {
        // Also safe if a terminal fragment is later pasted into Markdown.
        if matches!(c, '|' | '<' | '>' | '&' | '[' | ']' | '(' | ')' | '\x60') {
            let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
        } else {
            out.push(c);
        }
    }
    out
}

fn escape(value: &str) -> String {
    let mut escaped = String::new();
    for c in value.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(c),
        }
    }
    escaped
}

fn label(state: &State) -> &'static str {
    match state {
        State::Absent => "Absent",
        State::Loaded => "Loaded",
        State::Blank => "Blank",
        State::BudgetExhausted => "Budget exhausted",
        State::Unsupported => "Unsupported",
        State::UpstreamUnknown => "Upstream unknown",
    }
}

fn state_class(state: &State) -> &'static str {
    match state {
        State::Loaded => "known",
        State::Absent | State::Blank | State::BudgetExhausted => "muted",
        State::Unsupported | State::UpstreamUnknown => "unknown",
    }
}

fn snapshot_json(side: &Snapshot) -> Value {
    let rows: Vec<_> = side
        .rows
        .iter()
        .map(|row| {
            json!({
                "directory": safe_path(&row.directory),
                "path": row.path.as_deref().map(safe_path),
                "state": &row.state,
                "size_bytes": row.size_bytes,
                "loaded_bytes": row.loaded_bytes,
                "truncated": row.truncated,
                "regular_present": row.regular_present,
                "override_present": row.override_present,
            })
        })
        .collect();
    json!({
        "rows": rows,
        "used_bytes": side.used_bytes,
        "remaining_bytes": side.remaining_bytes,
        "complete": side.complete,
    })
}

fn difference_json(change: &Change) -> Value {
    json!({
        "directory": safe_path(&change.directory),
        "selection_changed": change.selection_changed,
        "state_changed": change.state_changed,
        "raw_content_changed": change.raw_content_changed,
        "visible_prefix_changed": change.visible_prefix_changed,
    })
}

fn json_report(report: &Report, fallbacks: &[String]) -> Result<String, &'static str> {
    let changes: Vec<_> = report.changes.iter().map(difference_json).collect();
    let mut value = json!({
        "schema_version": report.schema_version,
        "directory": safe_path(&report.directory),
        "budget_bytes": report.budget_bytes,
        "complete": report.complete,
        "base": snapshot_json(&report.base),
        "candidate": snapshot_json(&report.candidate),
        "changes": changes,
    });
    if !fallbacks.is_empty() {
        value["fallback_names"] = json!(fallbacks);
    }
    serde_json::to_string_pretty(&value)
        .map(|mut encoded| {
            encoded.push('\n');
            encoded
        })
        .map_err(|_| "could not encode report")
}

fn completeness(complete: bool) -> &'static str {
    if complete {
        "Complete"
    } else {
        "Incomplete"
    }
}

fn change_label(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "Changed",
        Some(false) => "Unchanged",
        None => "Unknown",
    }
}

fn bytes(value: Option<usize>) -> String {
    value.map_or_else(|| "Unknown".into(), |n| format!("{n} bytes"))
}

fn bool_label(value: bool) -> &'static str {
    if value {
        "yes"
    } else {
        "no"
    }
}

fn has_choice(row: &Row) -> String {
    format!(
        "regular: {}; override: {}",
        bool_label(row.regular_present),
        bool_label(row.override_present)
    )
}

fn text_report(report: &Report, fallbacks: &[String]) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "RuleDiff | committed instruction metadata\nDirectory: {}\nBudget: {} bytes per snapshot\nProjection: {}\n",
        text_path(&report.directory),
        report.budget_bytes,
        completeness(report.complete)
    );
    if !fallbacks.is_empty() {
        let _ = writeln!(out, "Explicit fallback basenames (in order): {}\n", fallbacks.join(", "));
    }
    for (title, snapshot) in [("Base", &report.base), ("Candidate", &report.candidate)] {
        let _ = writeln!(
            out,
            "{title} ({})\n  {} bytes loaded; {} bytes remaining",
            completeness(snapshot.complete),
            snapshot.used_bytes,
            snapshot.remaining_bytes
        );
        for row in &snapshot.rows {
            let _ = writeln!(
                out,
                "  {} | {} | {} | file {}; loaded {} bytes; truncated: {}; {}",
                text_path(&row.directory),
                label(&row.state),
                row.path
                    .as_deref()
                    .map(text_path)
                    .as_deref()
                    .unwrap_or("No selected path"),
                bytes(row.size_bytes),
                row.loaded_bytes,
                bool_label(row.truncated),
                has_choice(row)
            );
        }
        out.push('\n');
    }
    out.push_str("Changed or unknown projection rows\n");
    if report.changes.is_empty() {
        if report.complete {
            out.push_str("  No selected source or byte-level change was reported.\n");
        } else {
            out.push_str("  No change row was emitted, but the projection is incomplete.\n");
        }
    }
    for ch in &report.changes {
        let _ = writeln!(
            out,
            "  {} | selection: {}; state: {}; committed content: {}; loaded prefix: {}",
            text_path(&ch.directory),
            change_label(Some(ch.selection_changed)),
            change_label(Some(ch.state_changed)),
            change_label(ch.raw_content_changed),
            change_label(ch.visible_prefix_changed)
        );
    }
    let scope = if fallbacks.is_empty() { SCOPE } else { "Projection from explicitly selected committed files with canonical names followed by the supplied fallback list." };
    let _ = writeln!(out, "\n{scope}\n{LIMIT}\n{NOTICE}\n{PRIVATE}");
    out
}

fn badge(status: &str, class: &str) -> String {
    format!("<span class=\"badge {class}\">{}</span>", escape(status))
}

fn side_html(title: &str, side: &Snapshot, budget: usize) -> String {
    let mut out = String::new();
    let share = if budget == 0 {
        0
    } else {
        (side.used_bytes.min(budget) as u128 * 10_000) / budget as u128
    };
    let _ = write!(
        out,
        "<section class=\"card\" aria-label=\"{title} snapshot\"><header class=\"side-top\"><h2>{title}</h2>{}</header><p><strong>{} bytes loaded</strong> · {} bytes remaining</p><div class=\"meter\" aria-hidden=\"true\"><span style=\"width:{}.{:02}%\"></span></div><ol class=\"rows\">",
        badge(
            completeness(side.complete),
            if side.complete { "known" } else { "unknown" }
        ),
        side.used_bytes,
        side.remaining_bytes,
        share / 100,
        share % 100,
    );
    if side.rows.is_empty() {
        out.push_str("<li>No directory rows recorded.</li>");
    }
    for row in &side.rows {
        let destination = row
            .path
            .as_deref()
            .map(safe_path)
            .unwrap_or("No selected path");
        let _ = write!(
            out,
            "<li><div class=\"row-top\"><code>{}</code>{}</div><div class=\"source\"><code>{}</code></div><p>File: {} · loaded {} bytes · truncated: {} · {}</p></li>",
            escape(safe_path(&row.directory)),
            badge(label(&row.state), state_class(&row.state)),
            escape(destination),
            bytes(row.size_bytes),
            row.loaded_bytes,
            bool_label(row.truncated),
            has_choice(row)
        );
    }
    out.push_str("</ol></section>");
    out
}

fn change_cell(value: Option<bool>) -> String {
    let class = match value {
        Some(true) => "changed",
        Some(false) => "muted",
        None => "unknown",
    };
    format!("<td>{}</td>", badge(change_label(value), class))
}

fn html_report(report: &Report, fallbacks: &[String]) -> String {
    let mut out = String::new();
    out.push_str(r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<title>RuleDiff | Committed instruction sources</title>
<style>
:root{color-scheme:dark;--bg:#15171f;--paper:#1e2231;--edge:#343b50;--ink:#f2f2fb;--soft:#bac3da;--sky:#b8bdfc;--mint:#9de0c8;--amber:#ffd78e;font:16px/1.5 system-ui,-apple-system,sans-serif;color:var(--ink);background:var(--bg)}*{box-sizing:border-box}body{margin:0}main{max-width:1180px;margin:auto;padding:27px 19px}
.hero{background:radial-gradient(ellipse at 100% 5%,#383661,transparent 67%),#262b43;border:1px solid var(--edge);border-radius:22px;padding:clamp(17px,4.5vw,42px)}.eyebrow{font:750 .72rem/1.3 ui-monospace,monospace;letter-spacing:.12em;text-transform:uppercase;margin:0;color:var(--sky)}h1{font-size:clamp(2.08rem,7vw,4.25rem);line-height:1.01;margin:.18em 0 .23em;letter-spacing:-.05em}.hero p:not(.eyebrow){margin:.42em 0;color:var(--soft)}.hero-meta{display:flex;flex-wrap:wrap;gap:7px;margin:12px 0 0}.hero-meta code{overflow-wrap:anywhere}
.grid{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:12px;margin-top:13px}.card{background:var(--paper);border:1px solid var(--edge);border-radius:16px;padding:14px 17px;min-width:0}.side-top,.row-top{display:flex;justify-content:space-between;align-items:center;gap:8px}.side-top h2,.changes h2{font-size:1.25rem;letter-spacing:-.028em;margin:0}.card>p{margin:.6em 0}.meter{height:9px;background:#343b52;border-radius:6px;overflow:hidden}.meter span{height:100%;display:block;background:var(--sky)}
.badge{display:inline-block;font-size:.73rem;font-weight:740;padding:3px 6px;border:1px solid var(--edge);border-radius:6px;white-space:normal}.badge.known{color:var(--mint)}.badge.changed{color:var(--sky)}.badge.unknown{color:var(--amber)}.badge.muted{color:var(--soft)}.rows{list-style:none;padding:0;margin:10px 0 0}.rows li{border-top:1px solid var(--edge);padding:6px 0 5px;overflow-wrap:anywhere}.rows p{margin:.2em 0 0;color:var(--soft);font-size:.8rem}.source{margin:.24em 0;color:var(--sky);font-size:.84rem}
.changes{margin-top:12px}.table{overflow-x:auto}table{border-collapse:collapse;width:100%;text-align:left;margin:.6em 0 0;font-size:.84rem}th,td{border-top:1px solid var(--edge);padding:5px 7px;overflow-wrap:anywhere;vertical-align:top}th{color:var(--soft);font-weight:650}footer{margin:13px 0 0;border-top:1px solid var(--edge);padding-top:8px;color:var(--soft);font-size:.86rem}footer p{margin:.25em 0}@media(max-width:680px){main{padding:11px}.grid{grid-template-columns:1fr}.card{padding:10px 12px}table{font-size:.7rem}th,td{padding:4px 2px}.badge{font-size:.65rem;padding:2px 4px}}
</style></head><body><main>
<header class="hero"><p class="eyebrow">Local inspection / Metadata only</p><h1>RuleDiff</h1><p>Compare the projected rule source chain for a committed directory before and after a change.</p><div class="hero-meta">"#);
    let _ = write!(
        out,
        "<span class=\"badge\"><code>{}</code></span><span class=\"badge\">{} bytes per snapshot</span>{}",
        escape(safe_path(&report.directory)),
        report.budget_bytes,
        badge(
            completeness(report.complete),
            if report.complete { "known" } else { "unknown" }
        )
    );
    if !fallbacks.is_empty() {
        let _ = write!(out, "<span class=\"badge\">Explicit fallbacks (in order): <code>{}</code></span>", escape(&fallbacks.join(", ")));
    }
    out.push_str("</div></header><div class=\"grid\">");
    out.push_str(&side_html("Base", &report.base, report.budget_bytes));
    out.push_str(&side_html(
        "Candidate",
        &report.candidate,
        report.budget_bytes,
    ));
    out.push_str("</div><section class=\"card changes\" aria-labelledby=\"deltas\"><h2 id=\"deltas\">Changed or unknown projection rows</h2>");
    if report.changes.is_empty() {
        out.push_str(if report.complete {
            "<p>No selected source or byte-level change was reported.</p>"
        } else {
            "<p>No change row was emitted, but the projection is incomplete.</p>"
        });
    } else {
        out.push_str("<div class=\"table\"><table><thead><tr><th scope=\"col\">Directory</th><th scope=\"col\">Selection</th><th scope=\"col\">State</th><th scope=\"col\">Committed content</th><th scope=\"col\">Loaded prefix</th></tr></thead><tbody>");
        for change in &report.changes {
            let _ = write!(
                out,
                "<tr><th scope=\"row\"><code>{}</code></th>",
                escape(safe_path(&change.directory))
            );
            out.push_str(&change_cell(Some(change.selection_changed)));
            out.push_str(&change_cell(Some(change.state_changed)));
            out.push_str(&change_cell(change.raw_content_changed));
            out.push_str(&change_cell(change.visible_prefix_changed));
            out.push_str("</tr>");
        }
        out.push_str("</tbody></table></div>");
    }
    let scope = if fallbacks.is_empty() { SCOPE } else { "Projection from explicitly selected committed files with canonical names followed by the supplied fallback list." };
    let _ = write!(
        out,
        "</section><footer><p>{scope}</p><p>{LIMIT}</p><p>{NOTICE}</p><p>{PRIVATE}</p></footer></main></body></html>\n"
    );
    out
}

pub fn render(report: &Report, format: &str) -> Result<String, &'static str> {
    render_with_fallbacks(report, format, &crate::projection::FallbackNames::default())
}

pub fn render_with_fallbacks(report: &Report, format: &str, fallbacks: &crate::projection::FallbackNames) -> Result<String, &'static str> {
    let fallbacks = fallbacks.as_slice();
    match format {
        "text" => Ok(text_report(report, fallbacks)),
        "json" => json_report(report, fallbacks),
        "html" => Ok(html_report(report, fallbacks)),
        _ => Err("unsupported report format"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf(
        directory: &str,
        path: Option<&str>,
        state: State,
        size: Option<usize>,
        loaded: usize,
    ) -> Row {
        Row {
            directory: directory.into(),
            path: path.map(str::to_owned),
            state,
            size_bytes: size,
            loaded_bytes: loaded,
            truncated: size.is_some_and(|source| source > loaded) && loaded > 0,
            regular_present: path.is_some_and(|name| name.ends_with("/AGENTS.md")),
            override_present: path.is_some_and(|name| name.ends_with("/AGENTS.override.md")),
        }
    }

    fn fixture() -> Report {
        Report {
            schema_version: 1,
            directory: "packages/ui".into(),
            budget_bytes: 100,
            complete: true,
            base: Snapshot {
                rows: vec![
                    leaf(".", Some("AGENTS.md"), State::Loaded, Some(30), 30),
                    leaf("packages", None, State::Absent, None, 0),
                    leaf(
                        "packages/ui",
                        Some("packages/ui/AGENTS.md"),
                        State::Loaded,
                        Some(33),
                        33,
                    ),
                ],
                used_bytes: 63,
                remaining_bytes: 37,
                complete: true,
            },
            candidate: Snapshot {
                rows: vec![
                    leaf(".", Some("AGENTS.md"), State::Loaded, Some(30), 30),
                    leaf("packages", None, State::Absent, None, 0),
                    leaf(
                        "packages/ui",
                        Some("packages/ui/AGENTS.override.md"),
                        State::Loaded,
                        Some(93),
                        70,
                    ),
                ],
                used_bytes: 100,
                remaining_bytes: 0,
                complete: true,
            },
            changes: vec![Change {
                directory: "packages/ui".into(),
                selection_changed: true,
                state_changed: false,
                raw_content_changed: Some(true),
                visible_prefix_changed: Some(false),
            }],
        }
    }

    fn value(report: &Report) -> Value {
        serde_json::from_str(&render(report, "json").unwrap()).unwrap()
    }

    #[test]
    fn root_json_contains_only_fixed_fields() {
        let data = value(&fixture());
        let keys = data
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>();
        assert_eq!(
            keys,
            [
                "base",
                "budget_bytes",
                "candidate",
                "changes",
                "complete",
                "directory",
                "schema_version"
            ]
        );
    }

    #[test]
    fn ci_json_preserves_budget_as_number_and_outcome_as_boolean() {
        let data = value(&fixture());
        assert_eq!(data["schema_version"], 1);
        assert_eq!(data["budget_bytes"], 100);
        assert_eq!(data["complete"], true);
        assert_eq!(data["candidate"]["complete"], true);
    }

    #[test]
    fn json_keeps_root_to_leaf_order_and_selected_relative_sources() {
        let data = value(&fixture());
        let rows = data["base"]["rows"].as_array().unwrap();
        assert_eq!(rows[0]["directory"], ".");
        assert_eq!(rows[1]["directory"], "packages");
        assert_eq!(rows[2]["path"], "packages/ui/AGENTS.md");
        assert_eq!(
            data["candidate"]["rows"][2]["path"],
            "packages/ui/AGENTS.override.md"
        );
    }

    #[test]
    fn absent_row_keeps_null_path_and_size() {
        let data = value(&fixture());
        let row = &data["base"]["rows"][1];
        assert!(row["path"].is_null());
        assert!(row["size_bytes"].is_null());
        assert_eq!(row["loaded_bytes"], 0);
        assert_eq!(row["state"], "absent");
    }

    #[test]
    fn truncated_row_does_not_claim_full_file_loaded() {
        let data = value(&fixture());
        let row = &data["candidate"]["rows"][2];
        assert_eq!(row["size_bytes"], 93);
        assert_eq!(row["loaded_bytes"], 70);
        assert_eq!(row["truncated"], true);
    }

    #[test]
    fn rows_preserve_override_presence_separately() {
        let data = value(&fixture());
        assert_eq!(data["base"]["rows"][2]["regular_present"], true);
        assert_eq!(data["base"]["rows"][2]["override_present"], false);
        assert_eq!(data["candidate"]["rows"][2]["override_present"], true);
    }

    #[test]
    fn differences_retain_independent_boolean_verdicts() {
        let data = value(&fixture());
        let change = &data["changes"][0];
        assert_eq!(change["selection_changed"], true);
        assert_eq!(change["state_changed"], false);
        assert_eq!(change["raw_content_changed"], true);
        assert_eq!(change["visible_prefix_changed"], false);
    }

    #[test]
    fn unknown_prefix_is_not_false_or_no_change() {
        let mut report = fixture();
        report.changes[0].visible_prefix_changed = None;
        report.complete = false;
        let data = value(&report);
        assert!(data["changes"][0]["visible_prefix_changed"].is_null());
        assert_eq!(data["complete"], false);
        assert!(render(&report, "text")
            .unwrap()
            .contains("loaded prefix: Unknown"));
    }

    #[test]
    fn unknown_committed_content_retains_null() {
        let mut report = fixture();
        report.changes[0].raw_content_changed = None;
        assert!(value(&report)["changes"][0]["raw_content_changed"].is_null());
    }

    #[test]
    fn text_distinguishes_file_bytes_and_loaded_bytes() {
        let output = render(&fixture(), "text").unwrap();
        assert!(output.contains("file 93 bytes; loaded 70 bytes; truncated: yes"));
        assert!(output.contains("100 bytes loaded; 0 bytes remaining"));
    }

    #[test]
    fn text_distinguishes_each_supported_projection_state() {
        let states = [
            State::Loaded,
            State::Absent,
            State::Blank,
            State::BudgetExhausted,
            State::Unsupported,
            State::UpstreamUnknown,
        ];
        let mut report = fixture();
        report.candidate.rows = states
            .into_iter()
            .map(|state| leaf(".", None, state, None, 0))
            .collect();
        let text = render(&report, "text").unwrap();
        for label in [
            "Loaded",
            "Absent",
            "Blank",
            "Budget exhausted",
            "Unsupported",
            "Upstream unknown",
        ] {
            assert!(text.contains(label), "{label}");
        }
    }

    #[test]
    fn empty_complete_comparison_reports_only_metadata_no_change() {
        let mut report = fixture();
        report.changes.clear();
        let page = render(&report, "html").unwrap();
        assert!(page.contains("No selected source or byte-level change was reported."));
        assert!(page.contains("not evidence about instruction meaning"));
    }

    #[test]
    fn empty_incomplete_comparison_is_not_a_negative_verdict() {
        let mut report = fixture();
        report.changes.clear();
        report.complete = false;
        assert!(render(&report, "text")
            .unwrap()
            .contains("No change row was emitted, but the projection is incomplete."));
        assert!(!render(&report, "html")
            .unwrap()
            .contains("No selected source or byte-level change was reported."));
    }

    #[test]
    fn budgets_are_showed_as_independent_snapshots() {
        let page = render(&fixture(), "html").unwrap();
        assert!(page.contains("aria-label=\"Base snapshot\""));
        assert!(page.contains("aria-label=\"Candidate snapshot\""));
        assert!(page.contains("width:63.00%"));
        assert!(page.contains("width:100.00%"));
    }

    #[test]
    fn zero_budget_never_creates_invalid_css_or_division() {
        let mut report = fixture();
        report.budget_bytes = 0;
        let page = render(&report, "html").unwrap();
        assert_eq!(page.matches("width:0.00%").count(), 2);
        assert!(!page.contains("NaN"));
    }

    #[test]
    fn html_relative_metacharacters_render_as_text_not_markup() {
        let mut report = fixture();
        report.directory = "ui/<role&scope>".into();
        report.base.rows[2].path = Some("ui/<span>/AGENTS.md".into());
        let page = render(&report, "html").unwrap();
        assert!(page.contains("ui/&lt;role&amp;scope&gt;"));
        assert!(page.contains("ui/&lt;span&gt;/AGENTS.md"));
        assert!(!page.contains("ui/<span>"));
    }

    #[test]
    fn plain_text_path_uses_safe_literals_for_markdown_syntax() {
        let mut report = fixture();
        report.directory = "ui/[kit]|\x60".into();
        let text = render(&report, "text").unwrap();
        assert!(text.contains(r"ui/\u{5b}kit\u{5d}\u{7c}\u{60}"));
        assert!(!text.contains("ui/[kit]"));
    }

    #[test]
    fn absolute_or_traversal_paths_are_omitted_in_every_format() {
        let mut report = fixture();
        report.directory = "/Users/private-project".into();
        report.base.rows[0].path = Some("../hidden-notes/AGENTS.md".into());
        report.changes[0].directory = "C:/private-drive".into();
        for format in ["text", "json", "html"] {
            let out = render(&report, format).unwrap();
            for text in ["/Users", "private-project", "hidden-notes", "private-drive"] {
                assert!(!out.contains(text), "{format} exposed {text}");
            }
        }
        assert_eq!(value(&report)["directory"], REDACTED);
    }

    #[test]
    fn path_control_or_bidi_override_does_not_render_raw() {
        let mut report = fixture();
        report.directory = "private\u{202e}/ui".into();
        report.base.rows[0].path = Some("private\x1b/AGENTS.md".into());
        let text = render(&report, "text").unwrap();
        assert!(!text.contains("private"));
        assert!(!text.contains('\u{202e}'));
        assert!(!text.contains('\x1b'));
    }

    #[test]
    fn relative_unicode_names_are_not_silently_transliterated() {
        let mut report = fixture();
        report.directory = "日本語/тест".into();
        assert_eq!(value(&report)["directory"], "日本語/тест");
        assert!(render(&report, "html").unwrap().contains("日本語/тест"));
    }

    #[test]
    fn unknown_output_format_never_echoes_raw_input() {
        assert_eq!(
            render(&fixture(), "/secret/output-format"),
            Err("unsupported report format")
        );
    }

    #[test]
    fn html_restricts_external_resources_and_has_accessible_landmarks() {
        let page = render(&fixture(), "html").unwrap();
        for text in ["http://", "https://", "<script", "<iframe", "src=", "href="] {
            assert!(!page.contains(text), "{text}");
        }
        assert!(page.contains("default-src 'none'"));
        assert!(page.contains("<html lang=\"en\">"));
        assert!(page.contains("scope=\"col\""));
    }

    #[test]
    fn byte_projection_limitation_is_explicit_across_human_formats() {
        for format in ["text", "html"] {
            let out = render(&fixture(), format).unwrap();
            assert!(out.contains("committed files"));
            assert!(out.contains("not evidence about instruction meaning"));
            assert!(out.contains("No instruction bodies"));
        }
    }

    #[test]
    fn output_contains_no_snapshot_revisions_digests_or_instruction_bodies() {
        let data = value(&fixture());
        let row = &data["base"]["rows"][0];
        for field in [
            "sha",
            "oid",
            "digest",
            "body",
            "title",
            "excerpt",
            "command",
            "real_path",
            "absolute_path",
        ] {
            assert!(row.get(field).is_none(), "{field}");
            assert!(data.get(field).is_none(), "{field}");
        }
    }

    #[test]
    fn repeated_formats_are_deterministic_without_wall_clock_stamp() {
        let report = fixture();
        for format in ["text", "json", "html"] {
            assert_eq!(render(&report, format), render(&report, format));
        }
        assert!(value(&report).get("timestamp").is_none());
    }
}
