# Man Pages

This directory contains man pages for `pado`.

## Files

- `pado.1` - Main command manual (section 1: User Commands)
- `pado-config.5` - Global configuration file format (section 5: File Formats)
- `pado-project.5` - Project-specific configuration file format (section 5: File Formats)

## Installation

### Manual Installation

```bash
# Copy man pages to standard locations
sudo cp pado.1 /usr/local/share/man/man1/
sudo cp pado-config.5 /usr/local/share/man/man5/
sudo cp pado-project.5 /usr/local/share/man/man5/

# Update man database
sudo mandb  # Linux
sudo makewhatis /usr/local/share/man  # macOS
```

### Installation Script

```bash
# From repository root
./install-man.sh
```

### Viewing

```bash
man pado
man pado-config
man pado-project
```

### Previewing Without Installing

```bash
# From man directory
man ./pado.1
man ./pado-config.5
man ./pado-project.5
```

## Format

Man pages are written in [troff](https://www.gnu.org/software/groff/manual/) format using standard man macros.

## Sections

- **Section 1**: User commands (executable programs or shell commands)
- **Section 5**: File formats and conventions
