use chrono::{Duration, Utc};
use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use pado::{ProjectList, QueryOptions, TrackedProject, is_excluded, query_projects};
use std::hint::black_box;
use std::path::{Path, PathBuf};

fn build_project_list(count: usize) -> ProjectList {
    let now = Utc::now();
    let mut list = ProjectList::new();
    let types = ["rust", "node", "python", "go", "zig"];
    for i in 0..count {
        let org = if i % 3 == 0 {
            "acme"
        } else if i % 3 == 1 {
            "core"
        } else {
            "labs"
        };
        let name = format!("service-{i}");
        let path = PathBuf::from(format!("/Users/dev/Code/{org}/{name}"));
        let key = path.to_string_lossy().to_string();
        list.projects.insert(
            key,
            TrackedProject {
                path,
                name,
                project_type: types[i % types.len()].to_string(),
                last_accessed: now - Duration::minutes((i % 500) as i64),
                access_count: (i % 50) + 1,
                starred: i % 10 == 0,
                rank: ((i % 50) + 1) as f64,
                tags: Vec::new(),
                project_group: None,
                checkout_role: None,
                worktree_name: None,
            },
        );
    }
    list
}

fn bench_frecency_score(c: &mut Criterion) {
    let now = Utc::now();
    let project = TrackedProject {
        path: PathBuf::from("/Users/dev/Code/acme/pado"),
        name: "pado".to_string(),
        project_type: "rust".to_string(),
        last_accessed: now - Duration::minutes(15),
        access_count: 42,
        starred: true,
        rank: 42.0,
        tags: Vec::new(),
        project_group: None,
        checkout_role: None,
        worktree_name: None,
    };

    c.bench_function("frecency_score", |b| {
        b.iter(|| black_box(&project).frecency_score(black_box(now)));
    });
}

fn bench_query_projects(c: &mut Criterion) {
    let now = Utc::now();
    let mut group = c.benchmark_group("query_projects");

    for size in [100usize, 1_000, 10_000] {
        let list = build_project_list(size);
        let opts = QueryOptions {
            keywords: vec!["acme".into(), "service-4".into()],
            exclude: Some(PathBuf::from("/Users/dev/Code/acme/service-0")),
            project_type: None,
            starred_only: false,
            ..Default::default()
        };

        group.bench_with_input(BenchmarkId::from_parameter(size), &size, |b, _| {
            b.iter(|| {
                let res = query_projects(black_box(&list), black_box(&opts), black_box(now));
                black_box(res.len())
            });
        });
    }
    group.finish();
}

fn bench_age_1000(c: &mut Criterion) {
    let base = build_project_list(1_000);
    c.bench_function("project_list_age_1000", |b| {
        b.iter_batched(
            || {
                let mut cloned = ProjectList::new();
                cloned.projects = base.projects.clone();
                cloned
            },
            |mut list| {
                list.age(black_box(5_000.0));
                black_box(list.projects.len())
            },
            criterion::BatchSize::SmallInput,
        );
    });
}

fn bench_is_excluded(c: &mut Criterion) {
    let patterns = vec![
        "~/scratch".to_string(),
        "**/node_modules/**".to_string(),
        "**/target/**".to_string(),
    ];
    let candidate = Path::new("/Users/dev/Code/acme/pado/src/main.rs");

    c.bench_function("is_excluded", |b| {
        b.iter(|| is_excluded(black_box(candidate), black_box(&patterns)));
    });
}

fn bench_add_or_bump(c: &mut Criterion) {
    let tmp = tempfile::TempDir::new().unwrap();
    let proj_dir = tmp.path().join("demo");
    std::fs::create_dir(&proj_dir).unwrap();
    std::fs::write(proj_dir.join("Cargo.toml"), "").unwrap();

    c.bench_function("project_list_add_or_bump", |b| {
        let mut list = ProjectList::new();
        b.iter(|| {
            list.add_or_bump(black_box(proj_dir.clone()), 1.0, 10_000.0)
                .unwrap();
        });
    });
}

criterion_group!(
    benches,
    bench_frecency_score,
    bench_query_projects,
    bench_add_or_bump,
    bench_age_1000,
    bench_is_excluded
);
criterion_main!(benches);
