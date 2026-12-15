use libpado::*;
use proptest::prelude::*;
use std::fs;
use std::path::PathBuf;
use tempfile::TempDir;

#[test]
fn test_empty_directory_and_nonexistent_start() {
    let tmp = TempDir::new().unwrap();
    assert!(!is_project_root(tmp.path()));
    assert!(detect_project_types(tmp.path()).is_empty());
    assert_eq!(detect_project_type(tmp.path()), ProjectType::Unknown);
    assert_eq!(BuildSystem::detect(tmp.path()), BuildSystem::Unknown);
    assert!(!detect_monorepo(tmp.path()));

    let missing = tmp.path().join("does-not-exist/nested");
    assert!(find_project_root(&missing).is_err());
}

#[test]
fn test_paths_with_spaces_quotes_and_unicode() {
    let tmp = TempDir::new().unwrap();
    let tricky = tmp.path().join("my 'quoted' & 파도 🌊 project");
    let nested = tricky.join("sub dir").join("deep");
    fs::create_dir_all(&nested).unwrap();
    fs::write(tricky.join("Cargo.toml"), "[package]\nname = \"tricky\"\n").unwrap();

    let found = find_project_root(&nested).unwrap();
    assert_eq!(
        found.canonicalize().unwrap(),
        tricky.canonicalize().unwrap()
    );
    let info = get_project_info(&nested).unwrap();
    assert!(info.project_types.contains(&ProjectType::Rust));
}

#[test]
fn test_deeply_nested_monorepo_and_subprojects() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("mono");
    let crate_a = root.join("crates").join("alpha");
    let crate_b = root.join("crates").join("beta");
    fs::create_dir_all(&crate_a).unwrap();
    fs::create_dir_all(&crate_b).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/*\"]\n",
    )
    .unwrap();
    fs::write(crate_a.join("Cargo.toml"), "[package]\nname = \"alpha\"\n").unwrap();
    fs::write(crate_b.join("Cargo.toml"), "[package]\nname = \"beta\"\n").unwrap();

    let info = get_project_info(&crate_a).unwrap();
    // Closest root from crate_a is crate_a itself (Projectile semantics)
    assert_eq!(
        info.root.canonicalize().unwrap(),
        crate_a.canonicalize().unwrap()
    );

    // From monorepo root, detects monorepo and subprojects
    let mono_info = get_project_info(&root).unwrap();
    assert!(mono_info.monorepo);
    assert!(mono_info.subprojects.len() >= 2);
}

#[test]
fn test_custom_markers_trailing_slash_glob_and_subpath() {
    let tmp = TempDir::new().unwrap();

    let dir_marker = tmp.path().join("dir-marker");
    fs::create_dir_all(dir_marker.join(".myvcs")).unwrap();
    assert!(is_project_root_with_markers(
        &dir_marker,
        &[".myvcs/".to_string()]
    ));

    let glob_marker = tmp.path().join("glob-marker");
    fs::create_dir_all(&glob_marker).unwrap();
    fs::write(glob_marker.join("service.pado"), "").unwrap();
    assert!(is_project_root_with_markers(
        &glob_marker,
        &["*.pado".to_string()]
    ));

    let subpath_marker = tmp.path().join("subpath-marker");
    fs::create_dir_all(subpath_marker.join("config")).unwrap();
    fs::write(subpath_marker.join("config/marker.yml"), "").unwrap();
    assert!(is_project_root_with_markers(
        &subpath_marker,
        &["config/marker.yml".to_string()]
    ));
}

#[cfg(unix)]
#[test]
fn test_symlinks_and_broken_symlinks() {
    use std::os::unix::fs::symlink;

    let tmp = TempDir::new().unwrap();
    let real_proj = tmp.path().join("real-proj");
    fs::create_dir_all(real_proj.join("src")).unwrap();
    fs::write(real_proj.join("Cargo.toml"), "").unwrap();
    // Broken symlink inside project dir should not crash detection
    symlink(
        tmp.path().join("nonexistent-target"),
        real_proj.join("broken-link"),
    )
    .unwrap();

    let link_proj = tmp.path().join("link-proj");
    symlink(&real_proj, &link_proj).unwrap();

    assert!(is_project_root(&link_proj));
    let found = find_project_root(&link_proj.join("src")).unwrap();
    assert_eq!(found, link_proj);
    assert!(detect_project_types(&real_proj).contains(&ProjectType::Rust));
}

proptest! {
    #[test]
    fn fuzz_contains_project_file_with_arbitrary_markers(
        markers in prop::collection::vec(".*", 0..16),
        filename in "[a-zA-Z0-9._-]{1,20}"
    ) {
        let tmp = TempDir::new().unwrap();
        let _ = fs::write(tmp.path().join(filename), "");
        let res = contains_project_file_with_markers(tmp.path(), &markers);
        prop_assert!(res.is_ok());

        let types = detect_project_types(tmp.path());
        prop_assert!(types.iter().all(|t| !t.as_str().is_empty()));
    }

    #[test]
    fn fuzz_find_project_root_never_panics_on_relative_or_deep(
        segments in prop::collection::vec("[a-zA-Z0-9_-]{1,8}", 1..6)
    ) {
        let mut p = PathBuf::from("/nonexistent_pado_test_root");
        for seg in segments {
            p.push(seg);
        }
        let res = find_project_root(&p);
        prop_assert!(res.is_err());
    }
}
