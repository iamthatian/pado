# Pado shell integration for bash
# Add this to your ~/.bashrc or ~/.bash_profile:
#   eval "$(pado init bash)"

__pado_cd() {
    \builtin cd -- "$@" || return
    if [[ "${PADO_ECHO:-}" = "1" ]]; then
        \printf '%s\n' "$PWD"
    fi
}

__PADO_HOOK_BLOCK__

# __PADO_CMD_START__
__PADO_CMD__() {
    if [[ "$#" -eq 0 ]]; then
        local root
        if root="$(command pado 2>/dev/null)" && [[ -n "$root" && "$PWD" != "$root" ]]; then
            __pado_cd "$root"
        else
            __PADO_CMD_I__
        fi
    elif [[ "$#" -eq 1 && "$1" = "-" ]]; then
        __pado_cd -
    elif [[ "$#" -eq 1 && -d "$1" ]]; then
        __pado_cd "$1"
    else
        local result
        result="$(command pado query --exclude "$PWD" -- "$@")" && __pado_cd "$result"
    fi
}

__PADO_CMD_I__() {
    local result
    result="$(command pado query --interactive -- "$@")" && __pado_cd "$result"
}
# __PADO_CMD_END__

padocd() {
    local root
    root=$(command pado) || return
    __pado_cd "$root"
}

padofind() {
    local root
    root=$(command pado) || return
    if command -v fzf &>/dev/null && command -v fd &>/dev/null; then
        (__pado_cd "$root" && fd --type f | fzf)
    else
        echo "padofind requires fzf and fd to be installed" >&2
        return 1
    fi
}

padogrep() {
    local root
    root=$(command pado) || return
    if command -v rg &>/dev/null; then
        (__pado_cd "$root" && rg "$@")
    else
        echo "padogrep requires ripgrep (rg) to be installed" >&2
        return 1
    fi
}

padosearch() {
    local root result file line
    root=$(command pado) || return

    if ! command -v rg &>/dev/null || ! command -v fzf &>/dev/null; then
        echo "padosearch requires both ripgrep (rg) and fzf" >&2
        return 1
    fi

    __pado_cd "$root" || return

    result=$(
        fzf --ansi --disabled --no-sort --delimiter : \
            --bind "change:reload:sleep 0.1; rg --line-number --color=always --no-heading --smart-case {q} || true" \
            --bind "ctrl-r:reload:sleep 0.1; rg --line-number --color=always --no-heading --smart-case {q} || true" \
            --preview 'bat --color=always --style=numbers --highlight-line {2} {1}' \
            --preview-window 'up,60%,border-bottom,+{2}+3/3' \
            --prompt 'Search> ' \
            --height=90% \
            --layout=reverse \
            | tr -d '\r'
    )

    [[ -z "$result" ]] && return 0

    file=$(echo "$result" | cut -d: -f1)
    line=$(echo "$result" | cut -d: -f2)

    if [[ -n "$file" && -n "$line" ]]; then
        case "${EDITOR:-vi}" in
            nvim|vim) "${EDITOR:-vi}" "+${line}" "$file" ;;
            code) code -g "$file:$line" ;;
            emacsclient*) emacsclient -n "+$line:$file" ;;
            *) "${EDITOR:-vi}" "$file" ;;
        esac
    fi
}

padoedit() {
    local root file
    root=$(command pado) || return

    if command -v fzf &>/dev/null && command -v fd &>/dev/null; then
        __pado_cd "$root" || return

        file=$(fd --type f --strip-cwd-prefix | fzf --no-multi --ansi | tr -d '\r')
        [[ -z "$file" ]] && return 0

        "${EDITOR:-vi}" "$file"
    else
        echo "padoedit requires fzf and fd to be installed" >&2
        return 1
    fi
}

padoswitch() {
    local target
    target="$(command pado switch --print-only "$@")" && __pado_cd "$target"
}

padorecent() {
    padoswitch --recent
}

padostarred() {
    padoswitch --starred
}

padojump() {
    local root action

    if ! command -v fzf &>/dev/null; then
        echo "padojump requires fzf to be installed" >&2
        return 1
    fi

    root="$(command pado query --interactive)" || return
    __pado_cd "$root" || return

    action=$(printf "Find files\nSearch text\nShow tree\n" |
        fzf --prompt 'Choose action> ' --ansi --height=30% --layout=reverse | tr -d '\r')

    [[ -z "$action" ]] && return 0

    case "$action" in
        "Find files") padoedit ;;
        "Search text") padosearch ;;
        "Show tree") padotree ;;
        *) echo "Unknown action: $action" ;;
    esac
}

padoinfo() {
    command padofetch info "$@"
}

padohealth() {
    command padofetch health "$@"
}

padodeps() {
    command padofetch deps "$@"
}

padooutdated() {
    command padofetch outdated "$@"
}

padobuild() {
    command pado build "$@"
}

padocompile() {
    command pado build "$@"
}

padotest() {
    command pado test "$@"
}

padorun() {
    command pado run "$@"
}

padotree() {
    command pado tree
}

padofiles() {
    command pado files "$@"
}

pado_prompt() {
    local info
    info=$(command pado prompt 2>/dev/null)
    if [[ -n "$info" ]]; then
        echo "$info"
    fi
}
