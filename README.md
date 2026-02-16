# Pado

Pado (`pd`) is a fast, frecency-ranked project navigator inspired by Emacs Projectile, `zoxide`, and `fasd` — built for developers who jump across dozens of repositories.

## Highlights

- **Frecency-ranked jumping (`p` / `pi` / `pd query`)**: Multi-keyword ordered matching, smart-case sensitivity, basename weighting, and `zoxide`-style rank aging.
- **Automatic `cd` tracking**: Hooks into `zsh`, `bash`, `fish`, `nushell`, and `powershell` via `eval "$(pd init zsh)"` to learn projects as you work.
- **Project root & ecosystem detection (`libpado`)**: Recognizes dozens of ecosystems (Rust, Node, Python, Go, Java, .NET, Swift, Zig, Nix, Terraform, and more) plus custom markers.
- **Zero-config build, test, and run (`pd build` / `pd test` / `pd run`)**: Autodetects your build system or honors `.pado.toml` overrides.
- **Project insights (`padofetch`)**: Language statistics (`tokei`), Git contributor summaries (`gix`), project health checks, dependency listings, and outdated package audits.
- **Migrations & diagnostics**: `pd import --from zoxide|projectile`, `pd doctor`, and shell completions (`pd completions <shell>`).

## Installation

### Prerequisites

- Rust 1.85+ and `cargo`.
- Optional CLI tools for enhanced workflows:
  - [`fzf`](https://github.com/junegunn/fzf) for interactive jumping (`pi`, `pd switch`, `pd query -i`).
  - [`rg`](https://github.com/BurntSushi/ripgrep) for `pd search` / `pdsearch`.
  - [`fd`](https://github.com/sharkdp/fd) and [`bat`](https://github.com/sharkdp/bat) for `pdedit` / `pdfind` / `pdsearch` previews.
  - [`tree`](https://treecommand.sourceforge.net/) for `pd tree`.

### From source

```bash
cargo install --path pado
cargo install --path padofetch
```

## Quick start

1. Add the shell integration to your shell configuration:

   - **Zsh (`~/.zshrc`)**:
     ```zsh
     eval "$(pd init zsh)"
     ```
   - **Bash (`~/.bashrc`)**:
     ```bash
     eval "$(pd init bash)"
     ```
   - **Fish (`~/.config/fish/config.fish`)**:
     ```fish
     pd init fish | source
     ```
   - **Nushell (`~/.config/nushell/config.nu`)**:
     ```nu
     pd init nushell | save -f ~/.pado.nu
     source ~/.pado.nu
     ```
   - **PowerShell (`$PROFILE`)**:
     ```powershell
     Invoke-Expression (& { (pd init powershell | Out-String) })
     ```

   Customize `pd init` with `--cmd <name>` (default: `p`, plus `<name>i`), `--no-cmd`, or `--hook <none|prompt|pwd>` (default: `pwd`).

2. Jump across projects effortlessly:

   ```bash
   p                    # jump to current project root, or open fzf picker
   p acme api           # jump to highest-frecency project matching "acme" then "api"
   pi                   # interactive fzf project switcher
   pi rust              # fzf pre-filtered with "rust"
   ```

3. Track, query, and manage projects:

   ```bash
   pd add [PATH]                   # register or bump a project (--quiet, --score)
   pd query api --list --score     # inspect ranked matches and frecency scores
   pd list --verbose --score       # detailed table of tracked projects
   pd list --starred --type rust   # filter by favorite and detected type
   pd star [PATH]                  # toggle favorites (--unstar to remove star)
   pd switch [--recent|--starred]  # interactive switcher via fzf
   pd discover ~/Code --depth 3    # recursively discover and register projects
   pd import --from zoxide         # import existing projects from zoxide or projectile
   pd cleanup                      # remove entries that no longer exist on disk
   pd clear --yes                  # wipe tracked project database
   pd doctor                       # verify config, database health, and tools
   ```

## Project insight & file commands

Run these from anywhere inside a project:

- `pd type` – print detected project type(s).
- `pd files [--pattern "*.rs"]` – list project files respecting `.gitignore`.
- `pd find <pattern> [--print]` – filter project files into `fzf` (or stdout with `--print`).
- `pd search <query>` – run ripgrep (`rg`) from the project root.
- `pd tree` – display the directory tree from the project root.
- `padofetch info [--json] [--ascii <lang>|--no-ascii] [--no-color]` / `pdinfo` – Neofetch-style project overview with language ASCII art, `tokei` language bars, and Git branch/contributor stats.
- `padofetch health` / `pdhealth` – check `.gitignore`, README, LICENSE, lockfiles, and environments.
- `padofetch deps` / `pddeps` – summarize project dependencies.
- `padofetch outdated` / `pdoutdated` – run the ecosystem's outdated-dependency check.

## Build, test, and run automation

`pd build`, `pd test`, and `pd run` autodetect your build system (Rust, Node/npm/yarn/pnpm/bun, Python/uv/poetry/pip, Go, Java Maven/Gradle, Scala sbt, Elixir mix, Swift, .NET, Haskell stack/cabal, OCaml dune, Zig, Terraform, Nix, C/C++ CMake/Make) and forward any extra arguments:

```bash
pd build --release
pd test -- --nocapture
pd run
pd exec <name>                  # run a custom command from .pado.toml
pd exec-all git status -s --tag rust
```

### Project-specific overrides (`.pado.toml`)

```toml
[commands]
build = "cargo build --release"
test = "cargo test --all-features"
run = "cargo run"
lint = "cargo clippy --workspace --all-targets -- -D warnings"
```

## Configuration & environment variables

Global settings live at `~/.config/pado/config.toml` (Linux), `~/Library/Application Support/pado/config.toml` (macOS), or `$PADO_CONFIG_DIR/config.toml`.

```bash
pd config --path   # show the resolved config path
pd config --show   # dump effective defaults/configuration
pd config --edit   # open in $EDITOR
```

Example `config.toml`:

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
- `PADO_MAXAGE` – override `defaults.max_age` rank aging threshold.
- `PADO_EXCLUDE_DIRS` – `:`-separated (or `;`-separated on Windows) exclusion paths/globs.
- `PADO_FZF_OPTS` – custom options passed to `fzf` in `pd query -i`.
- `PADO_ECHO=1` – print destination path whenever `p` / `pi` changes directories.

## Shell completions

```bash
pd completions zsh > _pd
pd completions bash > pd.bash
pd completions fish > ~/.config/fish/completions/pd.fish
```
