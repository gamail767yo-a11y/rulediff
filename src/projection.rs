//! Static projection of standard committed project instruction documents.

use crate::model::{Change, Directory, Doc, Report, Row, Snapshot, State};

pub const DEFAULT_BUDGET: usize = 32_768;
pub const MAX_BUDGET: usize = 1_048_576;
pub const REGULAR: &str = "AGENTS.md";
pub const OVERRIDE: &str = "AGENTS.override.md";

/// "." represents root. Other paths are bounded, canonical relative Git paths.
pub fn directory_chain(directory: &str) -> Result<Vec<String>, &'static str> {
    const INVALID: &str = "expected a supported repository-relative directory";
    let mut chain = vec![".".into()];
    if directory == "." {
        return Ok(chain);
    }
    if directory.is_empty() || directory.len() > 1024 || directory.contains(['\\', ':']) {
        return Err(INVALID);
    }
    let mut current = String::new();
    for part in directory.split('/') {
        if chain.len() > 32 || part.is_empty() || part.starts_with('.') || part.len() > 255
            || part.chars().any(|c| {
                c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            })
        {
            return Err(INVALID);
        }
        if !current.is_empty() {
            current.push('/');
        }
        current.push_str(part);
        chain.push(current.clone());
    }
    Ok(chain)
}

fn join(directory: &str, leaf: &str) -> String {
    if directory == "." {
        leaf.into()
    } else {
        format!("{directory}/{leaf}")
    }
}

#[derive(Clone, PartialEq, Eq)]
enum RawDoc {
    Absent,
    Known(String),
    Unknown,
}

#[derive(Clone)]
struct Observation {
    raw: RawDoc,
    exposed: Option<String>,
}

#[derive(Clone)]
pub struct Projected {
    snapshot: Snapshot,
    observations: Vec<Observation>,
}

impl Observation {
    fn unseen(state: State) -> Self {
        if state == State::Absent {
            Self {
                raw: RawDoc::Absent,
                exposed: Some(String::new()),
            }
        } else {
            Self {
                raw: RawDoc::Unknown,
                exposed: None,
            }
        }
    }
}

/// The repository adapter provides at most the requested raw prefix and the
/// full logical size. The projection never returns instructions or object IDs.
pub fn project<E>(
    directories: &[String],
    budget: usize,
    mut directory_kind: impl FnMut(&str) -> Result<Directory, E>,
    mut document: impl FnMut(&str, usize) -> Result<Doc, E>,
) -> Result<Projected, E> {
    let mut rows = Vec::with_capacity(directories.len());
    let mut observations = Vec::with_capacity(directories.len());
    let mut remaining = budget;
    let mut budget_known = true;
    let mut scope = Directory::Tree;

    for directory in directories {
        let mut row = Row {
            directory: directory.clone(),
            path: None,
            state: State::Absent,
            size_bytes: None,
            loaded_bytes: 0,
            truncated: false,
            regular_present: false,
            override_present: false,
        };
        let previously_blocked = scope == Directory::Unsupported;
        if scope == Directory::Tree {
            scope = directory_kind(directory)?;
        }
        if scope != Directory::Tree {
            if scope == Directory::Unsupported {
                row.state = if previously_blocked {
                    State::UpstreamUnknown
                } else {
                    State::Unsupported
                };
                budget_known = false;
            }
            observations.push(Observation::unseen(row.state));
            rows.push(row);
            continue;
        }

        let override_path = join(directory, OVERRIDE);
        let base_path = join(directory, REGULAR);
        let prefix_limit = if budget_known { remaining } else { 0 };
        let override_doc = document(&override_path, prefix_limit)?;
        row.override_present = override_doc != Doc::Missing;
        let base_doc = document(
            &base_path,
            if row.override_present {
                0
            } else {
                prefix_limit
            },
        )?;
        row.regular_present = base_doc != Doc::Missing;
        let selected = if row.override_present {
            row.path = Some(override_path);
            override_doc
        } else if row.regular_present {
            row.path = Some(base_path);
            base_doc
        } else {
            Doc::Missing
        };

        let observation = match selected {
            Doc::Missing => Observation::unseen(row.state),
            Doc::Unsupported => {
                row.state = State::Unsupported;
                budget_known = false;
                Observation::unseen(row.state)
            }
            Doc::Regular {
                object_id,
                size_bytes,
                prefix,
            } => {
                row.size_bytes = Some(size_bytes);
                let raw = RawDoc::Known(object_id);
                if !budget_known {
                    row.state = State::UpstreamUnknown;
                    Observation { raw, exposed: None }
                } else if remaining == 0 {
                    row.state = State::BudgetExhausted;
                    Observation {
                        raw,
                        exposed: Some(String::new()),
                    }
                } else if prefix.len() != size_bytes.min(remaining) {
                    // A provider that does not honor the bounded read cannot
                    // support an exact visibility inference.
                    row.state = State::Unsupported;
                    budget_known = false;
                    Observation { raw, exposed: None }
                } else {
                    row.truncated = size_bytes > prefix.len();
                    let text = String::from_utf8_lossy(&prefix);
                    if text.trim().is_empty() {
                        row.state = State::Blank;
                        Observation {
                            raw,
                            exposed: Some(String::new()),
                        }
                    } else {
                        row.state = State::Loaded;
                        row.loaded_bytes = prefix.len();
                        remaining -= prefix.len();
                        Observation {
                            raw,
                            exposed: Some(text.into_owned()),
                        }
                    }
                }
            }
        };
        rows.push(row);
        observations.push(observation);
    }
    Ok(Projected {
        snapshot: Snapshot {
            rows,
            used_bytes: budget - remaining,
            remaining_bytes: remaining,
            complete: budget_known,
        },
        observations,
    })
}

pub fn compare(
    directory: String,
    budget_bytes: usize,
    base: Projected,
    candidate: Projected,
) -> Report {
    let same_chain = base.snapshot.rows.len() == candidate.snapshot.rows.len()
        && base
            .snapshot
            .rows
            .iter()
            .zip(&candidate.snapshot.rows)
            .all(|(a, b)| a.directory == b.directory);
    let mut changes = Vec::new();
    if same_chain {
        for ((a, b), (c, d)) in base
            .snapshot
            .rows
            .iter()
            .zip(&candidate.snapshot.rows)
            .zip(base.observations.iter().zip(&candidate.observations))
        {
            let raw_content_changed = match (&c.raw, &d.raw) {
                (RawDoc::Unknown, _) | (_, RawDoc::Unknown) => None,
                (left, right) => Some(left != right),
            };
            let visible_prefix_changed = c
                .exposed
                .as_ref()
                .zip(d.exposed.as_ref())
                .map(|(left, right)| left != right);
            if a != b || raw_content_changed != Some(false) || visible_prefix_changed != Some(false)
            {
                changes.push(Change {
                    directory: a.directory.clone(),
                    selection_changed: a.path != b.path,
                    state_changed: a.state != b.state,
                    raw_content_changed,
                    visible_prefix_changed,
                });
            }
        }
    }
    Report {
        schema_version: 1,
        directory,
        budget_bytes,
        complete: same_chain && base.snapshot.complete && candidate.snapshot.complete,
        base: base.snapshot,
        candidate: candidate.snapshot,
        changes,
    }
}
