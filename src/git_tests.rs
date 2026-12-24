use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);
impl Fixture {
    fn new(format: &str) -> Self {
        // Canonicalize only the Unix test harness's own temporary parent.
        // macOS exposes /var as a symlink; real checkout paths remain subject
        // to the original no-symlink policy. Keep native Windows paths intact.
        let system_tmp = std::env::temp_dir();
        #[cfg(unix)]
        let system_tmp = system_tmp.canonicalize().expect("physical temp directory");
        let dir = system_tmp.join(format!(
            "rulediff-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let fixture = Self(dir);
        fixture.git(&[
            "init",
            "-q",
            "--initial-branch=main",
            &format!("--object-format={format}"),
        ]);
        fixture
    }

    fn git(&self, commands: &[&str]) -> String {
        let mut cmd = Command::new("git");
        cmd.env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", null_path())
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_AUTHOR_NAME", "Synthetic")
            .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
            .env("GIT_COMMITTER_NAME", "Synthetic")
            .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
            .env("GIT_AUTHOR_DATE", "2000-01-01T00:00:00Z")
            .env("GIT_COMMITTER_DATE", "2000-01-01T00:00:00Z")
            .current_dir(&self.0)
            .args(["-c", "commit.gpgSign=false", "-c", "tag.gpgSign=false"])
            .args(commands);
        let (status, output) = git_output(cmd, 2048).unwrap();
        assert!(status.success(), "fixture command failed: {}", commands[0]);
        String::from_utf8(output).unwrap().trim_end().to_owned()
    }

    fn file(&self, path: &str, body: &[u8]) {
        let target = self.0.join(path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, body).unwrap();
    }

    fn snapshot(&self, marker: &str) -> String {
        self.git(&["add", "--all"]);
        self.commit(marker)
    }

    fn commit(&self, marker: &str) -> String {
        self.git(&["commit", "-q", "--allow-empty", "-m", marker]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn repo(&self) -> GitRepo {
        GitRepo::open(&self.0).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn git_ref_grammar_disallows_reflog_expressions_and_path_suffixes() {
    for invalid in [
        "HEAD@{0}",
        "refs/heads/main:private",
        "refs/tags/v1^",
        "refs/codex/turn-diffs/1",
    ] {
        assert!(!permitted_ref(invalid));
    }
}

#[test]
fn git_ref_grammar_validates_exact_families_and_components() {
    assert!(permitted_ref("refs/heads/rust/team-next"));
    assert!(permitted_ref("refs/tags/v2.1.0"));
    for invalid in [
        "refs/heads/",
        "refs/heads/a//b",
        "refs/tags/..x",
        "refs/heads/x.lock",
        "refs/tags/a.",
    ] {
        assert!(!permitted_ref(invalid));
    }
}

#[test]
fn snapshot_path_does_not_allow_hidden_or_traversing_components() {
    for invalid in [
        "",
        "/etc/AGENTS.md",
        "./AGENTS.md",
        "a/../AGENTS.md",
        ".codex/AGENTS.md",
        "a/.git/AGENTS.md",
        "a\\AGENTS.md",
        "a//AGENTS.md",
    ] {
        assert!(!permitted_path(invalid));
    }
    assert!(permitted_path(
        "team docs/настройки/[literal]/AGENTS.override.md"
    ));
}

#[test]
fn parser_does_not_treat_two_records_as_one_requested_document() {
    let id = "a".repeat(40);
    let twice = format!("100644 blob {id}\tAGENTS.md\0100644 blob {id}\tAGENTS.md\0");
    assert_eq!(
        parse_entry(twice.as_bytes(), "AGENTS.md", 40),
        Err(GitError::Lookup)
    );
}

#[test]
fn parser_demands_exact_expected_path_and_nul_terminator() {
    let id = "a".repeat(40);
    let lack_nul = format!("100644 blob {id}\tdocs/AGENTS.md");
    let different = format!("100644 blob {id}\tother/AGENTS.md\0");
    assert_eq!(
        parse_entry(lack_nul.as_bytes(), "docs/AGENTS.md", 40),
        Err(GitError::Lookup)
    );
    assert_eq!(
        parse_entry(different.as_bytes(), "docs/AGENTS.md", 40),
        Err(GitError::Lookup)
    );
}

#[test]
fn parser_does_not_coerce_an_inconsistent_type_and_mode() {
    let id = "a".repeat(40);
    let invalid = format!("100644 tree {id}\tAGENTS.md\0");
    assert_eq!(
        parse_entry(invalid.as_bytes(), "AGENTS.md", 40),
        Err(GitError::Lookup)
    );
}

#[test]
fn native_open_does_not_discover_a_repository_from_a_subdirectory() {
    let f = Fixture::new("sha1");
    f.file("nested/fixture.txt", b"synthetic");
    assert!(matches!(
        GitRepo::open(&f.0.join("nested")),
        Err(GitError::Repository)
    ));
}

#[test]
fn native_gitdir_file_redirect_is_unsupported_without_reading_it() {
    let f = Fixture::new("sha1");
    let dir = f.0.join("other");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join(".git"), b"gitdir: /synthetic-unavailable-target\n").unwrap();
    assert!(matches!(GitRepo::open(&dir), Err(GitError::Repository)));
}

#[test]
#[cfg(unix)]
fn native_repo_root_links_are_never_followed() {
    let f = Fixture::new("sha1");
    let alias = f.0.join("repository-alias");
    std::os::unix::fs::symlink(&f.0, &alias).unwrap();
    assert!(matches!(GitRepo::open(&alias), Err(GitError::Repository)));
}

#[test]
fn native_includes_are_detected_without_opening_their_targets() {
    let f = Fixture::new("sha1");
    let path = f.0.join(".git/config");
    let mut data = fs::read(&path).unwrap();
    data.extend_from_slice(
        b"\n[includeIf \"gitdir:/never-read/\"]\npath = /synthetic-unavailable-target\n",
    );
    fs::write(path, data).unwrap();
    let err = GitRepo::open(&f.0).unwrap_err();
    assert_eq!(err, GitError::UnsafeMetadata);
    assert!(!err.to_string().contains("synthetic-unavailable-target"));
}

#[test]
fn native_alternate_object_store_is_not_opened() {
    let f = Fixture::new("sha1");
    fs::write(
        f.0.join(".git/objects/info/alternates"),
        b"/synthetic-unavailable-target\n",
    )
    .unwrap();
    assert!(matches!(GitRepo::open(&f.0), Err(GitError::UnsafeMetadata)));
}

#[test]
#[cfg(unix)]
fn native_link_inside_object_store_is_unsupported() {
    let f = Fixture::new("sha1");
    std::os::unix::fs::symlink(
        "/synthetic-unavailable-target",
        f.0.join(".git/objects/ignored-link"),
    )
    .unwrap();
    assert!(matches!(GitRepo::open(&f.0), Err(GitError::UnsafeMetadata)));
}

#[test]
fn native_named_head_and_exact_branch_snapshot_agree() {
    let f = Fixture::new("sha1");
    let tip = f.commit("initial-fixture");
    let r = f.repo();
    assert_eq!(r.resolve("HEAD"), Ok(tip.clone()));
    assert_eq!(r.resolve("refs/heads/main"), Ok(tip));
}

#[test]
fn native_detached_head_is_a_supported_explicit_local_reference() {
    let f = Fixture::new("sha1");
    let tip = f.commit("initial-fixture");
    fs::write(f.0.join(".git/HEAD"), format!("{tip}\n")).unwrap();
    assert_eq!(f.repo().resolve("HEAD"), Ok(tip));
}

#[test]
fn native_annotated_tag_peels_to_a_commit() {
    let f = Fixture::new("sha1");
    let tip = f.commit("initial-fixture");
    f.git(&["tag", "-a", "v1", "-m", "synthetic"]);
    assert_eq!(f.repo().resolve("refs/tags/v1"), Ok(tip));
}

#[test]
fn native_named_ref_must_exist_exactly_not_as_dwim_tag_fallback() {
    let f = Fixture::new("sha1");
    let tip = f.commit("initial-fixture");
    f.git(&["update-ref", "refs/tags/refs/heads/absent", &tip]);
    assert_eq!(
        f.repo().resolve("refs/heads/absent"),
        Err(GitError::RefUnavailable)
    );
}

#[test]
fn native_symbolic_named_ref_cannot_redirect_to_another_namespace() {
    let f = Fixture::new("sha1");
    let tip = f.commit("initial-fixture");
    f.git(&["update-ref", "refs/internal/fixture", &tip]);
    f.git(&[
        "symbolic-ref",
        "refs/heads/redirected",
        "refs/internal/fixture",
    ]);
    assert_eq!(
        f.repo().resolve("refs/heads/redirected"),
        Err(GitError::RefUnavailable)
    );
}

#[test]
fn native_sha256_snapshot_uses_full_object_ids() {
    let f = Fixture::new("sha256");
    f.file("AGENTS.md", b"synthetic rule");
    let tip = f.snapshot("initial-fixture");
    let r = f.repo();
    assert_eq!(tip.len(), 64);
    assert_eq!(r.resolve(&tip), Ok(tip.clone()));
    let Doc::Regular { object_id, .. } = r.document(&tip, "AGENTS.md", 2).unwrap() else {
        panic!("expected SHA-256 blob")
    };
    assert_eq!(object_id.len(), 64);
}

#[test]
fn native_noncommit_object_cannot_be_used_as_a_comparison_ref() {
    let f = Fixture::new("sha1");
    f.commit("initial-fixture");
    let tree = f.git(&["rev-parse", "HEAD^{tree}"]);
    assert_eq!(f.repo().resolve(&tree), Err(GitError::RefUnavailable));
}

#[test]
fn native_empty_file_is_present_and_not_missing() {
    let f = Fixture::new("sha1");
    f.file("AGENTS.md", b"");
    let tip = f.snapshot("initial-fixture");
    let r = f.repo();
    assert!(matches!(r.document(&tip, "AGENTS.md", 10).unwrap(),
        Doc::Regular { size_bytes: 0, prefix, .. } if prefix.is_empty()));
    assert!(matches!(
        r.document(&tip, "AGENTS.override.md", 10),
        Ok(Doc::Missing)
    ));
}

#[test]
fn native_capped_prefix_preserves_binary_bytes_and_snapshot_size() {
    let f = Fixture::new("sha1");
    f.file("AGENTS.md", b"first\xff line");
    let tip = f.snapshot("initial-fixture");
    f.file("AGENTS.md", b"working-tree-only");
    let r = f.repo();
    assert!(matches!(r.document(&tip, "AGENTS.md", 6).unwrap(),
        Doc::Regular { size_bytes: 11, prefix, .. } if prefix == b"first\xff"));
    assert_eq!(
        fs::read(f.0.join("AGENTS.md")).unwrap(),
        b"working-tree-only"
    );
}

#[test]
fn native_literal_pathspec_handles_glob_characters() {
    let f = Fixture::new("sha1");
    f.file("docs/(guide)[x]/AGENTS.md", b"literal body");
    f.file("docs/(guide)x/AGENTS.md", b"other body");
    let tip = f.snapshot("initial-fixture");
    let r = f.repo();
    assert!(
        matches!(r.document(&tip, "docs/(guide)[x]/AGENTS.md", 100).unwrap(),
        Doc::Regular { prefix, .. } if prefix == b"literal body")
    );
}

#[test]
fn native_tree_named_agents_is_missing_as_a_rule_but_existing_as_a_directory() {
    let f = Fixture::new("sha1");
    f.file("AGENTS.md/fixture.txt", b"synthetic");
    let tip = f.snapshot("initial-fixture");
    let r = f.repo();
    assert!(matches!(
        r.document(&tip, "AGENTS.md", 10),
        Ok(Doc::Missing)
    ));
    assert!(matches!(
        r.directory(&tip, "AGENTS.md"),
        Ok(Directory::Tree)
    ));
}

#[test]
fn native_lookup_uses_a_distinct_result_for_nondirectory_and_missing() {
    let f = Fixture::new("sha1");
    f.file("regular", b"synthetic");
    let tip = f.snapshot("initial-fixture");
    let r = f.repo();
    assert!(matches!(r.directory(&tip, "."), Ok(Directory::Tree)));
    assert!(matches!(
        r.directory(&tip, "regular"),
        Ok(Directory::Unsupported)
    ));
    assert!(matches!(
        r.directory(&tip, "missing"),
        Ok(Directory::Missing)
    ));
}

#[test]
fn native_symlink_mode_is_unsupported_without_following_its_target() {
    let f = Fixture::new("sha1");
    f.file("external-target-fixture", b"/synthetic-unavailable-target");
    let oid = f.git(&["hash-object", "-w", "external-target-fixture"]);
    let indexinfo = format!("120000,{oid},AGENTS.md");
    f.git(&["update-index", "--add", "--cacheinfo", &indexinfo]);
    let tip = f.commit("symlink-file-mode-fixture");
    let r = f.repo();
    assert!(matches!(
        r.document(&tip, "AGENTS.md", 100),
        Ok(Doc::Unsupported)
    ));
    assert!(matches!(
        r.directory(&tip, "AGENTS.md"),
        Ok(Directory::Unsupported)
    ));
}

#[test]
fn native_gitlink_is_unsupported_not_equivalent_to_a_directory() {
    let f = Fixture::new("sha1");
    let first = f.commit("initial-fixture");
    let indexinfo = format!("160000,{first},child");
    f.git(&["update-index", "--add", "--cacheinfo", &indexinfo]);
    let tip = f.commit("gitlink-mode-fixture");
    assert!(matches!(
        f.repo().directory(&tip, "child"),
        Ok(Directory::Unsupported)
    ));
}

#[test]
fn native_executable_file_is_still_a_regular_snapshot_blob() {
    let f = Fixture::new("sha1");
    f.file("AGENTS.md", b"synthetic executable fixture");
    f.git(&["add", "AGENTS.md"]);
    f.git(&["update-index", "--chmod=+x", "AGENTS.md"]);
    let tip = f.commit("executable-mode-fixture");
    assert!(matches!(
        f.repo().document(&tip, "AGENTS.md", 2),
        Ok(Doc::Regular { .. })
    ));
}

#[test]
fn native_large_blob_is_unsupported_before_content_read() {
    let f = Fixture::new("sha1");
    f.file("AGENTS.md", &vec![b'x'; MAX_BLOB_BYTES + 1]);
    let tip = f.snapshot("big-fixture");
    assert!(matches!(
        f.repo().document(&tip, "AGENTS.md", 1),
        Ok(Doc::Unsupported)
    ));
}

#[test]
fn native_non_instruction_file_is_rejected_before_snapshot_access() {
    let f = Fixture::new("sha1");
    let tip = f.commit("initial-fixture");
    assert!(matches!(
        f.repo().document(&tip, "README.md", 1),
        Err(GitError::InvalidPath)
    ));
}
