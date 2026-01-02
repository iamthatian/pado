use libpado::ProjectType;

const RUST_LOGO: &[&str] = &[
    r"       _~^~^~_          ",
    r"   \) /  o o  \ (/      ",
    r"     '_   -   _'        ",
    r"     / '-----' \        ",
    r"   _|  _ ___ _  |_      ",
    r"  (_| |_) | (_| |_)     ",
    r"    | | \ |  _| |       ",
    r"    |_|  \| |___|       ",
    r"                        ",
    r"     [ R U S T ]        ",
];

const NODE_LOGO: &[&str] = &[
    r"        /\              ",
    r"       /  \             ",
    r"      / /\ \            ",
    r"     | |  | |           ",
    r"     | |  | |           ",
    r"     | |__| |           ",
    r"      \____/            ",
    r"     /      \           ",
    r"    |  N O D E          ",
    r"     \______/           ",
];

const PYTHON_LOGO: &[&str] = &[
    r"       _________        ",
    r"      /  _   _  \       ",
    r"     |  |_| |_|  |      ",
    r"     |___________|      ",
    r"   ____|       |____    ",
    r"  /    |  P Y  |    \   ",
    r" |  ___|_______|___  |  ",
    r"  \____|       |____/   ",
    r"       |  o  o |        ",
    r"        \_____/         ",
];

const GO_LOGO: &[&str] = &[
    r"    .---.     .---.     ",
    r"   /  o  \___/  o  \    ",
    r"  |   (  .   .  )   |   ",
    r"   \    \__^__/    /    ",
    r"    |   _______   |     ",
    r"   /   |  G O  |   \    ",
    r"  |    |_______|    |   ",
    r"   \               /    ",
    r"    `---.___.___--'     ",
    r"                        ",
];

const JAVA_LOGO: &[&str] = &[
    r"         (  )           ",
    r"          )(            ",
    r"        (    )          ",
    r"      .--------.        ",
    r"     |  J A V A |--.    ",
    r"     |          |  |    ",
    r"     |          |--'    ",
    r"      \________/        ",
    r"    .------------.      ",
    r"    `------------'      ",
];

const RUBY_LOGO: &[&str] = &[
    r"      ___________       ",
    r"     /  /\   /\  \      ",
    r"    /__/__\_/__\__\     ",
    r"    \  \   |   /  /     ",
    r"     \  \  |  /  /      ",
    r"      \  \ | /  /       ",
    r"       \  \|/  /        ",
    r"        \  V  /         ",
    r"         \___/          ",
    r"       [ R U B Y ]      ",
];

const SWIFT_LOGO: &[&str] = &[
    r"            .           ",
    r"           /|           ",
    r"          / |  /|       ",
    r"    .    /  | / |       ",
    r"     \  /   |/  |       ",
    r"      \/        /       ",
    r"     _/\       /        ",
    r"    /   \_____/         ",
    r"   /___________\        ",
    r"     [ S W I F T ]      ",
];

const ZIG_LOGO: &[&str] = &[
    r"   ________________     ",
    r"  |_______   _____/     ",
    r"         /  /           ",
    r"        /  /            ",
    r"       /  /   Z I G     ",
    r"      /  /              ",
    r"     /  /_________      ",
    r"    /_____________|     ",
    r"                        ",
    r"                        ",
];

const ELIXIR_LOGO: &[&str] = &[
    r"          /\            ",
    r"         /  \           ",
    r"        /    \          ",
    r"       /  /\  \         ",
    r"      /  /  \  \        ",
    r"     |  | () |  |       ",
    r"     |   \__/   |       ",
    r"      \        /        ",
    r"       \______/         ",
    r"     [ E L I X I R ]    ",
];

const C_CPP_LOGO: &[&str] = &[
    r"       .--------.       ",
    r"      /   ____   \      ",
    r"     /   /    \   \     ",
    r"    |   |  C++ |   |    ",
    r"    |   |      |   |    ",
    r"     \   \____/   /     ",
    r"      \          /      ",
    r"       `--------'       ",
    r"                        ",
    r"                        ",
];

const HASKELL_LOGO: &[&str] = &[
    r"    \  \     \          ",
    r"     \  \     \  ====   ",
    r"      \  \     \        ",
    r"       >  >     > ====  ",
    r"      /  /     /        ",
    r"     /  /     /         ",
    r"    /  /     /          ",
    r"                        ",
    r"    [ H A S K E L L ]   ",
    r"                        ",
];

const NIX_LOGO: &[&str] = &[
    r"       \\  //           ",
    r"    ====\\//====        ",
    r"        //\\            ",
    r"   ____//  \\____       ",
    r"       \\  //           ",
    r"    ====\\//====        ",
    r"        //\\            ",
    r"       //  \\           ",
    r"      [ N I X ]         ",
    r"                        ",
];

const DOCKER_LOGO: &[&str] = &[
    r"          ## ##         ",
    r"       ## ## ## ##      ",
    r"    ## ## ## ## ##      ",
    r"  .-------------------. ",
    r"  |  _  _  _  _  _    | ",
    r"  \                 __/ ",
    r"   `---------------'    ",
    r"    [ D O C K E R ]     ",
    r"                        ",
    r"                        ",
];

const GIT_LOGO: &[&str] = &[
    r"         /\             ",
    r"        /  \            ",
    r"       / o  \           ",
    r"      /  |\  \          ",
    r"     <   | o  >         ",
    r"      \  |   /          ",
    r"       \ o  /           ",
    r"        \  /            ",
    r"         \/   [ G I T ] ",
    r"                        ",
];

const PADO_WAVE_LOGO: &[&str] = &[
    r"         _..---.._      ",
    r"      .-'   ___   `-.   ",
    r"    .'    .'   `.    `. ",
    r"   /     /  .-.  \     \",
    r"  |     |  /   \__|    |",
    r"  |      \ \___        |",
    r"   \      `.___`-.    / ",
    r"    `.   ~ ~ ~ ~ ~  .'  ",
    r"      `-._______.-'     ",
    r"      [ P A D O ]       ",
];

pub fn logo_for_project(
    types: &[ProjectType],
    override_lang: Option<&str>,
) -> (&'static [&'static str], &'static str) {
    if let Some(raw) = override_lang {
        return match raw.trim().to_ascii_lowercase().as_str() {
            "rust" | "rs" => (RUST_LOGO, "\x1b[38;5;208m"),
            "node" | "js" | "javascript" | "ts" | "typescript" => (NODE_LOGO, "\x1b[32m"),
            "python" | "py" => (PYTHON_LOGO, "\x1b[34m"),
            "go" | "golang" => (GO_LOGO, "\x1b[36m"),
            "java" | "kotlin" | "scala" => (JAVA_LOGO, "\x1b[33m"),
            "ruby" | "rails" | "rb" => (RUBY_LOGO, "\x1b[31m"),
            "swift" => (SWIFT_LOGO, "\x1b[38;5;208m"),
            "zig" => (ZIG_LOGO, "\x1b[33m"),
            "elixir" | "ex" => (ELIXIR_LOGO, "\x1b[35m"),
            "c" | "cpp" | "c++" | "cmake" => (C_CPP_LOGO, "\x1b[34m"),
            "haskell" | "hs" => (HASKELL_LOGO, "\x1b[35m"),
            "nix" => (NIX_LOGO, "\x1b[36m"),
            "docker" => (DOCKER_LOGO, "\x1b[34m"),
            "git" => (GIT_LOGO, "\x1b[31m"),
            "pado" | "wave" => (PADO_WAVE_LOGO, "\x1b[36m"),
            _ => (PADO_WAVE_LOGO, "\x1b[36m"),
        };
    }

    let primary = types
        .iter()
        .find(|t| **t != ProjectType::Git && **t != ProjectType::Unknown)
        .or_else(|| types.first());

    match primary {
        Some(ProjectType::Rust) => (RUST_LOGO, "\x1b[38;5;208m"),
        Some(ProjectType::Node) => (NODE_LOGO, "\x1b[32m"),
        Some(ProjectType::Python) => (PYTHON_LOGO, "\x1b[34m"),
        Some(ProjectType::Go) => (GO_LOGO, "\x1b[36m"),
        Some(ProjectType::Java | ProjectType::Kotlin | ProjectType::Scala) => {
            (JAVA_LOGO, "\x1b[33m")
        }
        Some(ProjectType::Ruby | ProjectType::Rails) => (RUBY_LOGO, "\x1b[31m"),
        Some(ProjectType::Swift) => (SWIFT_LOGO, "\x1b[38;5;208m"),
        Some(ProjectType::Zig) => (ZIG_LOGO, "\x1b[33m"),
        Some(ProjectType::Elixir) => (ELIXIR_LOGO, "\x1b[35m"),
        Some(ProjectType::C | ProjectType::CPP | ProjectType::CMake) => (C_CPP_LOGO, "\x1b[34m"),
        Some(ProjectType::Haskell) => (HASKELL_LOGO, "\x1b[35m"),
        Some(ProjectType::Nix) => (NIX_LOGO, "\x1b[36m"),
        Some(ProjectType::Docker) => (DOCKER_LOGO, "\x1b[34m"),
        Some(ProjectType::Git) => (GIT_LOGO, "\x1b[31m"),
        _ => (PADO_WAVE_LOGO, "\x1b[36m"),
    }
}

pub fn visible_width(s: &str) -> usize {
    let mut count = 0usize;
    let mut in_escape = false;
    for ch in s.chars() {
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
        count += 1;
    }
    count
}

pub fn render_side_by_side(
    logo_lines: &[&str],
    info_lines: &[String],
    color_code: &str,
    use_color: bool,
) -> String {
    let logo_width = logo_lines
        .iter()
        .map(|l| visible_width(l))
        .max()
        .unwrap_or(0);
    let total_rows = logo_lines.len().max(info_lines.len());
    let mut out = String::new();

    for i in 0..total_rows {
        let logo = logo_lines.get(i).copied().unwrap_or("");
        let pad = logo_width.saturating_sub(visible_width(logo)) + 3;
        if use_color && !logo.is_empty() {
            out.push_str(color_code);
            out.push_str(logo);
            out.push_str("\x1b[0m");
        } else {
            out.push_str(logo);
        }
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
