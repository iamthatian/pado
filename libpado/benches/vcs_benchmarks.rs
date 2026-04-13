use std::fs;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::process::Command;

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use libpado::{StatusOptions, Vcs, vcs};
use tempfile::TempDir;

fn init_sample_git_repo(dir: &Path, commits: usize) {
    fs::create_dir_all(dir.join("src")).unwrap();
    let run = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "Bench")
            .env("GIT_AUTHOR_EMAIL", "bench@example.com")
            .env("GIT_COMMITTER_NAME", "Bench")
            .env("GIT_COMMITTER_EMAIL", "bench@example.com")
            .output()
            .expect("git must be installed to run VCS benchmarks");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };

    run(&["init", "-b", "main"]);
    run(&["config", "user.name", "Bench"]);
    run(&["config", "user.email", "bench@example.com"]);
    run(&[
        "remote",
        "add",
        "origin",
        "https://example.com/org/repo.git",
    ]);

    for i in 0..commits {
        fs::write(
            dir.join("src/lib.rs"),
            format!("pub fn rev() -> usize {{ {i} }}\n"),
        )
        .unwrap();
        run(&["add", "src/lib.rs"]);
        run(&["commit", "-m", &format!("commit {i}")]);
    }
}

/// Copies a template git repository N times so creating 100 or 1,000 repos is fast.
fn copy_dir_recursive(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let ty = entry.file_type().unwrap();
        let target = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn setup_repos(count: usize, commits: usize) -> (TempDir, Vec<PathBuf>) {
    let tmp = TempDir::new().unwrap();
    let template = tmp.path().join("template");
    init_sample_git_repo(&template, commits);

    let mut repos = Vec::with_capacity(count);
    for i in 0..count {
        let repo = tmp.path().join(format!("repo-{i:04}"));
        copy_dir_recursive(&template, &repo);
        repos.push(repo);
    }
    (tmp, repos)
}

fn bench_vcs_scaling(c: &mut Criterion) {
    let (_tmp_1, repos_1) = setup_repos(1, 10);
    let (_tmp_100, repos_100) = setup_repos(100, 5);
    let (_tmp_1000, repos_1000) = setup_repos(1000, 2);

    let suites: [(&str, &[PathBuf]); 3] = [
        ("1_repo", &repos_1),
        ("100_repos", &repos_100),
        ("1000_repos", &repos_1000),
    ];

    // 1. Marker detection only (what pado discovery does)
    let mut detect_group = c.benchmark_group("vcs_detect");
    for (label, repos) in suites {
        detect_group.bench_with_input(BenchmarkId::from_parameter(label), repos, |b, repos| {
            b.iter(|| {
                for repo in repos {
                    black_box(vcs::detect(black_box(repo)));
                }
            });
        });
    }
    detect_group.finish();

    // 2. Cheap Git metadata (revision + HEAD timestamp + remote URL, no rev-walk)
    let mut meta_group = c.benchmark_group("vcs_git_metadata");
    for (label, repos) in suites {
        meta_group.bench_with_input(BenchmarkId::from_parameter(label), repos, |b, repos| {
            b.iter(|| {
                for repo in repos {
                    black_box(vcs::inspect_metadata_for(black_box(repo), Vcs::Git).unwrap());
                }
            });
        });
    }
    meta_group.finish();

    // 3. Opt-in tracked dirty status (skips untracked dirwalk)
    let mut dirty_group = c.benchmark_group("vcs_git_status_tracked");
    dirty_group.sample_size(20);
    for (label, repos) in &suites[..2] {
        dirty_group.bench_with_input(BenchmarkId::from_parameter(label), repos, |b, repos| {
            b.iter(|| {
                for repo in *repos {
                    black_box(
                        vcs::inspect_status_for(
                            black_box(repo),
                            Vcs::Git,
                            StatusOptions {
                                include_untracked: false,
                            },
                        )
                        .unwrap(),
                    );
                }
            });
        });
    }
    dirty_group.finish();

    // 4. Opt-in full status (tracked + untracked dirwalk) & history traversal on 1 and 100 repos
    let mut heavy_group = c.benchmark_group("vcs_git_opt_in_heavy");
    heavy_group.sample_size(20);
    for (label, repos) in &suites[..2] {
        heavy_group.bench_with_input(
            BenchmarkId::new("status_untracked", label),
            repos,
            |b, repos| {
                b.iter(|| {
                    for repo in *repos {
                        black_box(
                            vcs::inspect_status_for(
                                black_box(repo),
                                Vcs::Git,
                                StatusOptions {
                                    include_untracked: true,
                                },
                            )
                            .unwrap(),
                        );
                    }
                });
            },
        );
        heavy_group.bench_with_input(BenchmarkId::new("history", label), repos, |b, repos| {
            b.iter(|| {
                for repo in *repos {
                    black_box(vcs::inspect_history_for(black_box(repo), Vcs::Git).unwrap());
                }
            });
        });
    }
    heavy_group.finish();
}

criterion_group!(benches, bench_vcs_scaling);
criterion_main!(benches);
