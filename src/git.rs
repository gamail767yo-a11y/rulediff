use crate::model::{Directory, Doc};
use std::fmt;
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

pub const MAX_BLOB_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_PREFIX_BYTES: usize = 1024 * 1024;
const MAX_CONFIG_BYTES: usize = 128 * 1024;
const MAX_META_ENTRIES: usize = 100_000;
const MAX_GIT_DURATION: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitError {
    Repository,
    UnsafeMetadata,
    InvalidRef,
    RefUnavailable,
    InvalidPath,
    GitUnavailable,
    Lookup,
    Limit,
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Repository => "Expected an explicit ordinary local Git checkout root.",
            Self::UnsafeMetadata => {
                "Redirected, external, or unsupported Git metadata; no snapshot read."
            }
            Self::InvalidRef => {
                "Expected HEAD, a full branch/tag ref, or a full literal commit ID."
            }
            Self::RefUnavailable => {
                "A requested ref does not resolve unambiguously to a local commit."
            }
            Self::InvalidPath => {
                "Expected a supported, repository-relative directory or instruction path."
            }
            Self::GitUnavailable => "Could not start the local Git executable.",
            Self::Lookup => "Could not verify the local snapshot entry.",
            Self::Limit => "Git metadata exceeded a configured time or size limit.",
        })
    }
}
impl std::error::Error for GitError {}

#[derive(Debug)]
pub struct GitRepo {
    location: PathBuf,
    oid_len: usize,
}

fn has_hidden_checkout_metadata(component: &std::ffi::OsStr) -> bool {
    component.to_str().is_some_and(|x| {
        [".git", ".codex", ".agents", ".claude"]
            .iter()
            .any(|hidden| x.eq_ignore_ascii_case(hidden))
    })
}

fn exact_directory(path: &Path) -> Result<PathBuf, GitError> {
    if path.as_os_str().is_empty() {
        return Err(GitError::Repository);
    }
    let absolute = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()
            .map_err(|_| GitError::Repository)?
            .join(path)
    };
    let mut candidate = PathBuf::new();
    for item in absolute.components() {
        match item {
            Component::Prefix(_) | Component::RootDir => candidate.push(item.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => return Err(GitError::Repository),
            Component::Normal(name) => {
                if has_hidden_checkout_metadata(name) {
                    return Err(GitError::Repository);
                }
                candidate.push(name);
                let meta = fs::symlink_metadata(&candidate).map_err(|_| GitError::Repository)?;
                if !meta.file_type().is_dir() {
                    return Err(GitError::Repository);
                }
            }
        }
    }
    Ok(candidate)
}

fn metadata(path: &Path) -> Result<Option<fs::Metadata>, GitError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(GitError::UnsafeMetadata),
    }
}

fn regular(path: &Path, required: bool, cap: usize) -> Result<(), GitError> {
    match metadata(path)? {
        None if !required => Ok(()),
        Some(meta) if meta.file_type().is_file() && meta.len() <= cap as u64 => Ok(()),
        _ => Err(GitError::UnsafeMetadata),
    }
}

fn audit_tree(path: &Path, visited: &mut usize) -> Result<(), GitError> {
    if !metadata(path)?.is_some_and(|m| m.file_type().is_dir()) {
        return Err(GitError::UnsafeMetadata);
    }
    let mut pending = vec![path.to_owned()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir).map_err(|_| GitError::UnsafeMetadata)? {
            let entry = entry.map_err(|_| GitError::UnsafeMetadata)?;
            *visited += 1;
            if *visited > MAX_META_ENTRIES {
                return Err(GitError::Limit);
            }
            let ty = entry.file_type().map_err(|_| GitError::UnsafeMetadata)?;
            if ty.is_dir() {
                pending.push(entry.path());
            } else if !ty.is_file() {
                return Err(GitError::UnsafeMetadata);
            }
        }
    }
    Ok(())
}

fn null_path() -> &'static str {
    if cfg!(windows) {
        "NUL"
    } else {
        "/dev/null"
    }
}

fn git(gitdir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.env_clear();
    for key in ["PATH", "PATHEXT", "SystemRoot", "WINDIR"] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    cmd.env("LC_ALL", "C")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", null_path())
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .args([
            "--no-pager",
            "--no-replace-objects",
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
            "--git-dir",
        ])
        .arg(gitdir);
    cmd
}

fn stop(child: &mut std::process::Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn git_output(mut cmd: Command, cap: usize) -> Result<(ExitStatus, Vec<u8>), GitError> {
    cmd.stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped());
    let mut child = cmd.spawn().map_err(|_| GitError::GitUnavailable)?;
    let output = child.stdout.take().expect("stdout configured");
    let started = Instant::now();
    thread::scope(|scope| {
        let (tx, rx) = mpsc::sync_channel(1);
        scope.spawn(move || {
            let mut bytes = Vec::with_capacity(cap.min(4096));
            let status = output.take((cap + 1) as u64).read_to_end(&mut bytes);
            let _ = tx.send(status.map(|_| bytes));
        });
        let bytes = match rx.recv_timeout(MAX_GIT_DURATION) {
            Ok(Ok(bytes)) if bytes.len() <= cap => bytes,
            Ok(Ok(_)) | Err(mpsc::RecvTimeoutError::Timeout) => {
                stop(&mut child);
                return Err(GitError::Limit);
            }
            _ => {
                stop(&mut child);
                return Err(GitError::Lookup);
            }
        };
        loop {
            match child.try_wait() {
                Ok(Some(exit)) => return Ok((exit, bytes)),
                Ok(None) if started.elapsed() < MAX_GIT_DURATION => {
                    thread::sleep(Duration::from_millis(5));
                }
                Ok(None) => {
                    stop(&mut child);
                    return Err(GitError::Limit);
                }
                Err(_) => {
                    stop(&mut child);
                    return Err(GitError::Lookup);
                }
            }
        }
    })
}

fn audit_config(config: &Path, required: bool) -> Result<(), GitError> {
    regular(config, required, MAX_CONFIG_BYTES)?;
    if metadata(config)?.is_none() {
        return Ok(());
    }
    // Use an explicit inert Git directory and --no-includes before reading exact config keys.
    let mut cmd = git(Path::new(null_path()));
    cmd.args(["config", "--no-includes", "--null", "--name-only", "--file"])
        .arg(config)
        .arg("--list");
    let (status, names) = git_output(cmd, MAX_CONFIG_BYTES)?;
    if !status.success() {
        return Err(GitError::UnsafeMetadata);
    }
    if names.split(|b| *b == 0).any(|name| {
        let name = name.to_ascii_lowercase();
        name == b"include.path" || (name.starts_with(b"includeif.") && name.ends_with(b".path"))
    }) {
        return Err(GitError::UnsafeMetadata);
    }
    Ok(())
}

fn normalized_line(raw: &[u8]) -> Option<&str> {
    let line = raw.strip_suffix(b"\n")?;
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    if line.is_empty() || line.iter().any(|b| matches!(*b, b'\r' | b'\n' | 0)) {
        return None;
    }
    std::str::from_utf8(line).ok()
}

fn oid(value: &str, width: usize) -> bool {
    value.len() == width
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
        && value.bytes().any(|byte| byte != b'0')
}

fn permitted_ref(value: &str) -> bool {
    let name = value
        .strip_prefix("refs/heads/")
        .or_else(|| value.strip_prefix("refs/tags/"));
    name.is_some_and(|n| {
        value.len() <= 1024
            && !n.ends_with('.')
            && !n.contains("..")
            && !n.contains("@{")
            && !n.chars().any(|c| {
                c.is_control()
                    || c.is_whitespace()
                    || matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\')
            })
            && n.split('/')
                .all(|p| !p.is_empty() && !p.starts_with('.') && !p.ends_with(".lock"))
    })
}

fn permitted_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 4096
        && path.split('/').count() <= 64
        && path.split('/').all(|p| {
            !p.is_empty()
                && !p.starts_with('.')
                && !p.chars().any(|c| c.is_control() || matches!(c, '\\' | ':'))
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EntryKind {
    Regular,
    Tree,
    Unsupported,
}

fn parse_entry<'a>(
    data: &'a [u8],
    expected_path: &str,
    width: usize,
) -> Result<Option<(EntryKind, &'a str)>, GitError> {
    if data.is_empty() {
        return Ok(None);
    }
    let record = data.strip_suffix(&[0]).ok_or(GitError::Lookup)?;
    if record.contains(&0) {
        return Err(GitError::Lookup);
    }
    let idx = record
        .iter()
        .position(|b| *b == b'\t')
        .ok_or(GitError::Lookup)?;
    if &record[idx + 1..] != expected_path.as_bytes() {
        return Err(GitError::Lookup);
    }
    let head = std::str::from_utf8(&record[..idx]).map_err(|_| GitError::Lookup)?;
    let mut fields = head.split_ascii_whitespace();
    let mode = fields.next();
    let ty = fields.next();
    let name = fields.next().ok_or(GitError::Lookup)?;
    if fields.next().is_some() || !oid(name, width) {
        return Err(GitError::Lookup);
    }
    let kind = match (mode, ty) {
        (Some("100644" | "100755"), Some("blob")) => EntryKind::Regular,
        (Some("040000"), Some("tree")) => EntryKind::Tree,
        (Some("120000"), Some("blob")) | (Some("160000"), Some("commit")) => EntryKind::Unsupported,
        _ => return Err(GitError::Lookup),
    };
    Ok(Some((kind, name)))
}

impl GitRepo {
    pub fn open(path: &Path) -> Result<Self, GitError> {
        let root = exact_directory(path)?;
        let location = root.join(".git");
        if !metadata(&location)?.is_some_and(|m| m.file_type().is_dir()) {
            return Err(GitError::Repository);
        }
        for blocked in [
            "commondir",
            "objects/info/alternates",
            "objects/info/http-alternates",
            "info/grafts",
            "reftable",
        ] {
            if metadata(&location.join(blocked))?.is_some() {
                return Err(GitError::UnsafeMetadata);
            }
        }
        regular(&location.join("HEAD"), true, 4096)?;
        regular(&location.join("packed-refs"), false, 64 * 1024 * 1024)?;
        regular(&location.join("shallow"), false, MAX_CONFIG_BYTES)?;
        audit_config(&location.join("config"), true)?;
        audit_config(&location.join("config.worktree"), false)?;
        let mut visited = 0;
        audit_tree(&location.join("objects"), &mut visited)?;
        audit_tree(&location.join("refs"), &mut visited)?;
        let mut cmd = git(&location);
        cmd.args(["rev-parse", "--show-object-format"]);
        let (status, line) = git_output(cmd, 128)?;
        if !status.success() {
            return Err(GitError::Repository);
        }
        let oid_len = match normalized_line(&line) {
            Some("sha1") => 40,
            Some("sha256") => 64,
            _ => return Err(GitError::Repository),
        };
        Ok(Self { location, oid_len })
    }

    pub fn resolve(&self, reference: &str) -> Result<String, GitError> {
        let name = if reference == "HEAD" {
            let path = self.location.join("HEAD");
            regular(&path, true, 4096)?;
            let mut data = Vec::new();
            fs::File::open(path)
                .and_then(|f| f.take(4097).read_to_end(&mut data))
                .map_err(|_| GitError::RefUnavailable)?;
            if data.len() > 4096 {
                return Err(GitError::Limit);
            }
            let head = normalized_line(&data).ok_or(GitError::RefUnavailable)?;
            if let Some(full) = head.strip_prefix("ref: ") {
                self.ref_oid(full).map_err(|e| {
                    if e == GitError::InvalidRef {
                        GitError::RefUnavailable
                    } else {
                        e
                    }
                })?
            } else if oid(head, self.oid_len) {
                head.to_owned()
            } else {
                return Err(GitError::RefUnavailable);
            }
        } else if oid(reference, self.oid_len) {
            reference.to_owned()
        } else {
            self.ref_oid(reference)?
        };
        let mut cmd = git(&self.location);
        cmd.args(["rev-parse", "--verify", "--end-of-options"])
            .arg(format!("{name}^{{commit}}"));
        let (status, number) = git_output(cmd, 128)?;
        let name = normalized_line(&number).filter(|x| oid(x, self.oid_len));
        match (status.success(), name) {
            (true, Some(name)) => Ok(name.to_owned()),
            _ => Err(GitError::RefUnavailable),
        }
    }

    fn ref_oid(&self, full: &str) -> Result<String, GitError> {
        if !permitted_ref(full) {
            return Err(GitError::InvalidRef);
        }
        // HEAD itself is handled above. A named symbolic ref could redirect this lookup
        // into hidden or otherwise unsupported namespaces.
        let mut sym = git(&self.location);
        sym.args(["symbolic-ref", "--quiet", "--no-recurse"])
            .arg(full);
        let (sym_status, _) = git_output(sym, 4096)?;
        if sym_status.code() != Some(1) {
            return Err(GitError::RefUnavailable);
        }

        let mut exact = git(&self.location);
        exact.args(["show-ref", "--verify", "--hash"]).arg(full);
        let (status, identifier) = git_output(exact, 128)?;
        let name = normalized_line(&identifier).filter(|x| oid(x, self.oid_len));
        match (status.success(), name) {
            (true, Some(name)) => Ok(name.to_owned()),
            _ => Err(GitError::RefUnavailable),
        }
    }

    fn entry(&self, commit: &str, path: &str) -> Result<Option<(EntryKind, String)>, GitError> {
        if !oid(commit, self.oid_len) {
            return Err(GitError::InvalidRef);
        }
        if !permitted_path(path) {
            return Err(GitError::InvalidPath);
        }
        let mut cmd = git(&self.location);
        cmd.args(["ls-tree", "--full-tree", "-z", commit, "--", path]);
        let (status, listing) = git_output(cmd, 8192)?;
        if !status.success() {
            return Err(GitError::Lookup);
        }
        parse_entry(&listing, path, self.oid_len)
            .map(|entry| entry.map(|(kind, name)| (kind, name.to_owned())))
    }

    pub fn directory(&self, commit: &str, directory: &str) -> Result<Directory, GitError> {
        if !oid(commit, self.oid_len) {
            return Err(GitError::InvalidRef);
        }
        if directory == "." {
            return Ok(Directory::Tree);
        }
        Ok(match self.entry(commit, directory)? {
            Some((EntryKind::Tree, _)) => Directory::Tree,
            Some(_) => Directory::Unsupported,
            None => Directory::Missing,
        })
    }

    pub fn document(&self, commit: &str, path: &str, prefix_limit: usize) -> Result<Doc, GitError> {
        self.document_with_fallbacks(commit, path, prefix_limit, &crate::projection::FallbackNames::default())
    }

    pub fn document_with_fallbacks(
        &self,
        commit: &str,
        path: &str,
        prefix_limit: usize,
        fallbacks: &crate::projection::FallbackNames,
    ) -> Result<Doc, GitError> {
        let leaf = path.rsplit('/').next();
        if !matches!(leaf, Some("AGENTS.md" | "AGENTS.override.md"))
            && !leaf.is_some_and(|leaf| fallbacks.as_slice().iter().any(|name| name == leaf))
        {
            return Err(GitError::InvalidPath);
        }
        if prefix_limit > MAX_PREFIX_BYTES {
            return Err(GitError::Limit);
        }
        let object_id = match self.entry(commit, path)? {
            Some((EntryKind::Regular, entry)) => entry,
            Some((EntryKind::Unsupported, _)) => return Ok(Doc::Unsupported),
            Some((EntryKind::Tree, _)) | None => return Ok(Doc::Missing),
        };
        let mut cmd = git(&self.location);
        cmd.args(["cat-file", "-s", &object_id]);
        let (status, raw_size) = git_output(cmd, 128)?;
        let Some(size) = normalized_line(&raw_size)
            .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|s| s.parse::<u64>().ok())
        else {
            return Err(GitError::Lookup);
        };
        if !status.success() {
            return Err(GitError::Lookup);
        }
        if size > MAX_BLOB_BYTES as u64 {
            return Ok(Doc::Unsupported);
        }
        let size_bytes = size as usize;
        let prefix = if prefix_limit == 0 || size_bytes == 0 {
            Vec::new()
        } else {
            // Use only blob bytes; no filters, diff drivers, filesystem paths or text conversion.
            let mut cmd = git(&self.location);
            cmd.args(["cat-file", "blob", &object_id]);
            let (status, mut bytes) = git_output(cmd, size_bytes)?;
            if !status.success() || bytes.len() != size_bytes {
                return Err(GitError::Lookup);
            }
            bytes.truncate(prefix_limit);
            bytes
        };
        Ok(Doc::Regular {
            object_id,
            size_bytes,
            prefix,
        })
    }
}

#[cfg(test)]
#[path = "git_tests.rs"]
mod tests;
