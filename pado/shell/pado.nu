# Pado shell integration for Nushell
# Add this to your env.nu / config.nu:
#   pd init nushell | save -f ~/.pado.nu
#   source ~/.pado.nu

__PADO_HOOK_BLOCK__

# __PADO_CMD_START__
def --env --wrapped __PADO_CMD__ [...rest: string] {
    let args = $rest
    if ($args | is-empty) {
        let root = (^pd | complete)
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
        let result = (^pd query --exclude $env.PWD -- ...$args | str trim)
        if ($result | is-not-empty) {
            cd $result
        }
    }
}

def --env --wrapped __PADO_CMD_I__ [...rest: string] {
    let result = (^pd query --interactive -- ...$rest | str trim)
    if ($result | is-not-empty) {
        cd $result
    }
}
# __PADO_CMD_END__

def --env pdcd [] {
    let root = (^pd | str trim)
    if ($root | is-not-empty) {
        cd $root
    }
}

def --env --wrapped pdswitch [...rest: string] {
    let target = (^pd switch --print-only ...$rest | str trim)
    if ($target | is-not-empty) {
        cd $target
    }
}

def --wrapped pdbuild [...rest: string] {
    ^pd build ...$rest
}

def --wrapped pdtest [...rest: string] {
    ^pd test ...$rest
}

def --wrapped pdrun [...rest: string] {
    ^pd run ...$rest
}

def --wrapped pdinfo [...rest: string] {
    ^padofetch info ...$rest
}

def --wrapped pdhealth [...rest: string] {
    ^padofetch health ...$rest
}

def --wrapped pddeps [...rest: string] {
    ^padofetch deps ...$rest
}

def --wrapped pdoutdated [...rest: string] {
    ^padofetch outdated ...$rest
}
