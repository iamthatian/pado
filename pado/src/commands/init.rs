use anyhow::{Context, Result};
use clap::CommandFactory;
use std::env;
use std::io;

use super::Cli;

pub fn run_init(shell: Option<String>, cmd: String, no_cmd: bool, hook: String) -> Result<()> {
    if cmd.is_empty()
        || !cmd
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        anyhow::bail!("invalid command name: '{}'", cmd);
    }

    let hook_mode = match hook.as_str() {
        "none" | "prompt" | "pwd" => hook.as_str(),
        _ => anyhow::bail!("unsupported hook '{}': expected none, prompt, or pwd", hook),
    };

    let shell_name = match shell {
        Some(s) => s.to_lowercase(),
        None => {
            let shell_path = env::var("SHELL").context("$SHELL environment variable not set")?;
            shell_path
                .rsplit('/')
                .next()
                .context("invalid $SHELL path")?
                .to_lowercase()
        }
    };

    let template = match shell_name.as_str() {
        "bash" => include_str!("../../shell/pado.bash"),
        "zsh" => include_str!("../../shell/pado.zsh"),
        "fish" => include_str!("../../shell/pado.fish"),
        "nu" | "nushell" => include_str!("../../shell/pado.nu"),
        "pwsh" | "powershell" => include_str!("../../shell/pado.ps1"),
        _ => anyhow::bail!("unsupported shell: {}", shell_name),
    };

    let hook_block = render_hook(&shell_name, hook_mode);
    let mut rendered = template.replace("__PADO_HOOK_BLOCK__", &hook_block);

    if no_cmd {
        rendered = strip_section(&rendered, "# __PADO_CMD_START__", "# __PADO_CMD_END__");
    } else {
        rendered = rendered
            .replace("# __PADO_CMD_START__\n", "")
            .replace("# __PADO_CMD_END__\n", "")
            .replace("# __PADO_CMD_START__", "")
            .replace("# __PADO_CMD_END__", "")
            .replace("__PADO_CMD_I__", &format!("{cmd}i"))
            .replace("__PADO_CMD__", &cmd);
    }

    print!("{}", rendered);
    Ok(())
}

fn strip_section(input: &str, start_marker: &str, end_marker: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut skipping = false;
    for line in input.lines() {
        if line.trim() == start_marker {
            skipping = true;
            continue;
        }
        if line.trim() == end_marker {
            skipping = false;
            continue;
        }
        if !skipping {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn render_hook(shell: &str, mode: &str) -> String {
    match (shell, mode) {
        (_, "none") => String::new(),
        ("zsh", "pwd") => "\
__pado_hook() {
    command pd add --quiet -- \"$PWD\" >/dev/null 2>&1
}
typeset -ag chpwd_functions
if (( ! ${chpwd_functions[(Ie)__pado_hook]} )); then
    chpwd_functions+=(__pado_hook)
fi"
        .to_string(),
        ("zsh", "prompt") => "\
__pado_oldpwd=\"\"
__pado_hook() {
    if [[ \"$PWD\" != \"$__pado_oldpwd\" ]]; then
        __pado_oldpwd=\"$PWD\"
        command pd add --quiet -- \"$PWD\" >/dev/null 2>&1
    fi
}
typeset -ag precmd_functions
if (( ! ${precmd_functions[(Ie)__pado_hook]} )); then
    precmd_functions+=(__pado_hook)
fi"
        .to_string(),
        ("bash", "pwd") | ("bash", "prompt") => "\
__pado_oldpwd=\"\"
__pado_hook() {
    local retval=$?
    if [[ \"$PWD\" != \"$__pado_oldpwd\" ]]; then
        __pado_oldpwd=\"$PWD\"
        command pd add --quiet -- \"$PWD\" >/dev/null 2>&1
    fi
    return $retval
}
case \";${PROMPT_COMMAND:-};\" in
    *\";__pado_hook;\"*) ;;
    *) PROMPT_COMMAND=\"__pado_hook${PROMPT_COMMAND:+;$PROMPT_COMMAND}\" ;;
esac"
        .to_string(),
        ("fish", "pwd") => "\
function __pado_hook --on-variable PWD
    command pd add --quiet -- \"$PWD\" >/dev/null 2>&1
end"
        .to_string(),
        ("fish", "prompt") => "\
set -g __pado_oldpwd \"\"
function __pado_hook --on-event fish_prompt
    if test \"$PWD\" != \"$__pado_oldpwd\"
        set -g __pado_oldpwd \"$PWD\"
        command pd add --quiet -- \"$PWD\" >/dev/null 2>&1
    end
end"
        .to_string(),
        ("nu" | "nushell", "pwd") | ("nu" | "nushell", "prompt") => "\
export-env {
    $env.config = ($env.config? | default {} | upsert hooks {
        env_change: {
            PWD: ($env.config?.hooks?.env_change?.PWD? | default [] | append {|_, after|
                ^pd add --quiet -- $after out+err>| ignore
            })
        }
    })
}"
        .to_string(),
        ("pwsh" | "powershell", "pwd") | ("pwsh" | "powershell", "prompt") => "\
$global:__pado_oldpwd = \"\"
$global:__pado_orig_prompt = $function:prompt
function global:prompt {
    if ($PWD.Path -ne $global:__pado_oldpwd) {
        $global:__pado_oldpwd = $PWD.Path
        & pd add --quiet -- $PWD.Path 2>$null | Out-Null
    }
    if ($global:__pado_orig_prompt) {
        & $global:__pado_orig_prompt
    } else {
        \"PS $($executionContext.SessionState.Path.CurrentLocation)$('>' * ($nestedPromptLevel + 1)) \"
    }
}"
        .to_string(),
        _ => String::new(),
    }
}

pub fn run_prompt() -> Result<()> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let cwd = env::current_dir().context("failed to get current directory")?;

    if let Ok(root) = libpado::find_project_root_with_markers(&cwd, &config.markers.additional) {
        let name = root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown");
        let project_type = libpado::detect_project_type(&root);
        let path = if config.prompt.show_full_path {
            root.display().to_string()
        } else {
            name.to_string()
        };

        let output = config.format_prompt(name, project_type.as_str(), &path);
        print!("{}", output);
    }
    Ok(())
}

pub fn run_completions(shell: clap_complete::Shell) -> Result<()> {
    let mut cmd = Cli::command();
    clap_complete::generate(shell, &mut cmd, "pd", &mut io::stdout());
    Ok(())
}
