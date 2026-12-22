# Pado

Pado (`pado`) is a fast, frecency-ranked project navigator inspired by Emacs Projectile, `zoxide`, and `fasd` — built for developers who jump across dozens of repositories.

## Highlights

- **Frecency-ranked jumping (`p` / `pi` / `pado query`)**: Multi-keyword ordered matching, smart-case sensitivity, basename weighting, and `zoxide`-style rank aging.
- **Automatic `cd` tracking**: Hooks into `zsh`, `bash`, `fish`, `nushell`, and `powershell` via `eval "$(pado init zsh)"` to learn projects as you work.
- **Project root, workspace & ecosystem detection (`libpado`)**: Recognizes dozens of ecosystems (Rust, Node, Python, Go, Java, .NET, Swift, Zig, Nix, Terraform, and more), Cargo/npm/yarn/pnpm workspace manifests, and user-defined `[project_types.*]` rules.
- **Worktree & checkout awareness**: Groups Git linked worktrees under their logical project, supports project aliases (`pado alias`) and preferred checkouts (`pado checkouts`), and dampens temporary worktree rankings.
- **Composable machine-readable output**: Every query-oriented command supports `--format text|json|jsonl|tsv|path` and `--null` for safe `xargs -0`, `jq`, and editor pipelines.
- **Zero-config build, test, run & command inspection (`pado actions` / `pado action resolve` / `pado build`)**: Autodetects build systems, resolves `.pado.toml` and custom-type commands without executing them, and runs them safely.
- **Configurable search presets & annotations (`pado todo` / `pado search --preset`)**: Deterministic ripgrep-backed annotation and custom regex preset search across one or many projects.
- **Project & portfolio health intelligence (`pado health` / `deps` / `outdated` / `audit` / `toolchains` / `status`)**: Offline-first, ecosystem-agnostic dependency inventory (Cargo, npm/pnpm/Yarn/Bun, Python, Go, Swift, CycloneDX/SPDX SBOMs), OSV vulnerability auditing, `deps.dev` update candidates, SPDX license policies, `endoflife.date` runtime lifecycles, Git forge CI status, and cross-project portfolio deduplication backed by a shared SQLite cache.
- **Project presentation (`padofetch`)**: Neofetch-style language statistics (`tokei`), ASCII logos, multi-project VCS status (`padofetch status`), and compatibility wrappers consuming `libpado::inspection`.
- **Migrations & diagnostics**: `pado import --from zoxide|projectile`, `pado doctor`, and shell completions (`pado completions <shell>`).

## Installation

### Prerequisites

- Rust 1.85+ and `cargo`.
- Optional CLI tools for enhanced workflows:
  - [`fzf`](https://github.com/junegunn/fzf) for interactive jumping (`pi`, `pado switch`, `pado query -i`).
  - [`rg`](https://github.com/BurntSushi/ripgrep) for `pado search` / `padosearch`.
  - [`fd`](https://github.com/sharkdp/fd) and [`bat`](https://github.com/sharkdp/bat) for `padoedit` / `padofind` / `padosearch` previews.
  - [`tree`](https://treecommand.sourceforge.net/) for `pado tree`.

### From source

```bash
cargo install --path pado
cargo install --path padofetch
```

## Quick start

1. Add the shell integration to your shell configuration:

   - **Zsh (`~/.zshrc`)**:
     ```zsh
     eval "$(pado init zsh)"
     ```
   - **Bash (`~/.bashrc`)**:
     ```bash
     eval "$(pado init bash)"
     ```
   - **Fish (`~/.config/fish/config.fish`)**:
     ```fish
     pado init fish | source
     ```
   - **Nushell (`~/.config/nushell/config.nu`)**:
     ```nu
     pado init nushell | save -f ~/.pado.nu
     source ~/.pado.nu
     ```
   - **PowerShell (`$PROFILE`)**:
     ```powershell
     Invoke-Expression (& { (pado init powershell | Out-String) })
     ```

   Customize `pado init` with `--cmd <name>` (default: `p`, plus `<name>i`), `--no-cmd`, or `--hook <none|prompt|pwd>` (default: `pwd`).

2. Jump across projects effortlessly:

   ```bash
   p                    # jump to current project root, or open fzf picker
   p acme api           # jump to highest-frecency project matching "acme" then "api"
   pi                   # interactive fzf project switcher
   pi rust              # fzf pre-filtered with "rust"
   ```

3. Track, query, and manage projects:

   ```bash
   pado add [PATH]                   # register or bump a project (--quiet, --score)
   pado query api --list --score     # inspect ranked matches and frecency scores
   pado list --verbose --score       # detailed table of tracked projects
   pado list --starred --type rust   # filter by favorite and detected type
   pado list --tag graphics          # filter by project tag
   pado list --checkouts             # show all physical checkouts/worktrees
   pado tag add doodle graphics      # tag a project (also `tag remove`, `tag list`)
   pado alias engine doodle          # create a project alias (`pado query engine`)
   pado checkouts naru               # list Git worktrees & tracked checkouts (--prefer <path>)
   pado star [PATH]                  # toggle favorites (--unstar to remove star)
   pado switch [--recent|--starred]  # interactive switcher via fzf
   pado discover ~/Code --depth 3    # recursively discover and register projects
   pado import --from zoxide         # import existing projects from zoxide or projectile
   pado cleanup                      # remove entries that no longer exist on disk
   pado clear --yes                  # wipe tracked project database
   pado doctor                       # verify config, database health, and tools
   ```

## Project insight & file commands

Run these from anywhere inside a project:

- `pado inspect [PATH] [--format text|json]` – inspect package, workspace, and repo roots, declared workspace members, and VCS metadata.
- `pado type` – print detected project type(s) (honoring `.pado.toml` and `[project_types.*]`).
- `pado files [--pattern "*.rs"] [--all|--tag <tag>|--type <type>] [--format ... --null]` – list project files respecting `.gitignore`.
- `pado find <pattern> [--print]` – filter project files into `fzf` (or stdout with `--print`).
- `pado search [query] [--preset <name>] [--all|--tag <tag>] [--format ...]` – run ripgrep (`rg`) or a named search preset.
- `pado todo [--keyword FIXME] [--all|--tag <tag>] [--format text|json|jsonl|tsv|path --null]` – shorthand for `pado search --preset todo`.
- `pado tree` – display the directory tree from the project root.
- `padofetch info [--json] [--ascii <lang>|--no-ascii] [--no-color]` / `padoinfo` – Neofetch-style project overview with language ASCII art, `tokei` language bars, and Git branch/contributor stats.
- `padofetch status [--all|--tag <tag>|--type <type>] [--upstream] [--json]` – lightweight multi-project VCS status table (branch/revision, clean/modified/conflict state, local upstream divergence).
- `padofetch health` / `padohealth` – presentation-oriented health summary backed by `libpado::inspection`.
- `padofetch deps` / `padodeps` – presentation-oriented dependency summary backed by `libpado::inspection`.
- `padofetch outdated` / `padooutdated` – run the ecosystem's outdated-dependency check.

## Project health & development intelligence

Pado provides local-first, ecosystem-agnostic project and portfolio intelligence via `libpado::inspection` (feature-gated so minimal `libpado` consumers stay zero-overhead). All intelligence commands default to **offline** mode — navigation never triggers networking, private/local/workspace packages are never sent to public providers, and repository-defined checks never execute without explicit authorization.

### Commands

```bash
# Single project health & diagnostics
pado health                                     # offline inspection (local + cache)
pado health --local                             # strictly local, zero cache/network
pado health --online --explain                  # enrich with OSV, deps.dev, endoflife.date, Git forges
pado health --dry-run                           # show planned remote requests without sending them
pado health --only security,toolchains --json   # filter categories & emit versioned schema v1 JSON
pado health --online --fail-on warning --require-complete

# Dependency inventory, graph queries & SBOM interoperability
pado deps --direct                              # direct resolved dependencies
pado deps --transitive                          # transitive resolved dependencies
pado deps --why tokio                           # explain dependency paths to a package
pado deps --format cyclonedx                    # export CycloneDX 1.5 JSON (or --format spdx)
pado deps --from-sbom ./bom.cdx.json            # import CycloneDX or SPDX JSON SBOM
pado deps --extractor syft                      # optional external Syft cataloger

# Ecosystem-aware update candidates & security auditing
pado outdated --online                          # compatible & major update candidates (SemVer/npm/PEP 440)
pado outdated --offline --compatible            # compatible updates from shared cache
pado audit --online --fail-on warning           # OSV.dev batched advisory audit
pado audit --provider osv-scanner               # optional external osv-scanner adapter

# Toolchains & repository/CI status
pado toolchains                                 # static toolchain declarations (zero subprocesses)
pado toolchains --probe --online                # opt-in host probe + endoflife.date lifecycle check
pado status --online                            # local VCS state + commit-specific CI (guards dirty worktrees)

# Cross-project portfolio intelligence (globally deduplicated via shared SQLite cache)
pado health --all --online --only security --json
pado health --all --tag work --starred
pado deps --all --name openssl --json
pado outdated --all --direct
pado toolchains --all --unsupported
```

### Exit codes for automation

| Code | Meaning |
|---|---|
| `0` | Inspection succeeded without violating `--fail-on` |
| `1` | Active findings met or exceeded `--fail-on` severity |
| `2` | Invalid CLI invocation or conflicting flags |
| `3` | Inspection was incomplete when `--require-complete` was set |

## Composable Unix pipelines

Every query-oriented command supports `--format text|json|jsonl|tsv|path` and `--null` (NUL-delimited paths):

```bash
# Run a tool across all Rust projects safely
pado list --type rust --format path --null |
  xargs -0 -I '{}' cargo check --manifest-path '{}/Cargo.toml'

# Search across tagged projects
pado list --tag graphics --format path --null | xargs -0 rg "glyph"

# Count TODO/FIXME annotations by keyword
pado todo --all --format jsonl | jq -r '.keyword' | sort | uniq -c

# Open annotation matches in fzf
pado todo --format tsv | fzf
```

## Build, test, and run automation

`pado build`, `pado test`, and `pado run` autodetect your build system (Rust, Node/npm/yarn/pnpm/bun, Python/uv/poetry/pip, Go, Java Maven/Gradle, Scala sbt, Elixir mix, Swift, .NET, Haskell stack/cabal, OCaml dune, Zig, Terraform, Nix, C/C++ CMake/Make) and forward any extra arguments:

```bash
pado actions --format json        # list discovered project commands without executing
pado action resolve verify --json # resolve a single command with provenance & cwd
pado build --release
pado test -- --nocapture
pado run
pado exec <name>                  # run a custom command from .pado.toml
pado exec-all --tag graphics --dry-run -- git status -s
pado exec-all --type rust -- cargo check
```

### Project-specific overrides (`.pado.toml`)

```toml
language = "rust"
workspace = true
workspace_members = ["crates/*"]

[commands]
build = "cargo build --release"
test = "cargo test --all-features"
run = "cargo run"
lint = "cargo clippy --workspace --all-targets -- -D warnings"

[search.presets.todo]
keywords = ["TODO", "FIXME", "SAFETY", "SECURITY"]

[health]
profile = "production"

[health.rules]
"security.vulnerability" = "error"

[[health.exceptions]]
rule = "security.vulnerability"
advisory = "GHSA-example"
package = "pkg:cargo/example"
reason = "Affected code path is not reachable"
expires = "2027-03-01"
```

## Configuration & environment variables

Global settings live at `~/.config/pado/config.toml` (Linux), `~/Library/Application Support/pado/config.toml` (macOS), or `$PADO_CONFIG_DIR/config.toml`.

```bash
pado config --path   # show the resolved config path
pado config --show   # dump effective defaults/configuration
pado config --edit   # open in $EDITOR
```

Example `config.toml` (see [doc/config.example.toml](doc/config.example.toml) for the full reference including custom `[project_types.*]` and `[search.presets.*]`):

```toml
[markers]
additional = [".project-marker"]

[defaults]
sort_order = "frecency"            # frecency | time | access | name
recent_limit = 10
max_age = 10000.0

[prompt]
format = "{name}:{type}"
show_full_path = false

[behavior]
auto_star_on_add = false
auto_add_on_cd = true
require_confirmation_on_clear = true
exclude_dirs = ["~/scratch", "**/node_modules/**"]
```

Supported environment variables:

- `PADO_DATA_DIR` – override directory storing `projects.json`.
- `PADO_CONFIG_DIR` – override directory storing `config.toml`.
- `PADO_CACHE_DIR` – override directory storing `intelligence.sqlite` (shared metadata/advisory cache).
- `PADO_MAXAGE` – override `defaults.max_age` rank aging threshold.
- `PADO_EXCLUDE_DIRS` – `:`-separated (or `;`-separated on Windows) exclusion paths/globs.
- `PADO_FZF_OPTS` – custom options passed to `fzf` in `pado query -i`.
- `PADO_ECHO=1` – print destination path whenever `p` / `pi` changes directories.

## Shell completions

### Dynamic completions (recommended)

`pado` supports dynamic, frecency-ranked completions for `query`, `remove`, `star` (respecting `--unstar`), and `exec` (custom `.pado.toml` commands) via `clap_complete`'s unstable dynamic completion interface. Regenerate the registration script on shell startup so it stays matched to your installed `pado` version:

- **Zsh (`~/.zshrc`)**:
  ```zsh
  source <(COMPLETE=zsh pado)
  ```
- **Bash (`~/.bashrc`)**:
  ```bash
  source <(COMPLETE=bash pado)
  ```
- **Fish (`~/.config/fish/config.fish`)**:
  ```fish
  COMPLETE=fish pado | source
  ```

### Static completions

Static subcommand/flag completion scripts remain available and can be used independently:

```bash
pado completions zsh > _pado
pado completions bash > pado.bash
pado completions fish > ~/.config/fish/completions/pado.fish
```
