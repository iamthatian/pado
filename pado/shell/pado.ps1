# Pado shell integration for PowerShell
# Add this to your $PROFILE:
#   Invoke-Expression (& { (pd init powershell | Out-String) })

function __pado_cd {
    param([string]$Path)
    Set-Location -LiteralPath $Path
    if ($env:PADO_ECHO -eq "1") {
        Write-Output $PWD.Path
    }
}

__PADO_HOOK_BLOCK__

# __PADO_CMD_START__
function __PADO_CMD__ {
    if ($args.Count -eq 0) {
        $root = (& pd 2>$null | Out-String).Trim()
        if ($LASTEXITCODE -eq 0 -and $root -and ($PWD.Path -ne $root)) {
            __pado_cd $root
        } else {
            __PADO_CMD_I__
        }
    } elseif ($args.Count -eq 1 -and $args[0] -eq "-") {
        Set-Location -
    } elseif ($args.Count -eq 1 -and (Test-Path -LiteralPath $args[0] -PathType Container)) {
        __pado_cd $args[0]
    } else {
        $result = (& pd query --exclude $PWD.Path -- @args | Out-String).Trim()
        if ($LASTEXITCODE -eq 0 -and $result) {
            __pado_cd $result
        }
    }
}

function __PADO_CMD_I__ {
    $result = (& pd query --interactive -- @args | Out-String).Trim()
    if ($LASTEXITCODE -eq 0 -and $result) {
        __pado_cd $result
    }
}
# __PADO_CMD_END__

function pdcd {
    $root = (& pd | Out-String).Trim()
    if ($LASTEXITCODE -eq 0 -and $root) {
        __pado_cd $root
    }
}

function pdswitch {
    $target = (& pd switch --print-only @args | Out-String).Trim()
    if ($LASTEXITCODE -eq 0 -and $target) {
        __pado_cd $target
    }
}

function pdbuild { & pd build @args }
function pdtest { & pd test @args }
function pdrun { & pd run @args }
function pdinfo { & padofetch info @args }
function pdhealth { & padofetch health @args }
function pddeps { & padofetch deps @args }
function pdoutdated { & padofetch outdated @args }
