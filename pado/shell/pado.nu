# Pado shell integration for Nushell
# Add this to your env.nu / config.nu:
#   pado init nushell | save -f ~/.pado.nu
#   source ~/.pado.nu

__PADO_HOOK_BLOCK__

# __PADO_CMD_START__
def --env --wrapped __PADO_CMD__ [...rest: string] {
    let args = $rest
    if ($args | is-empty) {
        let root = (^pado | complete)
        if $root.exit_code == 0 {
            let trimmed = ($root.stdout | str trim)
            if ($trimmed | is-not-empty) and ($env.PWD != $trimmed) {
                cd $trimmed
                return
            }
        }
        __PADO_CMD_I__
    } else if ($args | length) == 1 and ($args | first) == "-" {
        cd -
    } else if ($args | length) == 1 and (($args | first) | path type) == "dir" {
        cd ($args | first)
    } else {
        let result = (^pado query --exclude $env.PWD -- ...$args | str trim)
        if ($result | is-not-empty) {
            cd $result
        }
    }
}

def --env --wrapped __PADO_CMD_I__ [...rest: string] {
    let result = (^pado query --interactive -- ...$rest | str trim)
    if ($result | is-not-empty) {
        cd $result
    }
}
# __PADO_CMD_END__

def --env padocd [] {
    let root = (^pado | str trim)
    if ($root | is-not-empty) {
        cd $root
    }
}

def --env --wrapped padoswitch [...rest: string] {
    let target = (^pado switch --print-only ...$rest | str trim)
    if ($target | is-not-empty) {
        cd $target
    }
}

def --wrapped padobuild [...rest: string] {
    ^pado build ...$rest
}

def --wrapped padotest [...rest: string] {
    ^pado test ...$rest
}

def --wrapped padorun [...rest: string] {
    ^pado run ...$rest
}

def --wrapped padoinfo [...rest: string] {
    ^padofetch info ...$rest
}

def --wrapped padohealth [...rest: string] {
    ^padofetch health ...$rest
}

def --wrapped padodeps [...rest: string] {
    ^padofetch deps ...$rest
}

def --wrapped padooutdated [...rest: string] {
    ^padofetch outdated ...$rest
}
