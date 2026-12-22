//! Closed output model; object names and loaded instruction bytes are internal.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Directory {
    Tree,
    Missing,
    Unsupported,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Doc {
    Missing,
    Unsupported,
    Regular {
        object_id: String,
        size_bytes: usize,
        prefix: Vec<u8>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Absent,
    Loaded,
    Blank,
    BudgetExhausted,
    Unsupported,
    UpstreamUnknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Row {
    pub directory: String,
    pub path: Option<String>,
    pub state: State,
    pub size_bytes: Option<usize>,
    pub loaded_bytes: usize,
    pub truncated: bool,
    pub regular_present: bool,
    pub override_present: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Snapshot {
    pub rows: Vec<Row>,
    pub used_bytes: usize,
    pub remaining_bytes: usize,
    pub complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    pub directory: String,
    pub selection_changed: bool,
    pub state_changed: bool,
    pub raw_content_changed: Option<bool>,
    pub visible_prefix_changed: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    pub schema_version: u8,
    pub directory: String,
    pub budget_bytes: usize,
    pub complete: bool,
    pub base: Snapshot,
    pub candidate: Snapshot,
    pub changes: Vec<Change>,
}
