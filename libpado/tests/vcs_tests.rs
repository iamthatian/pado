use std::fs;
#[cfg(feature = "vcs-git")]
use std::path::{Path, PathBuf};
#[cfg(feature = "vcs-git")]
use std::process::Command;

#[cfg(feature = "vcs-git")]
use libpado::StatusOptions;
use libpado::{
    Vcs, WorkspaceKind, detect_workspace_kind, find_workspace_root, inspect_project_root, vcs,
};
use tempfile::TempDir;

#[cfg(feature = "vcs-git")]
fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Alice")
        .env("GIT_AUTHOR_EMAIL", "alice@example.com")
        .env("GIT_COMMITTER_NAME", "Alice")
        .env("GIT_COMMITTER_EMAIL", "alice@example.com")
        .output()
        .expect("git binary must be available for git tests");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(feature = "vcs-git")]
fn init_git_repo(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-b", "main"]);
    git(dir, &["config", "user.name", "Alice"]);
    git(dir, &["config", "user.email", "alice@example.com"]);
}

#[test]
fn test_vcs_marker_detection_and_colocated_precedence() {
    let tmp = TempDir::new().unwrap();

    // Pure Git
    let git_dir = tmp.path().join("git-only");
    fs::create_dir_all(git_dir.join(".git")).unwrap();
    assert_eq!(vcs::detect(&git_dir), Some(Vcs::Git));

    // Pure Jujutsu
    let jj_dir = tmp.path().join("jj-only");
    fs::create_dir_all(jj_dir.join(".jj")).unwrap();
    assert_eq!(vcs::detect(&jj_dir), Some(Vcs::Jujutsu));

    // Colocated Jujutsu + Git -> Jujutsu wins
    let colocated = tmp.path().join("jj-colocated");
    fs::create_dir_all(colocated.join(".git")).unwrap();
    fs::create_dir_all(colocated.join(".jj")).unwrap();
    assert_eq!(vcs::detect(&colocated), Some(Vcs::Jujutsu));

    // Mercurial, Sapling, Fossil, Subversion
    let hg_dir = tmp.path().join("hg");
    fs::create_dir_all(hg_dir.join(".hg")).unwrap();
    assert_eq!(vcs::detect(&hg_dir), Some(Vcs::Mercurial));

    let sl_dir = tmp.path().join("sl");
    fs::create_dir_all(sl_dir.join(".sl")).unwrap();
    fs::create_dir_all(sl_dir.join(".git")).unwrap();
    assert_eq!(vcs::detect(&sl_dir), Some(Vcs::Sapling));

    let fossil_dir = tmp.path().join("fossil");
    fs::create_dir_all(&fossil_dir).unwrap();
    fs::write(fossil_dir.join(".fslckout"), "").unwrap();
    assert_eq!(vcs::detect(&fossil_dir), Some(Vcs::Fossil));

    let svn_dir = tmp.path().join("svn");
    fs::create_dir_all(svn_dir.join(".svn")).unwrap();
    assert_eq!(vcs::detect(&svn_dir), Some(Vcs::Subversion));

    // Nested subdirectory lookup via find_vcs_root
    let nested = colocated.join("crates").join("app").join("src");
    fs::create_dir_all(&nested).unwrap();
    assert_eq!(vcs::find_vcs_root(&nested), Some((colocated, Vcs::Jujutsu)));
}

#[test]
fn test_workspace_boundary_and_monorepo_for_non_git_vcs() {
    let tmp = TempDir::new().unwrap();
    let mono = tmp.path().join("jj-mono");
    let svc_a = mono.join("svc-a");
    let svc_b = mono.join("svc-b");
    fs::create_dir_all(mono.join(".jj")).unwrap();
    fs::create_dir_all(svc_a.join("src")).unwrap();
    fs::create_dir_all(svc_b.join("src")).unwrap();
    fs::write(svc_a.join("Cargo.toml"), "[package]\nname = \"svc-a\"\n").unwrap();
    fs::write(svc_b.join("package.json"), "{\"name\":\"svc-b\"}").unwrap();

    assert_eq!(
        detect_workspace_kind(&mono),
        Some(WorkspaceKind::VcsMonorepo)
    );
    assert_eq!(find_workspace_root(&svc_a.join("src")).unwrap(), mono);

    let info = inspect_project_root(&mono).unwrap();
    assert_eq!(info.vcs, Some(Vcs::Jujutsu));
    assert!(info.monorepo);
}

#[test]
fn test_marker_only_vcs_detected_as_project_root() {
    let tmp = TempDir::new().unwrap();
    for (name, marker, is_dir) in [
        ("plastic-game", ".plastic", true),
        ("p4-proj", ".p4config", false),
        ("got-proj", ".got", true),
        ("diversion-proj", ".diversion", true),
    ] {
        let dir = tmp.path().join(name);
        fs::create_dir_all(&dir).unwrap();
        if is_dir {
            fs::create_dir_all(dir.join(marker)).unwrap();
        } else {
            fs::write(dir.join(marker), "P4PORT=ssl:perforce:1666\n").unwrap();
        }
        assert!(
            libpado::is_project_root(&dir),
            "{name} with {marker} should be recognized as project root"
        );
    }
}

#[cfg(feature = "vcs-git")]
#[test]
fn test_git_unborn_branch_and_metadata() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("unborn");
    init_git_repo(&repo);
    git(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            "https://example.com/demo/unborn.git",
        ],
    );

    let meta = vcs::inspect_metadata(&repo).unwrap().unwrap();
    assert_eq!(meta.vcs, Vcs::Git);
    assert_eq!(meta.head_timestamp, None);
    assert_eq!(
        meta.remote_url.as_deref(),
        Some("https://example.com/demo/unborn.git")
    );
    match meta.revision.unwrap() {
        libpado::Revision::Git {
            branch,
            commit,
            detached,
        } => {
            assert_eq!(branch.as_deref(), Some("main"));
            assert_eq!(commit, None);
            assert!(!detached);
        }
        other => panic!("expected git revision, got {other:?}"),
    }

    let hist = vcs::inspect_history(&repo).unwrap().unwrap();
    assert_eq!(hist.total_commits, 0);
    assert!(hist.contributors.is_empty());
}

#[cfg(feature = "vcs-git")]
#[test]
fn test_git_metadata_status_history_detached_and_worktree() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("app");
    init_git_repo(&repo);
    git(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/duckonomy/pado.git",
        ],
    );

    fs::write(repo.join("README.md"), "# app\n").unwrap();
    git(&repo, &["add", "README.md"]);
    git(&repo, &["commit", "-m", "initial commit"]);

    fs::write(repo.join("lib.rs"), "pub fn x() -> i32 { 1 }\n").unwrap();
    git(&repo, &["add", "lib.rs"]);
    let bob_commit = Command::new("git")
        .args(["commit", "-m", "second commit"])
        .current_dir(&repo)
        .env("GIT_AUTHOR_NAME", "Bob")
        .env("GIT_AUTHOR_EMAIL", "bob@example.com")
        .env("GIT_COMMITTER_NAME", "Bob")
        .env("GIT_COMMITTER_EMAIL", "bob@example.com")
        .output()
        .unwrap();
    assert!(bob_commit.status.success());

    fs::write(repo.join("lib.rs"), "pub fn x() -> i32 { 2 }\n").unwrap();
    git(&repo, &["add", "lib.rs"]);
    git(&repo, &["commit", "-m", "third commit"]);

    // 1. Cheap metadata
    let meta = vcs::inspect_metadata(&repo).unwrap().unwrap();
    assert_eq!(meta.vcs, Vcs::Git);
    assert!(meta.head_timestamp.is_some());
    assert_eq!(
        meta.remote_url.as_deref(),
        Some("https://github.com/duckonomy/pado.git")
    );
    match meta.revision.as_ref().unwrap() {
        libpado::Revision::Git {
            branch,
            commit,
            detached,
        } => {
            assert_eq!(branch.as_deref(), Some("main"));
            assert!(commit.as_ref().is_some_and(|c| !c.is_empty()));
            assert!(!detached);
        }
        other => panic!("expected git revision, got {other:?}"),
    }

    // 2. Clean status (tracked-only and with-untracked)
    let clean_tracked = vcs::inspect_status(
        &repo,
        StatusOptions {
            include_untracked: false,
        },
    )
    .unwrap()
    .unwrap();
    assert!(!clean_tracked.tracked_dirty);
    assert_eq!(clean_tracked.has_untracked, None);
    assert!(!clean_tracked.is_dirty());

    let clean_full = vcs::inspect_status(
        &repo,
        StatusOptions {
            include_untracked: true,
        },
    )
    .unwrap()
    .unwrap();
    assert!(!clean_full.tracked_dirty);
    assert_eq!(clean_full.has_untracked, Some(false));

    // 3. Untracked file only -> tracked_dirty must remain false!
    fs::write(repo.join("scratch.txt"), "untracked\n").unwrap();
    let untracked_ignored = vcs::inspect_status(
        &repo,
        StatusOptions {
            include_untracked: false,
        },
    )
    .unwrap()
    .unwrap();
    assert!(!untracked_ignored.tracked_dirty);
    assert_eq!(untracked_ignored.has_untracked, None);

    let untracked_detected = vcs::inspect_status(
        &repo,
        StatusOptions {
            include_untracked: true,
        },
    )
    .unwrap()
    .unwrap();
    assert!(!untracked_detected.tracked_dirty);
    assert_eq!(untracked_detected.has_untracked, Some(true));
    assert!(untracked_detected.is_dirty());

    // 4. Tracked modification
    fs::write(repo.join("README.md"), "# app modified\n").unwrap();
    let dirty_tracked = vcs::inspect_status(
        &repo,
        StatusOptions {
            include_untracked: false,
        },
    )
    .unwrap()
    .unwrap();
    assert!(dirty_tracked.tracked_dirty);
    assert_eq!(dirty_tracked.has_untracked, None);

    let dirty_both = vcs::inspect_status(
        &repo,
        StatusOptions {
            include_untracked: true,
        },
    )
    .unwrap()
    .unwrap();
    assert!(dirty_both.tracked_dirty);
    assert_eq!(dirty_both.has_untracked, Some(true));

    // Restore working tree
    fs::remove_file(repo.join("scratch.txt")).unwrap();
    git(&repo, &["checkout", "--", "README.md"]);

    // 5. History stats
    let hist = vcs::inspect_history(&repo).unwrap().unwrap();
    assert_eq!(hist.total_commits, 3);
    assert_eq!(hist.contributors.len(), 2);
    assert_eq!(hist.contributors[0].name, "Alice");
    assert_eq!(hist.contributors[0].commits, 2);
    assert_eq!(hist.contributors[1].name, "Bob");
    assert_eq!(hist.contributors[1].commits, 1);

    // 6. Linked worktree
    let wt: PathBuf = tmp.path().join("app-wt");
    git(
        &repo,
        &["worktree", "add", "-b", "feature-wt", wt.to_str().unwrap()],
    );
    let wt_meta = vcs::inspect_metadata(&wt).unwrap().unwrap();
    match wt_meta.revision.unwrap() {
        libpado::Revision::Git {
            branch,
            commit,
            detached,
        } => {
            assert_eq!(branch.as_deref(), Some("feature-wt"));
            assert!(commit.is_some());
            assert!(!detached);
        }
        other => panic!("expected git revision in worktree, got {other:?}"),
    }

    // 7. Detached HEAD (both metadata AND history work)
    git(&repo, &["checkout", "--detach", "HEAD"]);
    let det_meta = vcs::inspect_metadata(&repo).unwrap().unwrap();
    match det_meta.revision.unwrap() {
        libpado::Revision::Git {
            branch,
            commit,
            detached,
        } => {
            assert_eq!(branch, None);
            assert!(commit.is_some());
            assert!(detached);
        }
        other => panic!("expected detached git revision, got {other:?}"),
    }
    let det_hist = vcs::inspect_history(&repo).unwrap().unwrap();
    assert_eq!(det_hist.total_commits, 3);
}
