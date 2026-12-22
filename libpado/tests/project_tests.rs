use libpado::*;
use std::fs;
use tempfile::TempDir;

#[test]
fn test_find_project_root_basic() {
    let temp_dir = TempDir::new().unwrap();
    let root = temp_dir.path();

    fs::write(root.join("Cargo.toml"), "").unwrap();

    let subdir = root.join("src").join("deep").join("nested");
    fs::create_dir_all(&subdir).unwrap();

    let found_root = find_project_root(&subdir).unwrap();
    assert_eq!(
        found_root.canonicalize().unwrap(),
        root.canonicalize().unwrap()
    );
}

#[test]
fn test_find_project_root_no_project() {
    let temp_dir = TempDir::new().unwrap();
    let path = temp_dir.path().join("not_a_project");
    fs::create_dir_all(&path).unwrap();

    let result = find_project_root(&path);
    assert!(result.is_err());
}

#[test]
fn test_find_project_root_different_markers() {
    let temp_dir = TempDir::new().unwrap();
    fs::create_dir(temp_dir.path().join(".git")).unwrap();
    let subdir = temp_dir.path().join("src");
    fs::create_dir(&subdir).unwrap();
    let found = find_project_root(&subdir).unwrap();
    assert_eq!(
        found.canonicalize().unwrap(),
        temp_dir.path().canonicalize().unwrap()
    );

    let temp_dir2 = TempDir::new().unwrap();
    fs::write(temp_dir2.path().join("package.json"), "{}").unwrap();
    let subdir2 = temp_dir2.path().join("src");
    fs::create_dir(&subdir2).unwrap();
    let found2 = find_project_root(&subdir2).unwrap();
    assert_eq!(
        found2.canonicalize().unwrap(),
        temp_dir2.path().canonicalize().unwrap()
    );
}

#[test]
fn test_find_project_root_nested_projects() {
    let temp_dir = TempDir::new().unwrap();
    let outer_root = temp_dir.path();
    let inner_root = outer_root.join("inner-project");

    fs::write(outer_root.join("Cargo.toml"), "[package]\nname = \"outer\"").unwrap();

    fs::create_dir(&inner_root).unwrap();
    fs::write(inner_root.join("package.json"), "{}").unwrap();

    let inner_subdir = inner_root.join("src");
    fs::create_dir(&inner_subdir).unwrap();

    let found = find_project_root(&inner_subdir).unwrap();
    assert_eq!(
        found.canonicalize().unwrap(),
        inner_root.canonicalize().unwrap()
    );
}

#[test]
fn test_find_project_root_with_projectile_marker() {
    let temp_dir = TempDir::new().unwrap();
    let root = temp_dir.path();

    fs::write(root.join(".projectile"), "").unwrap();

    let subdir = root.join("src");
    fs::create_dir(&subdir).unwrap();

    let found = find_project_root(&subdir).unwrap();
    assert_eq!(found.canonicalize().unwrap(), root.canonicalize().unwrap());
}

#[test]
fn test_is_project_root_true() {
    let temp_dir = TempDir::new().unwrap();
    fs::write(temp_dir.path().join("Cargo.toml"), "").unwrap();

    assert!(is_project_root(temp_dir.path()));
}

#[test]
fn test_is_project_root_false() {
    let temp_dir = TempDir::new().unwrap();
    assert!(!is_project_root(temp_dir.path()));
}

#[test]
fn test_is_project_root_git_directory() {
    let temp_dir = TempDir::new().unwrap();
    fs::create_dir(temp_dir.path().join(".git")).unwrap();

    assert!(is_project_root(temp_dir.path()));
}

#[test]
fn test_detect_project_type_rust() {
    let temp_dir = TempDir::new().unwrap();
    fs::write(temp_dir.path().join("Cargo.toml"), "").unwrap();

    let proj_type = detect_project_type(temp_dir.path());
    assert_eq!(proj_type, ProjectType::Rust);
}

#[test]
fn test_detect_project_type_node() {
    let temp_dir = TempDir::new().unwrap();
    fs::write(temp_dir.path().join("package.json"), "{}").unwrap();

    let proj_type = detect_project_type(temp_dir.path());
    assert_eq!(proj_type, ProjectType::Node);
}

#[test]
fn test_detect_project_type_python() {
    let temp_dir = TempDir::new().unwrap();
    fs::write(temp_dir.path().join("pyproject.toml"), "").unwrap();

    let proj_type = detect_project_type(temp_dir.path());
    assert_eq!(proj_type, ProjectType::Python);
}

#[test]
fn test_detect_project_type_go() {
    let temp_dir = TempDir::new().unwrap();
    fs::write(temp_dir.path().join("go.mod"), "").unwrap();

    let proj_type = detect_project_type(temp_dir.path());
    assert_eq!(proj_type, ProjectType::Go);
}

#[test]
fn test_detect_project_type_java() {
    let temp_dir = TempDir::new().unwrap();
    fs::write(temp_dir.path().join("pom.xml"), "").unwrap();

    let proj_type = detect_project_type(temp_dir.path());
    assert_eq!(proj_type, ProjectType::Java);
}

#[test]
fn test_detect_project_type_git_only() {
    let temp_dir = TempDir::new().unwrap();
    fs::create_dir(temp_dir.path().join(".git")).unwrap();

    let proj_type = detect_project_type(temp_dir.path());
    assert_eq!(proj_type, ProjectType::Git);
}

#[test]
fn test_detect_project_type_unknown() {
    let temp_dir = TempDir::new().unwrap();

    let proj_type = detect_project_type(temp_dir.path());
    assert_eq!(proj_type, ProjectType::Unknown);
}

#[test]
fn test_detect_project_type_python_uv() {
    let temp_dir = TempDir::new().unwrap();
    fs::write(temp_dir.path().join("uv.lock"), "").unwrap();

    let proj_type = detect_project_type(temp_dir.path());
    assert_eq!(proj_type, ProjectType::Python);
}

#[test]
fn test_detect_project_type_elixir() {
    let temp_dir = TempDir::new().unwrap();
    fs::write(temp_dir.path().join("mix.exs"), "").unwrap();

    let proj_type = detect_project_type(temp_dir.path());
    assert_eq!(proj_type, ProjectType::Elixir);
}

#[test]
fn test_detect_project_type_scala() {
    let temp_dir = TempDir::new().unwrap();
    fs::write(temp_dir.path().join("build.sbt"), "").unwrap();

    let proj_type = detect_project_type(temp_dir.path());
    assert_eq!(proj_type, ProjectType::Scala);
}

#[test]
fn test_detect_project_type_swift() {
    let temp_dir = TempDir::new().unwrap();
    fs::write(temp_dir.path().join("Package.swift"), "").unwrap();

    let proj_type = detect_project_type(temp_dir.path());
    assert_eq!(proj_type, ProjectType::Swift);
}

#[test]
fn test_detect_project_type_dotnet() {
    let temp_dir = TempDir::new().unwrap();
    fs::write(temp_dir.path().join("app.csproj"), "").unwrap();

    let proj_type = detect_project_type(temp_dir.path());
    assert_eq!(proj_type, ProjectType::Dotnet);
}

#[test]
fn test_detect_project_type_haskell_stack() {
    let temp_dir = TempDir::new().unwrap();
    fs::write(temp_dir.path().join("stack.yaml"), "").unwrap();

    let proj_type = detect_project_type(temp_dir.path());
    assert_eq!(proj_type, ProjectType::Haskell);
}

#[test]
fn test_detect_project_type_ocaml() {
    let temp_dir = TempDir::new().unwrap();
    fs::write(temp_dir.path().join("dune-project"), "").unwrap();

    let proj_type = detect_project_type(temp_dir.path());
    assert_eq!(proj_type, ProjectType::OCaml);
}

#[test]
fn test_detect_project_type_zig() {
    let temp_dir = TempDir::new().unwrap();
    fs::write(temp_dir.path().join("build.zig"), "").unwrap();

    let proj_type = detect_project_type(temp_dir.path());
    assert_eq!(proj_type, ProjectType::Zig);
}

#[test]
fn test_detect_project_type_terraform() {
    let temp_dir = TempDir::new().unwrap();
    fs::write(temp_dir.path().join("main.tf"), "").unwrap();

    let proj_type = detect_project_type(temp_dir.path());
    assert_eq!(proj_type, ProjectType::Terraform);
}

#[test]
fn test_detect_project_type_nix() {
    let temp_dir = TempDir::new().unwrap();
    fs::write(temp_dir.path().join("flake.nix"), "").unwrap();

    let proj_type = detect_project_type(temp_dir.path());
    assert_eq!(proj_type, ProjectType::Nix);
}

#[test]
fn test_discover_projects_basic() {
    let temp_dir = TempDir::new().unwrap();
    let search_path = temp_dir.path();

    let proj1 = search_path.join("project1");
    let proj2 = search_path.join("project2");
    fs::create_dir(&proj1).unwrap();
    fs::create_dir(&proj2).unwrap();
    fs::write(proj1.join("Cargo.toml"), "").unwrap();
    fs::write(proj2.join("package.json"), "{}").unwrap();

    let projects = discover_projects(search_path, 2).unwrap();
    assert_eq!(projects.len(), 2);
}

#[test]
fn test_discover_projects_respects_max_depth() {
    let temp_dir = TempDir::new().unwrap();
    let search_path = temp_dir.path();

    let shallow = search_path.join("shallow");
    fs::create_dir(&shallow).unwrap();
    fs::write(shallow.join("Cargo.toml"), "").unwrap();

    let deep = search_path.join("level1").join("level2").join("deep");
    fs::create_dir_all(&deep).unwrap();
    fs::write(deep.join("package.json"), "{}").unwrap();

    let projects = discover_projects(search_path, 1).unwrap();
    assert_eq!(projects.len(), 1);

    let projects = discover_projects(search_path, 3).unwrap();
    assert_eq!(projects.len(), 2);
}

#[test]
fn test_discover_projects_skips_hidden() {
    let temp_dir = TempDir::new().unwrap();
    let search_path = temp_dir.path();

    let visible = search_path.join("visible");
    fs::create_dir(&visible).unwrap();
    fs::write(visible.join("Cargo.toml"), "").unwrap();

    let hidden = search_path.join(".hidden");
    fs::create_dir(&hidden).unwrap();
    fs::write(hidden.join("package.json"), "{}").unwrap();

    let projects = discover_projects(search_path, 2).unwrap();
    assert_eq!(projects.len(), 1);
    assert!(projects[0].ends_with("visible"));
}

#[test]
fn test_discover_projects_no_duplicates() {
    let temp_dir = TempDir::new().unwrap();
    let search_path = temp_dir.path();

    let proj = search_path.join("project");
    fs::create_dir(&proj).unwrap();
    fs::write(proj.join("Cargo.toml"), "").unwrap();
    fs::write(proj.join("package.json"), "{}").unwrap();
    fs::create_dir(proj.join(".git")).unwrap();

    let projects = discover_projects(search_path, 2).unwrap();
    assert_eq!(projects.len(), 1);
}

#[test]
fn test_list_project_files_basic() {
    let temp_dir = TempDir::new().unwrap();
    let root = temp_dir.path();

    fs::write(root.join("file1.txt"), "").unwrap();
    fs::write(root.join("file2.rs"), "").unwrap();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("src").join("lib.rs"), "").unwrap();

    let files = list_project_files(root, None).unwrap();
    assert!(files.len() >= 3);
}

#[test]
fn test_list_project_files_with_pattern() {
    let temp_dir = TempDir::new().unwrap();
    let root = temp_dir.path();

    fs::write(root.join("file1.txt"), "").unwrap();
    fs::write(root.join("file2.rs"), "").unwrap();
    fs::write(root.join("file3.rs"), "").unwrap();

    let files = list_project_files(root, Some("*.rs")).unwrap();
    assert!(
        files
            .iter()
            .any(|f| f.to_str().unwrap().contains("file2.rs"))
    );
    assert!(
        files
            .iter()
            .any(|f| f.to_str().unwrap().contains("file3.rs"))
    );
}

#[test]
fn test_list_project_files_respects_gitignore() {
    let temp_dir = TempDir::new().unwrap();
    let root = temp_dir.path();

    fs::create_dir(root.join(".git")).unwrap();

    fs::write(root.join(".gitignore"), "ignored.txt\ntarget/\n").unwrap();

    fs::write(root.join("included.txt"), "").unwrap();
    fs::write(root.join("ignored.txt"), "").unwrap();
    fs::create_dir(root.join("target")).unwrap();
    fs::write(root.join("target").join("debug.txt"), "").unwrap();

    let files = list_project_files(root, None).unwrap();
    let file_names: Vec<_> = files
        .iter()
        .filter_map(|p| p.file_name().and_then(|n| n.to_str()))
        .collect();

    assert!(file_names.contains(&"included.txt"));
    assert!(!file_names.contains(&"ignored.txt"));
    assert!(!file_names.contains(&"debug.txt"));
}

#[test]
fn test_is_project_root_glob_markers() {
    for filename in ["app.csproj", "main.tf", "pkg.cabal"] {
        let temp_dir = TempDir::new().unwrap();
        fs::write(temp_dir.path().join(filename), "").unwrap();
        assert!(
            is_project_root(temp_dir.path()),
            "expected {filename} to mark project root"
        );
    }
}

#[test]
fn test_is_project_root_directory_and_nested_markers() {
    let dir_marker = TempDir::new().unwrap();
    fs::create_dir(dir_marker.path().join("App.xcodeproj")).unwrap();
    assert!(is_project_root(dir_marker.path()));

    // Auxiliary entries like `.github`, `.editorconfig`, `.venv`, and lockfiles alone
    // must NOT establish a project root.
    for aux_dir in [".github", ".venv", ".vscode", ".idea"] {
        let aux = TempDir::new().unwrap();
        fs::create_dir(aux.path().join(aux_dir)).unwrap();
        assert!(
            !is_project_root(aux.path()),
            "auxiliary directory {aux_dir} must not establish a project root"
        );
    }
    for aux_file in [
        ".editorconfig",
        "Cargo.lock",
        "package-lock.json",
        "yarn.lock",
    ] {
        let aux = TempDir::new().unwrap();
        fs::write(aux.path().join(aux_file), "").unwrap();
        assert!(
            !is_project_root(aux.path()),
            "auxiliary file {aux_file} must not establish a project root"
        );
    }

    // Explicit `.pado.toml` must establish a project root.
    let pado_dir = TempDir::new().unwrap();
    fs::write(pado_dir.path().join(".pado.toml"), "").unwrap();
    assert!(is_project_root(pado_dir.path()));

    let nested_marker = TempDir::new().unwrap();
    fs::create_dir_all(nested_marker.path().join("debian")).unwrap();
    fs::write(nested_marker.path().join("debian/control"), "").unwrap();
    assert!(is_project_root(nested_marker.path()));
}

#[test]
fn test_find_project_root_with_custom_markers() {
    let temp_dir = TempDir::new().unwrap();
    let root = temp_dir.path();
    fs::write(root.join(".custom-project"), "").unwrap();

    let subdir = root.join("nested").join("deep");
    fs::create_dir_all(&subdir).unwrap();

    assert!(find_project_root(&subdir).is_err());

    let markers = vec![".custom-project".to_string()];
    let found = find_project_root_with_markers(&subdir, &markers).unwrap();
    assert_eq!(found.canonicalize().unwrap(), root.canonicalize().unwrap());

    let glob_markers = vec!["*.myproj".to_string()];
    let temp_dir2 = TempDir::new().unwrap();
    fs::write(temp_dir2.path().join("demo.myproj"), "").unwrap();
    assert!(is_project_root_with_markers(
        temp_dir2.path(),
        &glob_markers
    ));
}

#[test]
fn test_get_project_info_from_subdirectory() {
    let temp_dir = TempDir::new().unwrap();
    let root = temp_dir.path();
    fs::write(root.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
    let subdir = root.join("src").join("nested");
    fs::create_dir_all(&subdir).unwrap();
    fs::write(root.join("src").join("main.rs"), "fn main() {}\n").unwrap();

    let info = get_project_info(&subdir).unwrap();
    assert_eq!(
        info.root.canonicalize().unwrap(),
        root.canonicalize().unwrap()
    );
    assert!(info.project_types.contains(&ProjectType::Rust));
    assert!(info.file_count >= 2);
}

#[test]
fn test_detect_workspace_kinds_from_manifests() {
    // Cargo [workspace] even without crates/ dir (e.g. pado itself)
    let cargo_ws = TempDir::new().unwrap();
    fs::write(
        cargo_ws.path().join("Cargo.toml"),
        "[workspace]\nmembers = [\"a\", \"b\"]\n",
    )
    .unwrap();
    assert_eq!(
        detect_workspace_kind(cargo_ws.path()),
        Some(WorkspaceKind::Cargo)
    );
    assert!(detect_monorepo(cargo_ws.path()));

    // Non-workspace Cargo.toml should NOT be treated as monorepo even if packages/ exists
    let cargo_pkg = TempDir::new().unwrap();
    fs::write(
        cargo_pkg.path().join("Cargo.toml"),
        "[package]\nname = \"solo\"\n",
    )
    .unwrap();
    fs::create_dir(cargo_pkg.path().join("packages")).unwrap();
    assert_eq!(detect_workspace_kind(cargo_pkg.path()), None);
    assert!(!detect_monorepo(cargo_pkg.path()));

    // package.json with "workspaces"
    let npm_ws = TempDir::new().unwrap();
    fs::write(
        npm_ws.path().join("package.json"),
        "{\"name\":\"root\",\"workspaces\":[\"apps/*\"]}",
    )
    .unwrap();
    assert_eq!(
        detect_workspace_kind(npm_ws.path()),
        Some(WorkspaceKind::NpmYarn)
    );

    // pnpm-workspace.yaml
    let pnpm_ws = TempDir::new().unwrap();
    fs::write(
        pnpm_ws.path().join("pnpm-workspace.yaml"),
        "packages:\n  - 'packages/*'\n",
    )
    .unwrap();
    assert_eq!(
        detect_workspace_kind(pnpm_ws.path()),
        Some(WorkspaceKind::Pnpm)
    );

    // go.work
    let go_ws = TempDir::new().unwrap();
    fs::write(go_ws.path().join("go.work"), "go 1.22\nuse ./svc\n").unwrap();
    assert_eq!(detect_workspace_kind(go_ws.path()), Some(WorkspaceKind::Go));

    // uv workspace
    let uv_ws = TempDir::new().unwrap();
    fs::write(
        uv_ws.path().join("pyproject.toml"),
        "[tool.uv.workspace]\nmembers = [\"libs/*\"]\n",
    )
    .unwrap();
    assert_eq!(detect_workspace_kind(uv_ws.path()), Some(WorkspaceKind::Uv));

    // Gradle multi-project
    let gradle_ws = TempDir::new().unwrap();
    fs::write(
        gradle_ws.path().join("settings.gradle"),
        "include ':api', ':web'\n",
    )
    .unwrap();
    assert_eq!(
        detect_workspace_kind(gradle_ws.path()),
        Some(WorkspaceKind::Gradle)
    );
}

#[test]
fn test_git_monorepo_and_find_workspace_root_from_member() {
    let tmp = TempDir::new().unwrap();
    let mono = tmp.path().join("poly-mono");
    let svc_rust = mono.join("services").join("auth");
    let svc_py = mono.join("services").join("ml");
    let deep = svc_rust.join("src");
    fs::create_dir_all(mono.join(".git")).unwrap();
    fs::create_dir_all(&deep).unwrap();
    fs::create_dir_all(&svc_py).unwrap();
    fs::write(svc_rust.join("Cargo.toml"), "[package]\nname = \"auth\"\n").unwrap();
    fs::write(svc_py.join("pyproject.toml"), "[project]\nname = \"ml\"\n").unwrap();

    assert_eq!(
        detect_workspace_kind(&mono),
        Some(WorkspaceKind::GitMonorepo)
    );

    // Bottom-up project root stops at services/auth
    assert_eq!(
        find_project_root(&deep).unwrap().canonicalize().unwrap(),
        svc_rust.canonicalize().unwrap()
    );
    // Workspace root resolves to poly-mono
    assert_eq!(
        find_workspace_root(&deep).unwrap().canonicalize().unwrap(),
        mono.canonicalize().unwrap()
    );
}

#[test]
fn test_declarative_project_type_rules_order_and_predicates() {
    let tmp = TempDir::new().unwrap();
    fs::write(tmp.path().join("Gemfile"), "").unwrap();
    fs::write(tmp.path().join("application.yml"), "").unwrap();
    fs::create_dir(tmp.path().join(".git")).unwrap();
    fs::create_dir(tmp.path().join("debian")).unwrap();
    fs::write(tmp.path().join("debian/control"), "").unwrap();
    fs::create_dir(tmp.path().join(".bloop")).unwrap();
    fs::write(tmp.path().join(".bloop/bloop.settings.json"), "{}").unwrap();
    fs::write(tmp.path().join("pkg.rockspec"), "").unwrap();

    let entries = RootEntries::scan(tmp.path()).unwrap();
    let types = detect_project_types_from_entries(tmp.path(), &entries);
    assert_eq!(types, detect_project_types(tmp.path()));
    assert_eq!(
        types,
        vec![
            ProjectType::Kotlin,
            ProjectType::Rails,
            ProjectType::Ruby,
            ProjectType::Lua,
            ProjectType::Debian,
            ProjectType::Git,
        ]
    );
}

#[test]
fn test_exclude_matcher_and_project_config_shared() {
    let tmp = TempDir::new().unwrap();
    let blocked = tmp.path().join("scratch");
    let nested = blocked.join("sub");
    fs::create_dir_all(&nested).unwrap();

    let patterns = vec![
        blocked.to_string_lossy().to_string(),
        "**/node_modules/**".to_string(),
    ];
    let matcher = ExcludeMatcher::new(&patterns);
    assert!(matcher.is_excluded(&blocked));
    assert!(matcher.is_excluded(&nested));
    assert!(matcher.is_excluded(std::path::Path::new("/a/node_modules/pkg")));
    assert!(!matcher.is_excluded(std::path::Path::new("/a/src")));

    assert_eq!(expand_tilde("/plain/path"), "/plain/path");

    // ProjectConfig strict parse policy
    #[cfg(feature = "config")]
    {
        let proj = tmp.path().join("proj");
        fs::create_dir(&proj).unwrap();
        assert!(ProjectConfig::load(&proj).unwrap().is_none());

        fs::write(
            proj.join(".pado.toml"),
            "language = \"rust\"\nworkspace = true\n[commands]\ncheck = \"cargo check\"\n",
        )
        .unwrap();
        let cfg = ProjectConfig::load(&proj).unwrap().unwrap();
        assert_eq!(cfg.language.as_deref(), Some("rust"));
        assert_eq!(cfg.workspace, Some(true));
        assert_eq!(cfg.get_command("check"), Some("cargo check"));

        fs::write(proj.join(".pado.toml"), "not valid = [toml").unwrap();
        assert!(matches!(
            ProjectConfig::load(&proj),
            Err(PadoError::ConfigParse(_))
        ));
    }
}

#[cfg(unix)]
#[test]
fn test_root_entries_broken_symlinks_and_symlinked_manifests() {
    use std::os::unix::fs::symlink;

    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("proj");
    fs::create_dir(&root).unwrap();

    // Broken symlinks for exact marker, extension marker, and subpath parent
    symlink(tmp.path().join("missing-cargo"), root.join("Cargo.toml")).unwrap();
    symlink(tmp.path().join("missing-git"), root.join(".git")).unwrap();
    symlink(tmp.path().join("missing-tf"), root.join("main.tf")).unwrap();
    symlink(tmp.path().join("missing-debian"), root.join("debian")).unwrap();

    let broken_entries = RootEntries::scan(&root).unwrap();
    assert!(!broken_entries.contains("Cargo.toml"));
    assert!(!broken_entries.contains(".git"));
    assert!(!broken_entries.has_extension(".tf"));
    assert!(!broken_entries.contains("debian"));
    assert_eq!(
        BuildSystem::detect_from_entries(&broken_entries),
        BuildSystem::Unknown
    );
    assert!(detect_project_types_from_entries(&root, &broken_entries).is_empty());
    assert_eq!(
        detect_workspace_kind_from_entries(&root, &broken_entries),
        None
    );

    // Valid symlinked manifest file (workspace Cargo.toml)
    let real_dir = tmp.path().join("real");
    fs::create_dir(&real_dir).unwrap();
    let real_cargo = real_dir.join("Cargo.toml");
    fs::write(&real_cargo, "[workspace]\nmembers = [\"a\"]\n").unwrap();
    fs::remove_file(root.join("Cargo.toml")).unwrap();
    symlink(&real_cargo, root.join("Cargo.toml")).unwrap();

    let valid_entries = RootEntries::scan(&root).unwrap();
    assert!(valid_entries.contains("Cargo.toml"));
    assert_eq!(BuildSystem::detect(&root), BuildSystem::Cargo);
    assert_eq!(detect_project_types(&root), vec![ProjectType::Rust]);
    assert_eq!(detect_workspace_kind(&root), Some(WorkspaceKind::Cargo));

    // Symlinked debian directory containing control
    let real_debian = real_dir.join("debian");
    fs::create_dir(&real_debian).unwrap();
    fs::write(real_debian.join("control"), "Source: demo\n").unwrap();
    fs::remove_file(root.join("debian")).unwrap();
    symlink(&real_debian, root.join("debian")).unwrap();

    let debian_entries = RootEntries::scan(&root).unwrap();
    assert!(debian_entries.contains("debian"));
    assert_eq!(
        detect_project_types_from_entries(&root, &debian_entries),
        vec![ProjectType::Rust, ProjectType::Debian]
    );
}

#[cfg(unix)]
#[test]
fn test_root_entries_directory_matching_marker_names() {
    use std::os::unix::fs::symlink;

    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("dir-markers");
    fs::create_dir(&root).unwrap();

    // Directories with manifest names match Path::exists()-based BuildSystem & ProjectType
    // detection, but must NOT be treated as workspace manifests by detect_workspace_kind.
    fs::create_dir(root.join("Cargo.toml")).unwrap();
    fs::create_dir(root.join("pnpm-workspace.yaml")).unwrap();

    // A regular file named `debian` must not satisfy the `debian/control` subpath rule.
    fs::write(root.join("debian"), "not a directory").unwrap();

    // A symlink pointing to a directory named `package.json` behaves like a directory marker.
    let pkg_dir = tmp.path().join("pkg-dir");
    fs::create_dir(&pkg_dir).unwrap();
    symlink(&pkg_dir, root.join("package.json")).unwrap();

    let entries = RootEntries::scan(&root).unwrap();
    assert!(entries.contains("Cargo.toml"));
    assert!(entries.contains("pnpm-workspace.yaml"));
    assert!(entries.contains("package.json"));
    assert!(entries.contains("debian"));

    assert_eq!(BuildSystem::detect(&root), BuildSystem::Cargo);
    assert_eq!(
        detect_project_types_from_entries(&root, &entries),
        vec![ProjectType::Rust, ProjectType::Node]
    );
    assert_eq!(detect_workspace_kind_from_entries(&root, &entries), None);
}

#[cfg(unix)]
#[test]
fn test_root_entries_inaccessible_directory() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new().unwrap();
    let locked = tmp.path().join("locked");
    fs::create_dir(&locked).unwrap();
    fs::write(locked.join("Cargo.toml"), "[package]\nname = \"secret\"\n").unwrap();

    let orig_perms = fs::metadata(&locked).unwrap().permissions();
    let mut no_access = orig_perms.clone();
    no_access.set_mode(0o000);
    fs::set_permissions(&locked, no_access).unwrap();

    // Skip assertions if running with privileges that bypass 0o000 (e.g. root in containers).
    let can_read = RootEntries::scan(&locked).is_ok();
    if !can_read {
        let err = RootEntries::scan(&locked).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
        assert_eq!(BuildSystem::detect(&locked), BuildSystem::Unknown);
        assert!(detect_project_types(&locked).is_empty());
        assert_eq!(detect_workspace_kind(&locked), None);
    }

    fs::set_permissions(&locked, orig_perms).unwrap();
}

#[cfg(unix)]
#[test]
fn test_exclude_matcher_with_canonical_symlink() {
    use std::os::unix::fs::symlink;

    let tmp = TempDir::new().unwrap();
    let real_excl = tmp.path().join("real-excl");
    fs::create_dir_all(&real_excl).unwrap();
    let link = tmp.path().join("link-to-excl");
    symlink(&real_excl, &link).unwrap();

    let matcher = ExcludeMatcher::new(&[real_excl.to_string_lossy().to_string()]);
    assert!(!matcher.matches_lexical(&link));
    let canon = link.canonicalize().unwrap();
    assert!(matcher.is_excluded_with_canonical(&link, &canon));
    assert!(matcher.is_excluded(&link));
}
