use libpado::ProjectType;

use crate::ascii_data::{AsciiLogo, LOGOS, PADO_FALLBACK};
use padofetch::stats::LanguageStats;

fn find_logo_by_exact_name(name: &str) -> Option<&'static AsciiLogo> {
    LOGOS.iter().find(|l| l.name.eq_ignore_ascii_case(name))
}

/// Maps language names (including tokei display names) and aliases to an authentic ASCII logo.
pub fn lookup_logo(name: &str) -> Option<&'static AsciiLogo> {
    let trimmed = name.trim();
    if let Some(found) = find_logo_by_exact_name(trimmed) {
        return Some(found);
    }

    let canonical = match trimmed.to_ascii_lowercase().as_str() {
        "rs" => "Rust",
        "js" | "node" | "nodejs" | "jsx" => "JavaScript",
        "ts" | "tsx" => "TypeScript",
        "py" | "python3" => "Python",
        "golang" => "Go",
        "rb" | "rails" => "Ruby",
        "c#" | "cs" | "csharp" | "dotnet" | ".net" => "CSharp",
        "f#" | "fs" | "fsharp" => "FSharp",
        "vb" | "visual basic" | "visualbasic" => "VisualBasic",
        "c++" | "cxx" | "cpp" | "c++ header" => "Cpp",
        "c header" => "C",
        "objective-c" | "objectivec" | "objc" => "ObjectiveC",
        "hs" => "Haskell",
        "ocaml-dune" => "OCaml",
        "tf" | "terraform" | "hcl" => "Hcl",
        "docker" | "dockerfile" => "Dockerfile",
        "emacs" | "emacs lisp" | "elisp" => "Elisp",
        "ex" | "exs" => "Elixir",
        "shell" | "sh" | "bourne shell" => "Sh",
        "nu" | "nushell" => "Nushell",
        "pwsh" | "powershell" => "PowerShell",
        "make" | "gnumakefile" => "Makefile",
        "vim" | "viml" | "vim script" | "vimscript" => "VimScript",
        "wasm" | "webassembly" => "WebAssembly",
        "latex" | "tex" => "Tex",
        "pl" | "perl" => "Perl",
        "erl" | "erlang" => "Erlang",
        "clj" | "clojurescript" | "clojure" => "Clojure",
        "jl" => "Julia",
        "cr" => "Crystal",
        "sol" => "Solidity",
        "ipynb" | "jupyter notebooks" => "Jupyter",
        "pado" | "wave" => "Pado",
        _ => return None,
    };

    find_logo_by_exact_name(canonical)
}

/// Exhaustively maps every `ProjectType` variant to a dedicated ASCII logo.
pub fn logo_for_project_type(pt: &ProjectType) -> &'static AsciiLogo {
    match pt {
        ProjectType::Rust => find_logo_by_exact_name("Rust"),
        ProjectType::Node => find_logo_by_exact_name("JavaScript"),
        ProjectType::Python => find_logo_by_exact_name("Python"),
        ProjectType::Go => find_logo_by_exact_name("Go"),
        ProjectType::Java => find_logo_by_exact_name("Java"),
        ProjectType::Ruby | ProjectType::Rails => find_logo_by_exact_name("Ruby"),
        ProjectType::PHP => find_logo_by_exact_name("Php"),
        ProjectType::Elixir => find_logo_by_exact_name("Elixir"),
        ProjectType::Scala => find_logo_by_exact_name("Scala"),
        ProjectType::Swift => find_logo_by_exact_name("Swift"),
        ProjectType::Dotnet => find_logo_by_exact_name("CSharp"),
        ProjectType::Haskell => find_logo_by_exact_name("Haskell"),
        ProjectType::OCaml | ProjectType::OCamlDune => find_logo_by_exact_name("OCaml"),
        ProjectType::Zig => find_logo_by_exact_name("Zig"),
        ProjectType::Terraform => find_logo_by_exact_name("Hcl"),
        ProjectType::Lua => find_logo_by_exact_name("Lua"),
        ProjectType::Nix => find_logo_by_exact_name("Nix"),
        ProjectType::Docker => find_logo_by_exact_name("Dockerfile"),
        ProjectType::Git => find_logo_by_exact_name("Git"),
        ProjectType::C => find_logo_by_exact_name("C"),
        ProjectType::CPP => find_logo_by_exact_name("Cpp"),
        ProjectType::CMake => find_logo_by_exact_name("CMake"),
        ProjectType::Kotlin => find_logo_by_exact_name("Kotlin"),
        ProjectType::Bazel => find_logo_by_exact_name("Bazel"),
        ProjectType::Clojure => find_logo_by_exact_name("Clojure"),
        ProjectType::Dart => find_logo_by_exact_name("Dart"),
        ProjectType::Elm => find_logo_by_exact_name("Elm"),
        ProjectType::Julia => find_logo_by_exact_name("Julia"),
        ProjectType::Crystal => find_logo_by_exact_name("Crystal"),
        ProjectType::R => find_logo_by_exact_name("R"),
        ProjectType::Debian => find_logo_by_exact_name("Debian"),
        ProjectType::Emacs => find_logo_by_exact_name("Elisp"),
        ProjectType::Unknown => Some(PADO_FALLBACK),
    }
    .unwrap_or(PADO_FALLBACK)
}

pub(crate) fn is_non_code_language(kind: tokei::LanguageType) -> bool {
    use tokei::LanguageType as L;
    matches!(
        kind,
        L::Json
            | L::Yaml
            | L::Toml
            | L::Markdown
            | L::Text
            | L::Djot
            | L::Xml
            | L::XSL
            | L::Svg
            | L::Html
            | L::Css
            | L::Sass
    )
}

/// Maps a `tokei::LanguageType` directly to an ASCII logo without a parallel string taxonomy.
pub fn logo_for_language_type(kind: tokei::LanguageType) -> Option<&'static AsciiLogo> {
    use tokei::LanguageType as L;
    let exact = match kind {
        L::CHeader => "C",
        L::CppHeader => "Cpp",
        L::Jsx => "JavaScript",
        L::Tsx => "TypeScript",
        L::Elisp => "Elisp",
        L::VimScript => "VimScript",
        L::ClojureScript => "Clojure",
        L::Jupyter => "Jupyter",
        _ => kind.name(),
    };
    find_logo_by_exact_name(exact).or_else(|| lookup_logo(kind.name()))
}

/// Selects the best ASCII logo using explicit override, dominant `tokei` language, or project markers.
pub fn select_logo(
    project_types: &[ProjectType],
    languages: &[LanguageStats],
    override_lang: Option<&str>,
) -> &'static AsciiLogo {
    if let Some(raw) = override_lang {
        return lookup_logo(raw).unwrap_or(PADO_FALLBACK);
    }

    for lang in languages {
        if !is_non_code_language(lang.kind)
            && let Some(logo) = logo_for_language_type(lang.kind)
        {
            return logo;
        }
    }

    if let Some(pt) = project_types
        .iter()
        .find(|t| **t != ProjectType::Git && **t != ProjectType::Unknown)
    {
        return logo_for_project_type(pt);
    }

    if project_types.contains(&ProjectType::Git) {
        return logo_for_project_type(&ProjectType::Git);
    }

    for lang in languages {
        if let Some(logo) = logo_for_language_type(lang.kind) {
            return logo;
        }
    }

    PADO_FALLBACK
}

/// Expands `{0}`..`{9}` color placeholders in a logo line into ANSI escape sequences (or strips them).
pub fn expand_tokens(line: &str, colors: &[&str], use_color: bool) -> String {
    let mut out = String::with_capacity(line.len() + 16);
    let mut chars = line.chars().peekable();
    let mut emitted_color = false;

    while let Some(ch) = chars.next() {
        if ch == '{'
            && let Some(&digit) = chars.peek()
            && digit.is_ascii_digit()
        {
            let mut lookahead = chars.clone();
            lookahead.next();
            if lookahead.peek() == Some(&'}') {
                chars.next();
                chars.next();
                if use_color {
                    let idx = (digit as u8 - b'0') as usize;
                    if let Some(code) = colors.get(idx).or_else(|| colors.first()) {
                        out.push_str(code);
                        emitted_color = true;
                    }
                }
                continue;
            }
        }
        out.push(ch);
    }

    if use_color && emitted_color {
        out.push_str("\x1b[0m");
    }
    out
}

/// Computes terminal display width of a raw logo line, ignoring `{n}` color tokens and ANSI escapes.
pub fn visible_width_raw(line: &str) -> usize {
    let mut count = 0usize;
    let mut chars = line.chars().peekable();
    let mut in_escape = false;

    while let Some(ch) = chars.next() {
        if in_escape {
            if ch == 'm' {
                in_escape = false;
            }
            continue;
        }
        if ch == '\x1b' {
            in_escape = true;
            continue;
        }
        if ch == '{'
            && let Some(&digit) = chars.peek()
            && digit.is_ascii_digit()
        {
            let mut lookahead = chars.clone();
            lookahead.next();
            if lookahead.peek() == Some(&'}') {
                chars.next();
                chars.next();
                continue;
            }
        }
        count += 1;
    }

    count
}

pub fn render_side_by_side(logo: &AsciiLogo, info_lines: &[String], use_color: bool) -> String {
    let logo_width = logo
        .lines
        .iter()
        .map(|l| visible_width_raw(l))
        .max()
        .unwrap_or(0);
    let total_rows = logo.lines.len().max(info_lines.len());
    let mut out = String::new();

    for i in 0..total_rows {
        let raw_logo = logo.lines.get(i).copied().unwrap_or("");
        let pad = logo_width.saturating_sub(visible_width_raw(raw_logo)) + 3;
        out.push_str(&expand_tokens(raw_logo, logo.colors, use_color));
        for _ in 0..pad {
            out.push(' ');
        }
        if let Some(info) = info_lines.get(i) {
            out.push_str(info);
        }
        out.push('\n');
    }

    out
}

pub fn color_palette_line() -> String {
    let mut s = String::new();
    for code in 40..=47 {
        s.push_str(&format!("\x1b[{code}m   "));
    }
    s.push_str("\x1b[0m");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_PROJECT_TYPES: &[ProjectType] = &[
        ProjectType::Rust,
        ProjectType::Node,
        ProjectType::Python,
        ProjectType::Go,
        ProjectType::Java,
        ProjectType::Ruby,
        ProjectType::PHP,
        ProjectType::Elixir,
        ProjectType::Scala,
        ProjectType::Swift,
        ProjectType::Dotnet,
        ProjectType::Haskell,
        ProjectType::OCaml,
        ProjectType::OCamlDune,
        ProjectType::Zig,
        ProjectType::Terraform,
        ProjectType::Lua,
        ProjectType::Nix,
        ProjectType::Docker,
        ProjectType::Git,
        ProjectType::C,
        ProjectType::CPP,
        ProjectType::CMake,
        ProjectType::Kotlin,
        ProjectType::Bazel,
        ProjectType::Clojure,
        ProjectType::Dart,
        ProjectType::Elm,
        ProjectType::Julia,
        ProjectType::Crystal,
        ProjectType::R,
        ProjectType::Rails,
        ProjectType::Debian,
        ProjectType::Emacs,
        ProjectType::Unknown,
    ];

    #[test]
    fn test_every_project_type_has_valid_logo() {
        for pt in ALL_PROJECT_TYPES {
            let logo = logo_for_project_type(pt);
            assert!(!logo.lines.is_empty(), "empty logo for {pt:?}");
            assert!(!logo.colors.is_empty(), "empty colors for {pt:?}");

            let max_w = logo
                .lines
                .iter()
                .map(|l| visible_width_raw(l))
                .max()
                .unwrap_or(0);
            assert!(max_w > 0, "zero-width logo for {pt:?}");

            for line in logo.lines {
                let plain = expand_tokens(line, logo.colors, false);
                for n in 0..10 {
                    assert!(
                        !plain.contains(&format!("{{{n}}}")),
                        "unexpanded token {{{n}}} in {pt:?} logo"
                    );
                }
            }
        }
    }
}
