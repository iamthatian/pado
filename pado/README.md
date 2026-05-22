# pado

A tidal flow through your projects.

Like the tide flows naturally between shores, `pado` helps you flow naturally between your projects.

## Philosophy

- **One tool, one job**: Find project roots and manage projects
- **Unix composable**: Works with `fzf`, `rg`, `fd`, and other tools
- **Shell integration**: Rich functionality through shell functions
- **Minimal and fast**: Core binary is small and quick

## Installation

```bash
cargo install pado
```

### Shell Integration

Add to your shell config:

```bash
# bash/zsh
eval "$(pado init)"

# fish
pado init | source
```

### Shell Completions

For dynamic, frecency-ranked completions (`query`, `remove`, `star`, `star --unstar`, `exec`), regenerate the registration script on shell startup (recommended by `clap_complete` since the dynamic protocol is unstable):

```bash
# zsh (~/.zshrc)
source <(COMPLETE=zsh pado)

# bash (~/.bashrc)
source <(COMPLETE=bash pado)

# fish (~/.config/fish/config.fish)
COMPLETE=fish pado | source
```

Static completion scripts are also supported:

```bash
pado completions zsh > _pado
pado completions bash > pado.bash
pado completions fish > ~/.config/fish/completions/pado.fish
```

## Usage

### Basic Commands

```bash
# Find project root (default behavior)
pado

# Interactive project switcher (requires fzf)
pado switch

# List all tracked projects
pado list

# Show recent projects
pado recent

# Add current directory as tracked project
pado add

# Star/favorite a project
pado star

# Configure pado
pado config --show
```

### Shell Functions

After running `pado init`, you get these shell functions:

```bash
# Jump to project root
padocd

# Find files interactively (requires fzf + fd)
padoedit

# Search in project (requires rg + fzf)
padosearch

# Interactive project jump with actions
padojump

# Show project statistics
padoinfo

# Build/test/run (auto-detects build system)
padobuild
padotest
padorun

# Show dependencies
padodeps

# Check for outdated dependencies
padooutdated
```

### Project Tracking

Projects are automatically tracked when accessed. Manage them with:

```bash
pado list                    # List all projects
pado list --starred          # Show only starred
pado list --sort-by access   # Sort by access frequency
pado recent --limit 5        # Show 5 most recent
pado switch --recent         # Switch to recent project
pado switch --starred        # Switch to starred project
pado remove                  # Remove project (interactive)
pado cleanup                 # Remove missing projects
pado discover ~/dev          # Find all projects in directory
pado clear                   # Clear all tracked projects
```

## Configuration

Configuration is optional. Create `~/.config/pado/config.toml`:

```toml
[defaults]
sort_order = "frecency"    # "frecency", "time", "access", or "name"
output_format = "table"    # "table", "paths", or "json"
recent_limit = 10

[prompt]
format = "{name}:{type}"   # Variables: {name}, {type}, {path}
show_full_path = false

[behavior]
auto_star_on_add = false
auto_add_on_cd = true
```

### Project-Specific Config

Add `.pado.toml` in project root for custom commands:

```toml
[commands]
build = "cargo build --release"
test = "cargo nextest run"
run = "cargo watch -x run"
deploy = "./scripts/deploy.sh"
```

Then use:
```bash
pado build     # Runs custom build command
pado exec deploy   # Runs custom deploy command
```

## Shell Prompt Integration

Add project info to your prompt:

```bash
# bash
PS1='[$(pado_prompt)] \w \$ '

# zsh
PROMPT='[$(pado_prompt)] %~ %# '

# fish (add to fish_prompt function)
function fish_prompt
    set_color blue
    echo -n (pado_prompt)
    set_color normal
    echo -n ' '
    echo -n (prompt_pwd)' > '
end
```

## Multi-Project Operations

Execute commands across all projects:

```bash
# Run in all projects
pado exec-all git status

# Run in specific project types
pado exec-all --tag rust cargo check
pado exec-all --tag node npm outdated
```

## Project Statistics

```bash
pado stats    # Show tracked project statistics
```

Output includes:
- Total projects tracked
- Most accessed projects
- Project type distribution
- Recently accessed projects
