# Pado shell integration for bash
# Add this to your ~/.bashrc or ~/.bash_profile:
#   eval "$(pd init bash)"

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
        if root="$(command pd 2>/dev/null)" && [[ -n "$root" && "$PWD" != "$root" ]]; then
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
        result="$(command pd query --exclude "$PWD" -- "$@")" && __pado_cd "$result"
    fi
}

__PADO_CMD_I__() {
    local result
    result="$(command pd query --interactive -- "$@")" && __pado_cd "$result"
}
# __PADO_CMD_END__

pdcd() {
    local root
    root=$(command pd) || return
    __pado_cd "$root"
}

pdfind() {
    local root
    root=$(command pd) || return
    if command -v fzf &>/dev/null && command -v fd &>/dev/null; then
        (__pado_cd "$root" && fd --type f | fzf)
    else
        echo "pdfind requires fzf and fd to be installed" >&2
        return 1
    fi
}

pdgrep() {
    local root
    root=$(command pd) || return
    if command -v rg &>/dev/null; then
        (__pado_cd "$root" && rg "$@")
    else
        echo "pdgrep requires ripgrep (rg) to be installed" >&2
        return 1
    fi
}

pdsearch() {
    local root result file line
    root=$(command pd) || return

    if ! command -v rg &>/dev/null || ! command -v fzf &>/dev/null; then
        echo "pdsearch requires both ripgrep (rg) and fzf" >&2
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

pdedit() {
    local root file
    root=$(command pd) || return

    if command -v fzf &>/dev/null && command -v fd &>/dev/null; then
        __pado_cd "$root" || return

        file=$(fd --type f --strip-cwd-prefix | fzf --no-multi --ansi | tr -d '\r')
        [[ -z "$file" ]] && return 0

        "${EDITOR:-vi}" "$file"
    else
        echo "pdedit requires fzf and fd to be installed" >&2
        return 1
    fi
}

pdswitch() {
    local target
    target="$(command pd switch --print-only "$@")" && __pado_cd "$target"
}

pdrecent() {
    pdswitch --recent
}

pdstarred() {
    pdswitch --starred
}

pdjump() {
    local root action

    if ! command -v fzf &>/dev/null; then
        echo "pdjump requires fzf to be installed" >&2
        return 1
    fi

    root="$(command pd query --interactive)" || return
    __pado_cd "$root" || return

    action=$(printf "Find files\nSearch text\nShow tree\n" |
        fzf --prompt 'Choose action> ' --ansi --height=30% --layout=reverse | tr -d '\r')

    [[ -z "$action" ]] && return 0

    case "$action" in
        "Find files") pdedit ;;
        "Search text") pdsearch ;;
        "Show tree") pdtree ;;
        *) echo "Unknown action: $action" ;;
    esac
}

pdinfo() {
    command padofetch info "$@"
}

pdhealth() {
    command padofetch health "$@"
}

pddeps() {
    command padofetch deps "$@"
}

pdoutdated() {
    command padofetch outdated "$@"
}

pdbuild() {
    command pd build "$@"
}

pdcompile() {
    command pd build "$@"
}

pdtest() {
    command pd test "$@"
}

pdrun() {
    command pd run "$@"
}

pdtree() {
    command pd tree
}

pdfiles() {
    command pd files "$@"
}

pd_prompt() {
    local info
    info=$(command pd prompt 2>/dev/null)
    if [[ -n "$info" ]]; then
        echo "$info"
    fi
}
