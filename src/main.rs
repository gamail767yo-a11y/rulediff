use rulediff::git::GitRepo;
use rulediff::model::{Report, Snapshot, State};
use rulediff::projection::{compare, directory_chain, project_with_fallbacks, FallbackNames, DEFAULT_BUDGET, MAX_BUDGET};
use rulediff::report::render_with_fallbacks;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

const HELP: &str = "\
RuleDiff — compare committed project instruction selection offline.

Usage:
  rulediff compare --repo PATH --base REF --candidate REF --directory REL [--fallback NAME]... [--budget N] [--format text|json|html] [--check-budget | --check-visible-drift]
  rulediff --help
  rulediff --version

Use . for the repository root and refs/heads/ or refs/tags/ for named Git refs.
Optional --fallback NAME can be repeated in priority order (up to eight plain Markdown basenames).\nDefault cumulative budget: 32768 bytes. Maximum: 1048576 bytes.
Exit 0 means a report was produced, not that runtime instructions were verified.
With --check-budget: 1 means candidate bytes were clipped or skipped; 3 means an incomplete candidate.
With --check-visible-drift: 1 means visible projected instruction content changed; 3 means either projection is incomplete.
The two gates are mutually exclusive. Neither verifies runtime loading or obedience.
";

struct Options {
    repo: PathBuf,
    base: String,
    candidate: String,
    directory: String,
    budget: usize,
    format: String,
    check_budget: bool,
    check_visible_drift: bool,
    fallbacks: FallbackNames,
}

impl Options {
    fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Self, &'static str> {
        const INVALID: &str = "invalid arguments; use --help";
        let mut args = args.into_iter();
        if args.next().as_deref() != Some("compare".as_ref()) {
            return Err(INVALID);
        }
        let mut pairs = BTreeMap::<String, OsString>::new();
        let mut check_budget = false;
        let mut check_visible_drift = false;
        let mut fallbacks = FallbackNames::default();
        while let Some(flag) = args.next() {
            let flag = flag.into_string().map_err(|_| INVALID)?;
            if flag == "--check-budget" {
                if check_budget || check_visible_drift {
                    return Err(INVALID);
                }
                check_budget = true;
                continue;
            }
            if flag == "--check-visible-drift" {
                if check_budget || check_visible_drift {
                    return Err(INVALID);
                }
                check_visible_drift = true;
                continue;
            }
            if flag == "--fallback" {
                fallbacks.push(args.next().ok_or(INVALID)?.into_string().map_err(|_| INVALID)?)?;
                continue;
            }
            if !matches!(
                flag.as_str(),
                "--repo" | "--base" | "--candidate" | "--directory" | "--budget" | "--format"
            ) {
                return Err(INVALID);
            }
            let value = args.next().ok_or(INVALID)?;
            if value.is_empty()
                || value.to_str().is_some_and(|s| s.starts_with("--"))
                || pairs.insert(flag, value).is_some()
            {
                return Err(INVALID);
            }
        }
        let repo = PathBuf::from(pairs.remove("--repo").ok_or(INVALID)?);
        let mut required = |key: &str| {
            pairs
                .remove(key)
                .ok_or(INVALID)?
                .into_string()
                .map_err(|_| INVALID)
        };
        let base = required("--base")?;
        let candidate = required("--candidate")?;
        let directory = required("--directory")?;
        let budget = if let Some(raw) = pairs.remove("--budget") {
            let raw = raw.into_string().map_err(|_| INVALID)?;
            if raw.len() > 7 || !raw.bytes().all(|b| b.is_ascii_digit()) {
                return Err(INVALID);
            }
            raw.parse::<usize>()
                .ok()
                .filter(|&b| b <= MAX_BUDGET)
                .ok_or(INVALID)?
        } else {
            DEFAULT_BUDGET
        };
        let format = match pairs.remove("--format") {
            Some(raw) => raw.into_string().map_err(|_| INVALID)?,
            None => String::from("text"),
        };
        if !matches!(format.as_str(), "text" | "json" | "html") {
            return Err(INVALID);
        }
        Ok(Self {
            repo,
            base,
            candidate,
            directory,
            budget,
            format,
            check_budget,
            check_visible_drift,
            fallbacks,
        })
    }
}

fn check_candidate_budget(candidate: &Snapshot) -> u8 {
    if !candidate.complete {
        let _ = writeln!(
            io::stderr(),
            "rulediff: candidate budget check is inconclusive"
        );
        return 3;
    }
    let lost_paths = candidate
        .rows
        .iter()
        .filter(|row| {
            row.truncated
                || (row.state == State::BudgetExhausted && row.size_bytes.is_some_and(|n| n > 0))
        })
        .count();
    if lost_paths > 0 {
        let _ = writeln!(
            io::stderr(),
            "rulediff: candidate budget clipped or skipped bytes in {lost_paths} selected file(s)"
        );
        return 1;
    }
    0
}

fn check_visible_drift(report: &Report) -> u8 {
    // A partially observed change does not establish a full-scope verdict.
    // Defensively treat any unknown visible comparison as inconclusive.
    if !report.complete
        || report
            .changes
            .iter()
            .any(|change| change.visible_prefix_changed.is_none())
    {
        let _ = writeln!(io::stderr(), "rulediff: visible drift check is inconclusive");
        return 3;
    }
    let changed = report
        .changes
        .iter()
        .filter(|change| change.visible_prefix_changed == Some(true))
        .count();
    if changed > 0 {
        let _ = writeln!(
            io::stderr(),
            "rulediff: visible projected instructions changed in {changed} directory level(s)"
        );
        return 1;
    }
    0
}

fn run(opts: Options) -> Result<u8, &'static str> {
    let directories = directory_chain(&opts.directory)?;
    let repo = GitRepo::open(&opts.repo)
        .map_err(|_| "repository is not a supported local Git checkout")?;
    let base = repo
        .resolve(&opts.base)
        .map_err(|_| "could not resolve the requested baseline commit")?;
    let candidate = repo
        .resolve(&opts.candidate)
        .map_err(|_| "could not resolve the requested candidate commit")?;
    let inspect = |commit: &str| {
        project_with_fallbacks(
            &directories,
            opts.budget,
            &opts.fallbacks,
            |directory| repo.directory(commit, directory),
            |path, limit| repo.document_with_fallbacks(commit, path, limit, &opts.fallbacks),
        )
        .map_err(|_| "could not inspect the committed instruction paths")
    };
    let base = inspect(&base)?;
    let candidate = inspect(&candidate)?;
    let result = compare(opts.directory, opts.budget, base, candidate);
    let rendered = render_with_fallbacks(&result, &opts.format, &opts.fallbacks)?;
    io::stdout()
        .lock()
        .write_all(rendered.as_bytes())
        .map_err(|_| "could not write the report")?;
    Ok(if opts.check_budget {
        check_candidate_budget(&result.candidate)
    } else if opts.check_visible_drift {
        check_visible_drift(&result)
    } else {
        0
    })
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args == ["--help"] || args == ["-h"] {
        let _ = io::stdout().write_all(HELP.as_bytes());
        return ExitCode::SUCCESS;
    }
    if args == ["--version"] {
        let _ = writeln!(io::stdout(), "rulediff {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    match Options::parse(args).and_then(run) {
        Ok(code) => ExitCode::from(code),
        Err(reason) => {
            let _ = writeln!(io::stderr(), "rulediff: {reason}");
            ExitCode::from(2)
        }
    }
}
