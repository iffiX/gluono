# install.ps1 on Windows, for real, from a directory of a release's files:
# an installer with a changed byte refused, an install, an upgrade over
# itself with the service running, an uninstall, and what each one leaves.
#
#   install_check.ps1 <directory of the release's files>
#
# Each step prints its time. The check changes the account's programs, its
# git configuration and its scheduled tasks, and runs on a CI runner alone.

param([Parameter(Mandatory = $true)][string]$Release)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$Release = (Resolve-Path -LiteralPath $Release).Path
$Script = Join-Path $Release 'install.ps1'
$ServiceWaitSeconds = 30
$Folder = Join-Path $env:LOCALAPPDATA 'Gluono'
$Program = Join-Path $Folder 'gluono.exe'
$ConfigRoot = Join-Path $env:APPDATA 'Gluono'
$Task = "Gluono_$env:USERNAME"

function Write-Step {
    param([string]$Name)
    Write-Output ''
    Write-Output "== $Name"
    $script:Started = Get-Date
}

function Write-Took {
    Write-Output "== took $([int]((Get-Date) - $script:Started).TotalSeconds) s"
}

# Polls `gluono settings show` until a line matches, up to the wait.
function Wait-Status {
    param([string]$Pattern)
    $deadline = (Get-Date).AddSeconds($ServiceWaitSeconds)
    while (-not ((& $Program settings show) -match $Pattern)) {
        if ((Get-Date) -gt $deadline) {
            & $Program settings show
            throw "no status line matches '$Pattern' after $ServiceWaitSeconds s"
        }
        Start-Sleep -Seconds 2
    }
}

# Runs install.ps1 as a person pastes it, with its options, in a PowerShell
# of its own, and returns its exit code.
function Invoke-Script {
    param([string]$AssetDir, [string[]]$Options)
    $env:GLUONO_ASSET_DIR = $AssetDir
    $quoted = ($Options | ForEach-Object { "'$_'" }) -join ' '
    $command = "& ([scriptblock]::Create((Get-Content -Raw -LiteralPath '$Script'))) $quoted"
    & pwsh -NoProfile -NonInteractive -Command $command | Out-Host
    return $LASTEXITCODE
}

function Get-KeptFiles {
    Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $ConfigRoot 'config.json'), (Join-Path $ConfigRoot 'secrets.json') |
        ForEach-Object { "$($_.Hash) $(Split-Path -Leaf $_.Path)" }
}

# The account's Path, as stored.
function Get-UserPath {
    return [Environment]::GetEnvironmentVariable('Path', 'User')
}

# The account's Path holds one folder for the check: a Path of one folder is
# the case where PowerShell returns a string and not an array.
$PathBefore = 'C:\gluono-check-path'
[Environment]::SetEnvironmentVariable('Path', $PathBefore, 'User')

$marker = Get-Date

Write-Step 'refused: the installer with its last byte changed'
$changed = Join-Path ([IO.Path]::GetTempPath()) 'gluono-changed'
Remove-Item -LiteralPath $changed -Recurse -Force -ErrorAction SilentlyContinue
Copy-Item -LiteralPath $Release -Destination $changed -Recurse
$installer = Get-ChildItem -LiteralPath $changed -Filter 'gluono_*_windows_x86_64_setup.exe' | Select-Object -First 1
$bytes = [IO.File]::ReadAllBytes($installer.FullName)
$bytes[$bytes.Length - 1] = $bytes[$bytes.Length - 1] -bxor 1
[IO.File]::WriteAllBytes($installer.FullName, $bytes)
$code = Invoke-Script $changed @('--yes')
Write-Output "exit $code"
if ($code -eq 0) { throw 'the changed installer was installed' }
if (Test-Path -LiteralPath $Program) { throw "$Program exists after the refusal" }
Write-Took

Write-Step 'install'
$code = Invoke-Script $Release @('--yes')
if ($code -ne 0) { throw "install.ps1 exited with $code" }
& $Program --version
Write-Output "Path of the account: $(Get-UserPath)"
if ((Get-UserPath) -ne "$PathBefore;$Folder") { throw "the account's Path is '$(Get-UserPath)', not '$PathBefore;$Folder'" }
Get-ChildItem -LiteralPath $Folder | ForEach-Object { $_.Name }
Get-ChildItem -LiteralPath ([Environment]::GetFolderPath('Programs')) -Filter 'Gluono*' | ForEach-Object { "Start menu: $($_.Name)" }
Write-Took

Write-Step 'status'
Wait-Status '^Service: .* Gluono '
& $Program settings show
Write-Took

Write-Step 'upgrade over itself, with the service running'
$before = Get-KeptFiles
Get-Process gluono, gluono_gui -ErrorAction SilentlyContinue | ForEach-Object { "running: $($_.Id) $($_.Path)" }
$servicePid = (Get-Process gluono | Where-Object { $_.Path -eq $Program } | Select-Object -First 1).Id
Write-Output "service process before: $servicePid"
$code = Invoke-Script $Release @('--yes')
if ($code -ne 0) { throw "install.ps1 exited with $code" }
Wait-Status '^Service: .* Gluono '
$after = Get-KeptFiles
$after
if (($before -join "`n") -ne ($after -join "`n")) { throw 'config.json or secrets.json changed' }
$newPid = (Get-Process gluono | Where-Object { $_.Path -eq $Program } | Select-Object -First 1).Id
Write-Output "service process after: $newPid"
if ($newPid -eq $servicePid) { throw 'the upgrade left the old service running' }
& $Program settings show | Select-String -Pattern '^(Registration|Service):'
Write-Took

Write-Step 'the installer alone, as a double click runs it, over the running service'
$installer = Get-ChildItem -LiteralPath $Release -Filter 'gluono_*_windows_x86_64_setup.exe' | Select-Object -First 1
$run = Start-Process -FilePath $installer.FullName -ArgumentList '/S' -Wait -PassThru
Write-Output "setup.exe /S exited with $($run.ExitCode)"
$alive = Get-Process -Id $newPid -ErrorAction SilentlyContinue
Write-Output "the installer's hook stopped the service: $(-not $alive)"
if ($alive) { throw 'the installer replaced its files with the service still running' }
& $Program install --yes | Select-Object -Last 1
Wait-Status '^Service: .* Gluono '
Write-Took

Write-Step 'uninstall'
$address = ((& $Program settings show) -match '^Service: ' | Select-Object -First 1) -replace '^Service: (\S+) .*', '$1'
$port = [int]($address -replace '^.*:', '')
$code = Invoke-Script $Release @('--uninstall', '--yes')
if ($code -ne 0) { throw "install.ps1 --uninstall exited with $code" }
if (Test-Path -LiteralPath $Program) { throw "$Program is still there" }
$listening = Get-NetTCPConnection -LocalAddress 127.0.0.1 -LocalPort $port -State Listen -ErrorAction SilentlyContinue
if ($listening) { throw "something still listens on $address" }
& schtasks.exe /Query /TN $Task 2>$null | Out-Null
if ($LASTEXITCODE -eq 0) { throw "the task $Task is still there" }
if ((Get-UserPath) -ne $PathBefore) { throw "the account's Path is '$(Get-UserPath)' after the uninstall, not '$PathBefore'" }
Write-Took

Write-Step 'left behind'
foreach ($root in @($ConfigRoot, $Folder)) {
    if (Test-Path -LiteralPath $root) {
        Get-ChildItem -LiteralPath $root -Recurse -Force | Where-Object { $_.LastWriteTime -ge $marker } |
            ForEach-Object { $_.FullName }
    } else {
        Write-Output "${root}: gone"
    }
}
Write-Output "uninstall key: $(Test-Path -LiteralPath 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Gluono')"
Write-Output "Path of the account: $(Get-UserPath)"
$include = & git config --global --get-all include.path
if ($LASTEXITCODE -ne 0) { $include = 'none' }
Write-Output "include.path: $include"
exit 0
