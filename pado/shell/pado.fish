# Pado shell integration for fish
# Add this to your ~/.config/fish/config.fish:
#   pado init fish | source

function __pado_cd
    builtin cd $argv
    or return
    if test "$PADO_ECHO" = "1"
        echo $PWD
    end
end

__PADO_HOOK_BLOCK__

# __PADO_CMD_START__
function __PADO_CMD__
    set -l argc (count $argv)
    if test $argc -eq 0
        set -l root (command pado 2>/dev/null)
        if test $status -eq 0 -a -n "$root" -a "$PWD" != "$root"
            __pado_cd "$root"
        else
            __PADO_CMD_I__
        end
    else if test $argc -eq 1 -a "$argv[1]" = "-"
        __pado_cd -
    else if test $argc -eq 1 -a -d "$argv[1]"
        __pado_cd "$argv[1]"
    else
        set -l result (command pado query --exclude "$PWD" -- $argv)
        and __pado_cd "$result"
    end
end

function __PADO_CMD_I__
    set -l result (command pado query --interactive -- $argv)
    and __pado_cd "$result"
end
# __PADO_CMD_END__

function padocd
    set -l root (command pado)
    or return
    __pado_cd "$root"
end

function padofind
    set -l root (command pado)
    or return
    if command -v fzf >/dev/null; and command -v fd >/dev/null
        __pado_cd "$root"; and fd --type f | fzf
    else
        echo "padofind requires fzf and fd to be installed" >&2
        return 1
    end
end

function padogrep
    set -l root (command pado)
    or return
    if command -v rg >/dev/null
        __pado_cd "$root"; and rg $argv
    else
        echo "padogrep requires ripgrep (rg) to be installed" >&2
        return 1
    end
end

function padosearch
    set -l root (command pado)
    or return

    if not type -q rg; or not type -q fzf
        echo "padosearch requires both ripgrep (rg) and fzf" >&2
        return 1
    end

    __pado_cd "$root"; or return

    set -l result (fzf --ansi --disabled --no-sort --delimiter : \
        --bind "change:reload:sleep 0.1; rg --line-number --color=always --no-heading --smart-case {q} || true" \
        --bind "ctrl-r:reload:sleep 0.1; rg --line-number --color=always --no-heading --smart-case {q} || true" \
        --preview 'bat --color=always --style=numbers --highlight-line {2} {1}' \
        --preview-window 'up,60%,border-bottom,+{2}+3/3' \
        --prompt 'Search> ' \
        --height=90% \
        --layout=reverse | tr -d '\r')

    test -z "$result"; and return

    set -l file (echo $result | cut -d: -f1)
    set -l line (echo $result | cut -d: -f2)

    if test -n "$file" -a -n "$line"
        switch "$EDITOR"
            case nvim vim
                eval "$EDITOR +$line $file"
            case code
                eval "code -g $file:$line"
            case 'emacsclient*'
                eval "emacsclient -n +$line:$file"
            case '*'
                eval "$EDITOR $file"
        end
    end
end

function padoedit
    set -l root (command pado)
    or return

    if command -v fzf >/dev/null; and command -v fd >/dev/null
        __pado_cd "$root"; or return

        set -l file (fd --type f --strip-cwd-prefix | fzf --no-multi --ansi | tr -d '\r')
        if test -n "$file"
            eval "$EDITOR" "$file"
        end
    else
        echo "padoedit requires fzf and fd to be installed" >&2
        return 1
    end
end

function padoswitch
    set -l target (command pado switch --print-only $argv)
    and __pado_cd "$target"
end

function padorecent
    padoswitch --recent
end

function padostarred
    padoswitch --starred
end

function padojump
    if not type -q fzf
        echo "padojump requires fzf to be installed" >&2
        return 1
    end

    set -l root (command pado query --interactive)
    or return
    __pado_cd "$root"; or return

    set -l action (printf "Find files\nSearch text\nShow tree\n" |
        fzf --prompt 'Choose action> ' --ansi --height=30% --layout=reverse | tr -d '\r')

    test -z "$action"; and return

    switch $action
        case "Find files"
            padoedit
        case "Search text"
            padosearch
        case "Show tree"
            padotree
        case '*'
            echo "Unknown action: $action"
    end
end

function padoinfo
    command padofetch info $argv
end

function padohealth
    command padofetch health $argv
end

function padodeps
    command padofetch deps $argv
end

function padooutdated
    command padofetch outdated $argv
end

function padobuild
    command pado build $argv
end

function padocompile
    command pado build $argv
end

function padotest
    command pado test $argv
end

function padorun
    command pado run $argv
end

function padotree
    command pado tree
end

function padofiles
    command pado files $argv
end

function pado_prompt
    set -l info (command pado prompt 2>/dev/null)
    if test -n "$info"
        echo -n "[$info]"
    end
end
