# install.ps1 on Windows, for real, from a directory of a release's files:
# the MSI's tables with no launch box and no start of the window after the
# install, and its actions that ask the programs to quit and start them
# again in order, an MSI with a changed byte refused, an install, an
# upgrade from an older release with the window running, an upgrade over
# itself without --yes and with no terminal and the service alone running,
# an upgrade from another build with this account's service, the window
# and a second account's service running, an upgrade back with the window
# hidden to the tray, an uninstall, and what each one leaves. After each
# upgrade the service and the window that ran run again as new processes,
# the window started with --return and shown or hidden as it was; the
# second account, which has no desktop session, gets nothing.
# The release's gluono is checked for the Google client: with
# $env:GLUONO_GOOGLE_CLIENT_REQUIRED set to true, as a tagged release sets it,
# a program without it fails the check.
#
#   install_check.ps1 <directory of the release's files> <directory of another build's MSI> [<directory of an older release's files>]
#
# Each step prints its time, and each msiexec run prints what Restart
# Manager and the MSI's actions did, from msiexec's log. The check changes
# the machine's programs, its Path and its accounts, this account's git
# configuration and its Run value, and a second account whose service the
# check's own scheduled task starts, and runs on a CI runner alone.

param(
    [Parameter(Mandatory = $true)][string]$Release,
    [Parameter(Mandatory = $true)][string]$OtherBuild,
    [string]$OlderRelease
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$Release = (Resolve-Path -LiteralPath $Release).Path
$OtherBuild = (Resolve-Path -LiteralPath $OtherBuild).Path
if ($OlderRelease) { $OlderRelease = (Resolve-Path -LiteralPath $OlderRelease).Path }
$Script = Join-Path $Release 'install.ps1'
$ServiceWaitSeconds = 30
$WindowWaitSeconds = 10
$Folder = Join-Path $env:ProgramFiles 'Gluono'
$Program = Join-Path $Folder 'gluono.exe'
$Windowless = Join-Path $Folder 'gluonow.exe'
$Window = Join-Path $Folder 'gluono_gui.exe'
$Programs = @($Program, $Windowless, $Window)
$ConfigRoot = Join-Path $env:APPDATA 'Gluono'
$RunKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$ApprovedKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run'
$RunValueName = 'Gluono'
$MsiexecLog = Join-Path ([IO.Path]::GetTempPath()) 'gluono_msiexec.log'
# The second account, a lab value.
$SecondName = 'gluonocheck'
$SecondPassword = 'Gl-check-123'
$SecondTask = 'gluono_check_second'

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
    param([string]$AssetDir, [string[]]$Options, [string]$ScriptPath = $Script)
    $env:GLUONO_ASSET_DIR = $AssetDir
    $quoted = ($Options | ForEach-Object { "'$_'" }) -join ' '
    $command = "& ([scriptblock]::Create((Get-Content -Raw -LiteralPath '$ScriptPath'))) $quoted"
    & pwsh -NoProfile -NonInteractive -Command $command | Out-Host
    return $LASTEXITCODE
}

# What Restart Manager and the MSI's actions did in the last msiexec run,
# and each action that took 5 s or more.
function Write-MsiexecLines {
    Select-String -LiteralPath $MsiexecLog -Pattern 'RESTART MANAGER|WixQuietExec64|GluonoPrograms|GluonoReturns|Stopping \d+|Asked \d+|Programs asked|No request pipe|Recorded the return|Started gluono_return|Services started again|No desktop session|Deleted the task|reboot|in use|exit code|Exit code' |
        ForEach-Object { "msiexec: $($_.Line.Trim())" }
    $starts = @{}
    foreach ($line in Get-Content -LiteralPath $MsiexecLog) {
        if ($line -match '^Action (start|ended) (\d+:\d+:\d+): ([^.]+)\.') {
            $time = [TimeSpan]::Parse($Matches[2])
            if ($Matches[1] -eq 'start') {
                $starts[$Matches[3]] = $time
            } elseif ($starts.ContainsKey($Matches[3])) {
                $took = ($time - $starts[$Matches[3]]).TotalSeconds
                if ($took -ge 5) { "msiexec: $($Matches[3]) took $took s" }
            }
        }
    }
    # The 40 lines before the first action that failed.
    $lines = @(Get-Content -LiteralPath $MsiexecLog)
    for ($index = 0; $index -lt $lines.Count; $index++) {
        if ($lines[$index] -match 'Return value 3\.') {
            $lines[[Math]::Max(0, $index - 40)..$index] | ForEach-Object { "msiexec failed: $_" }
            break
        }
    }
}

# The rows a query of an MSI's tables returns, each one line of its first
# columns joined by ' | '.
function Get-MsiRows {
    param([string]$Path, [string]$Query, [int]$Columns)
    $installer = New-Object -ComObject WindowsInstaller.Installer
    $database = $installer.GetType().InvokeMember('OpenDatabase', 'InvokeMethod', $null, $installer, @($Path, 0))
    $view = $database.GetType().InvokeMember('OpenView', 'InvokeMethod', $null, $database, @($Query))
    $rows = @()
    try {
        $view.GetType().InvokeMember('Execute', 'InvokeMethod', $null, $view, $null) | Out-Null
        while ($true) {
            $record = $view.GetType().InvokeMember('Fetch', 'InvokeMethod', $null, $view, $null)
            if ($null -eq $record) { break }
            $fields = foreach ($column in 1..$Columns) {
                $record.GetType().InvokeMember('StringData', 'GetProperty', $null, $record, $column)
            }
            $rows += ($fields -join ' | ')
        }
    } finally {
        $view.GetType().InvokeMember('Close', 'InvokeMethod', $null, $view, $null) | Out-Null
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($view)
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($database)
    }
    return , $rows
}

function Get-KeptFiles {
    Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $ConfigRoot 'config.json'), (Join-Path $ConfigRoot 'secrets.json') |
        ForEach-Object { "$($_.Hash) $(Split-Path -Leaf $_.Path)" }
}

# The processes of the install folder, of every account.
function Get-FolderProcesses {
    @(Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith("$Folder\", 'OrdinalIgnoreCase') })
}

function Write-FolderProcesses {
    Get-FolderProcesses | ForEach-Object {
        $owner = Invoke-CimMethod -InputObject $_ -MethodName GetOwner
        "running: $($_.ProcessId) $($owner.User) $($_.CommandLine)"
    }
}

# The service process of this account: gluonow.exe with `serve`.
function Get-ServicePid {
    (Get-FolderProcesses | Where-Object { $_.Name -eq 'gluonow.exe' -and $_.CommandLine -match ' serve' } |
        Where-Object { (Invoke-CimMethod -InputObject $_ -MethodName GetOwner).User -eq $env:USERNAME } |
        Select-Object -First 1).ProcessId
}

# Checks that the last msiexec run copied each of the three programs.
function Test-ProgramsCopied {
    foreach ($file in $Programs) {
        $name = [regex]::Escape((Split-Path -Leaf $file))
        if (-not (Select-String -LiteralPath $MsiexecLog -Pattern "Executing op: FileCopy\(.*DestName=[^,]*$name," -Quiet)) {
            throw "msiexec did not copy $file"
        }
    }
    Write-Output 'copied: gluono.exe, gluonow.exe, gluono_gui.exe'
}

# Checks that the account's Run value starts gluonow.exe serve at log on,
# and that the service it runs is gluonow.exe with no console of its own.
function Test-ServiceRunValue {
    $data = (Get-ItemProperty -LiteralPath $RunKey -Name $RunValueName -ErrorAction SilentlyContinue).$RunValueName
    if (-not $data) { throw "the Run value $RunValueName is not there" }
    Write-Output "Run value: $data"
    if ($data -ne "`"$Windowless`" serve") { throw "the Run value starts '$data', not `"$Windowless`" serve" }
    $approved = (Get-ItemProperty -LiteralPath $ApprovedKey -Name $RunValueName -ErrorAction SilentlyContinue).$RunValueName
    if ($approved -and ($approved[0] % 2) -ne 0) { throw 'the start at log on is off' }
    $servicePid = Get-ServicePid
    if (-not $servicePid) { throw 'no gluonow.exe serve of this account runs' }
    $consoles = @(Get-CimInstance Win32_Process -Filter "Name = 'conhost.exe'" | Where-Object { $_.ParentProcessId -eq $servicePid })
    Write-Output "service process: $servicePid, console hosts under it: $($consoles.Count)"
    if ($consoles.Count -ne 0) { throw "the service $servicePid has a console host" }
}

# The entries of the system Path that name the install folder.
function Get-PathEntries {
    @(([Environment]::GetEnvironmentVariable('Path', 'Machine')).Split(';') |
        Where-Object { $_.TrimEnd('\') -eq $Folder })
}

# Starts the window and waits until it runs, and returns its process id.
function Start-Window {
    $started = Start-Process -FilePath $Window -PassThru
    $deadline = (Get-Date).AddSeconds($WindowWaitSeconds)
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Seconds 2
        if (-not (Get-Process -Id $started.Id -ErrorAction SilentlyContinue)) {
            throw "the window exited after it started"
        }
    }
    return $started.Id
}

# The window processes of this account: gluono_gui.exe.
function Get-WindowProcesses {
    @(Get-FolderProcesses | Where-Object { $_.Name -eq 'gluono_gui.exe' } |
        Where-Object { (Invoke-CimMethod -InputObject $_ -MethodName GetOwner).User -eq $env:USERNAME })
}

# Whether a process has a visible main window, read in this session.
function Test-WindowShown {
    param([int]$ProcessId)
    $process = Get-Process -Id $ProcessId -ErrorAction SilentlyContinue
    return [bool]($process -and $process.MainWindowHandle -ne [IntPtr]::Zero)
}

# Waits until the window an upgrade started again runs, checks that it is a
# new process of this account started with --return and shown or hidden
# as asked, and returns its process id.
function Test-WindowReturned {
    param([int[]]$Before, [bool]$IsHidden)
    $deadline = (Get-Date).AddSeconds($ServiceWaitSeconds)
    do {
        Start-Sleep -Seconds 1
        $window = Get-WindowProcesses | Where-Object { $Before -notcontains $_.ProcessId } | Select-Object -First 1
    } until ($window -or (Get-Date) -gt $deadline)
    if (-not $window) { throw 'the window did not open again' }
    Write-Host "window: $($Before -join ', ') before, $($window.ProcessId) after, session $($window.SessionId), $($window.CommandLine)"
    if ($window.CommandLine -notmatch '\s--return(\s|$)') { throw "the window $($window.ProcessId) was not started with --return" }
    if ($window.SessionId -ne $script:Session) {
        Write-Host "the window runs in session $($window.SessionId), and this check in $($script:Session): shown or hidden is not read"
        return $window.ProcessId
    }
    $deadline = (Get-Date).AddSeconds($WindowWaitSeconds)
    while (-not (Test-WindowShown $window.ProcessId) -and (Get-Date) -lt $deadline -and -not $IsHidden) { Start-Sleep -Seconds 1 }
    if ($IsHidden) { Start-Sleep -Seconds 3 }
    $shown = Test-WindowShown $window.ProcessId
    Write-Host "the window is shown: $shown"
    if ($shown -eq $IsHidden) { throw "the window is shown: $shown, and was to be hidden: $IsHidden" }
    return $window.ProcessId
}

# Checks that no task of the return is left.
function Test-NoReturnTasks {
    $tasks = @(Get-ScheduledTask -TaskName 'gluono_return_*' -ErrorAction SilentlyContinue)
    Write-Output "tasks of the return left: $($tasks.Count)"
    if ($tasks.Count -ne 0) { throw "tasks of the return are left: $($tasks.TaskName -join ', ')" }
}

$PathBefore = [Environment]::GetEnvironmentVariable('Path', 'Machine')
$UserPathBefore = [Environment]::GetEnvironmentVariable('Path', 'User')
$marker = Get-Date
$Session = [Diagnostics.Process]::GetCurrentProcess().SessionId

Write-Step 'the sessions of the runner'
Write-Output "this check: session $Session, account $env:USERNAME"
Get-CimInstance Win32_Process -Filter "Name = 'explorer.exe'" | ForEach-Object {
    "explorer.exe: session $($_.SessionId), account $((Invoke-CimMethod -InputObject $_ -MethodName GetOwner).User)"
}
$lua = (Get-ItemProperty -Path 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Policies\System' -Name EnableLUA -ErrorAction SilentlyContinue).EnableLUA
Write-Output "User Account Control, EnableLUA: $lua"
Write-Took

Write-Step "the MSI's tables: no launch box, no start of the window"
$msi = (Get-ChildItem -LiteralPath $Release -Filter 'gluono_*_windows_x86_64.msi' | Select-Object -First 1).FullName
$boxes = Get-MsiRows $msi "SELECT Property, Value FROM Property WHERE Property = 'WIXUI_EXITDIALOGOPTIONALCHECKBOX' OR Property = 'WIXUI_EXITDIALOGOPTIONALCHECKBOXTEXT'" 2
$exitEvents = Get-MsiRows $msi "SELECT Dialog_, Control_, Event, Argument, Condition FROM ControlEvent WHERE Dialog_ = 'ExitDialog'" 5
$launchSequence = Get-MsiRows $msi "SELECT Action, Condition, Sequence FROM InstallExecuteSequence WHERE Action = 'LaunchApplication'" 3
$launchAction = Get-MsiRows $msi "SELECT Action, Type, Source, Target FROM CustomAction WHERE Action = 'LaunchApplication'" 4
$secure = Get-MsiRows $msi "SELECT Value FROM Property WHERE Property = 'SecureCustomProperties'" 1
Write-Output "Property rows of the box: $($boxes.Count)"
Write-Output "ControlEvent rows of ExitDialog:"
$exitEvents | ForEach-Object { Write-Output "  $_" }
Write-Output "InstallExecuteSequence rows of LaunchApplication: $($launchSequence.Count)"
Write-Output "CustomAction rows of LaunchApplication: $($launchAction.Count)"
Write-Output "SecureCustomProperties: $($secure -join '')"
if ($boxes.Count -ne 0) { throw "the Property table holds the box: $($boxes -join '; ')" }
if (@($exitEvents | Where-Object { $_ -match 'LaunchApplication' }).Count -ne 0) { throw 'a ControlEvent of ExitDialog names LaunchApplication' }
if ($launchSequence.Count -ne 0) { throw 'InstallExecuteSequence names LaunchApplication' }
if ($launchAction.Count -ne 0) { throw 'the CustomAction table holds LaunchApplication' }
if (($secure -join '') -match 'AUTOLAUNCHAPP|LAUNCHAPPARGS') { throw 'SecureCustomProperties names a launch property' }
$order = @{}
$sequence = Get-MsiRows $msi 'SELECT Action, Sequence FROM InstallExecuteSequence' 2
foreach ($row in $sequence) {
    $fields = $row -split ' \| '
    $order[$fields[0]] = [int]$fields[1]
}
foreach ($action in @('InstallInitialize', 'RemoveExistingProducts', 'ForgetGluonoReturns', 'AskGluonoPrograms', 'InstallFiles', 'ReturnGluonoPrograms', 'InstallFinalize', 'StopGluonoPrograms')) {
    Write-Output "InstallExecuteSequence: $action $($order[$action])"
}
if ($order.ContainsKey('StopGluonoPrograms')) { throw 'the MSI still holds StopGluonoPrograms' }
if (-not ($order['InstallInitialize'] -lt $order['RemoveExistingProducts'] -and
        $order['RemoveExistingProducts'] -lt $order['ForgetGluonoReturns'] -and $order['ForgetGluonoReturns'] -lt $order['AskGluonoPrograms'] -and
        $order['AskGluonoPrograms'] -lt $order['InstallFiles'] -and $order['InstallFiles'] -lt $order['ReturnGluonoPrograms'] -and
        $order['ReturnGluonoPrograms'] -lt $order['InstallFinalize'])) {
    throw 'the actions of the return are out of order'
}
Write-Took

Write-Step 'refused: the MSI with its last byte changed'
$changed = Join-Path ([IO.Path]::GetTempPath()) 'gluono-changed'
Remove-Item -LiteralPath $changed -Recurse -Force -ErrorAction SilentlyContinue
Copy-Item -LiteralPath $Release -Destination $changed -Recurse
$package = Get-ChildItem -LiteralPath $changed -Filter 'gluono_*_windows_x86_64.msi' | Select-Object -First 1
$bytes = [IO.File]::ReadAllBytes($package.FullName)
$bytes[$bytes.Length - 1] = $bytes[$bytes.Length - 1] -bxor 1
[IO.File]::WriteAllBytes($package.FullName, $bytes)
$code = Invoke-Script $changed @('--yes')
Write-Output "exit $code"
if ($code -eq 0) { throw 'the changed MSI was installed' }
if (Test-Path -LiteralPath $Program) { throw "$Program exists after the refusal" }
Write-Took

if ($OlderRelease) {
    Write-Step 'install of the older release, with its own install.ps1'
    $code = Invoke-Script $OlderRelease @('--yes') (Join-Path $OlderRelease 'install.ps1')
    if ($code -ne 0) { throw "the older release's install.ps1 exited with $code" }
    & $Program --version
    Wait-Status '^Service: .* Gluono '
    Write-Took
    Write-Step 'upgrade from the older release, with the service and the window running'
    $windowPid = Start-Window
    $servicePid = Get-ServicePid
    Write-FolderProcesses
    $before = @(Get-FolderProcesses | ForEach-Object { $_.ProcessId })
} else {
    Write-Step 'install'
}
$code = Invoke-Script $Release @('--yes')
Write-MsiexecLines
if ($code -ne 0) { throw "install.ps1 exited with $code" }
if ($OlderRelease) {
    $left = @($before | Where-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue })
    if ($left.Count -ne 0) { throw "the upgrade left $($left -join ', ') running" }
    Wait-Status '^Service: .* Gluono '
    $newPid = Get-ServicePid
    $windows = @(Get-WindowProcesses)
    Write-Output "service process: $servicePid, then $newPid; window $windowPid, then $(@($windows | ForEach-Object { $_.ProcessId }) -join ', ')"
    if (-not $newPid -or $newPid -eq $servicePid) { throw 'the upgrade left the old service running, or started none' }
    # The older MSI's removal ends every program before the new MSI asks.
    if ($windows.Count -ne 0) { throw 'a window opened again after an upgrade from the older release' }
    Test-NoReturnTasks
}
& $Program --version
Get-ChildItem -LiteralPath $Folder | ForEach-Object { $_.Name }
foreach ($file in $Programs) {
    if (-not (Test-Path -LiteralPath $file)) { throw "$file is not installed" }
}
$entries = Get-PathEntries
Write-Output "system Path entries of $Folder`: $($entries -join ', ')"
if ($entries.Count -ne 1) { throw "the system Path names $Folder $($entries.Count) times" }
if ([Environment]::GetEnvironmentVariable('Path', 'User') -ne $UserPathBefore) { throw "the account's Path changed" }
$menu = @(Get-ChildItem -LiteralPath ([Environment]::GetFolderPath('CommonPrograms')) -Filter '*Gluono*' | ForEach-Object { $_.Name })
Write-Output "Start menu: $($menu -join ', ')"
if (($menu -join ',') -ne 'Gluono.lnk') { throw "the Start menu holds '$($menu -join ', ')', not Gluono.lnk alone" }
foreach ($desktop in @([Environment]::GetFolderPath('CommonDesktopDirectory'), [Environment]::GetFolderPath('Desktop'))) {
    if (Test-Path -LiteralPath (Join-Path $desktop 'Gluono.lnk')) { throw "a desktop shortcut is in $desktop" }
}
Write-Output 'desktop shortcuts: none'
Write-Took

Write-Step 'status'
Wait-Status '^Service: .* Gluono '
& $Program settings show
Test-ServiceRunValue
Write-Took

Write-Step 'upgrade over itself, with the service running, without --yes and with no terminal'
$before = Get-KeptFiles
$servicePid = Get-ServicePid
Write-FolderProcesses
$code = Invoke-Script $Release @()
Write-MsiexecLines
if ($code -ne 0) { throw "install.ps1 exited with $code" }
Wait-Status '^Service: .* Gluono '
$after = Get-KeptFiles
$after
if (($before -join "`n") -ne ($after -join "`n")) { throw 'config.json or secrets.json changed' }
$newPid = Get-ServicePid
Write-Output "service process: $servicePid, then $newPid"
if (-not $newPid -or $newPid -eq $servicePid) { throw 'the upgrade left the old service running, or started none' }
if ((Get-WindowProcesses).Count -ne 0) { throw 'a window opened after an upgrade with no window running' }
Test-NoReturnTasks
if ((Get-PathEntries).Count -ne 1) { throw 'the system Path names the folder more than once after the upgrade' }
Write-Took

# The answer to a sign-in of a storage that does not exist tells the Google
# client, as client_check.sh reads it, and prints neither of its values.
Write-Step "the Google client of the installed gluono"
$storage = 'gluono-check-no-such-storage'
$answer = & { $ErrorActionPreference = 'Continue'; & $Program storage sign-in $storage 2>&1 | Out-String }
if ($answer -match 'has no client of the Google app') {
    if ($env:GLUONO_GOOGLE_CLIENT_REQUIRED -eq 'true') {
        throw 'the program has no Google client, and a tagged release needs one: the repository''s secrets GLUONO_GOOGLE_CLIENT_ID and GLUONO_GOOGLE_CLIENT_SECRET did not reach the build'
    }
    Write-Output 'the program has no Google client: this run had no secrets GLUONO_GOOGLE_CLIENT_ID and GLUONO_GOOGLE_CLIENT_SECRET, and its Google Drive storages refuse with drive_client_missing'
} elseif ($answer -match "has no storage named $storage") {
    Write-Output 'the program has the Google client'
} else {
    throw "unexpected answer of storage sign-in: $answer"
}
Write-Took

Write-Step "upgrade from another build, with the service, the window and $SecondName's service running"
$other = Join-Path ([IO.Path]::GetTempPath()) 'gluono-other-build'
Remove-Item -LiteralPath $other -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Path $other | Out-Null
$otherPackage = Get-ChildItem -LiteralPath $OtherBuild -Filter 'gluono_*_windows_x86_64.msi' | Select-Object -First 1
Copy-Item -LiteralPath $otherPackage.FullName -Destination $other
"$((Get-FileHash -Algorithm SHA256 -LiteralPath $otherPackage.FullName).Hash.ToLowerInvariant())  $($otherPackage.Name)" |
    Set-Content -LiteralPath (Join-Path $other 'SHA256SUMS')
& net.exe user $SecondName $SecondPassword /add /y | Out-Null
if ($LASTEXITCODE -ne 0) { throw "net user could not add $SecondName" }
# A task with a password runs for an account that may log on as a batch
# job, as an administrator may.
& net.exe localgroup Administrators $SecondName /add | Out-Null
$action = New-ScheduledTaskAction -Execute $Windowless -Argument 'serve'
Register-ScheduledTask -TaskName $SecondTask -Action $action -User $SecondName -Password $SecondPassword -RunLevel Limited -Force | Out-Null
Start-ScheduledTask -TaskName $SecondTask
$deadline = (Get-Date).AddSeconds($ServiceWaitSeconds)
do {
    Start-Sleep -Seconds 2
    $secondPid = (Get-FolderProcesses | Where-Object { (Invoke-CimMethod -InputObject $_ -MethodName GetOwner).User -eq $SecondName } |
        Select-Object -First 1).ProcessId
} until ($secondPid -or (Get-Date) -gt $deadline)
if (-not $secondPid) { throw "$SecondName's service does not run" }
$windowPid = Start-Window
$servicePid = Get-ServicePid
Write-FolderProcesses
$before = @(Get-FolderProcesses | ForEach-Object { $_.ProcessId })
$code = Invoke-Script $other @('--yes')
Write-MsiexecLines
if ($code -ne 0) { throw "install.ps1 exited with $code" }
$left = @($before | Where-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue })
Write-Output "processes of the old build left: $($left.Count)"
if ($left.Count -ne 0) { throw "the upgrade left $($left -join ', ') running" }
Test-ProgramsCopied
Wait-Status '^Service: .* Gluono '
Test-ServiceRunValue
$newPid = Get-ServicePid
Write-Output "service process: $servicePid, then $newPid; window $windowPid stopped; $SecondName's service $secondPid stopped"
if (-not $newPid -or $newPid -eq $servicePid) { throw 'the upgrade left the old service running, or started none' }
$windowPid = Test-WindowReturned -Before $before -IsHidden $false
$secondLeft = @(Get-FolderProcesses | Where-Object { (Invoke-CimMethod -InputObject $_ -MethodName GetOwner).User -eq $SecondName })
Write-Output "$SecondName's programs after the upgrade: $($secondLeft.Count)"
if ($secondLeft.Count -ne 0) { throw "$SecondName, with no desktop session, runs a program again" }
Test-NoReturnTasks
& $Program --version
Unregister-ScheduledTask -TaskName $SecondTask -Confirm:$false
& net.exe user $SecondName /delete | Out-Null
Write-Took

Write-Step 'upgrade back to the release, with the window hidden to the tray'
$window = Get-Process -Id $windowPid
$isHidden = $false
if ($window.SessionId -eq $Session) {
    [void]$window.CloseMainWindow()
    $deadline = (Get-Date).AddSeconds($WindowWaitSeconds)
    while ((Test-WindowShown $windowPid) -and (Get-Date) -lt $deadline) { Start-Sleep -Seconds 1 }
    if (-not (Get-Process -Id $windowPid -ErrorAction SilentlyContinue)) { throw "the window $windowPid ended at its close" }
    if (Test-WindowShown $windowPid) {
        # A window that stays shown at the close is upgraded shown.
        Write-Output "the window $windowPid is still shown after its close: the upgrade runs with it shown"
    } else {
        $isHidden = $true
        Write-Output "window $windowPid hidden to the tray"
    }
}
$servicePid = Get-ServicePid
$before = @(Get-FolderProcesses | ForEach-Object { $_.ProcessId })
$code = Invoke-Script $Release @()
Write-MsiexecLines
if ($code -ne 0) { throw "install.ps1 exited with $code" }
Wait-Status '^Service: .* Gluono '
$newPid = Get-ServicePid
Write-Output "service process: $servicePid, then $newPid"
if (-not $newPid -or $newPid -eq $servicePid) { throw 'the upgrade left the old service running, or started none' }
$windowPid = Test-WindowReturned -Before $before -IsHidden $isHidden
Test-NoReturnTasks
Write-Took

Write-Step 'uninstall'
$address = ((& $Program settings show) -match '^Service: ' | Select-Object -First 1) -replace '^Service: (\S+) .*', '$1'
$port = [int]($address -replace '^.*:', '')
$code = Invoke-Script $Release @('--uninstall', '--yes')
Write-MsiexecLines
if ($code -ne 0) { throw "install.ps1 --uninstall exited with $code" }
foreach ($file in $Programs) {
    if (Test-Path -LiteralPath $file) { throw "$file is still there" }
}
if (Get-Process -Id $windowPid -ErrorAction SilentlyContinue) { throw "the window $windowPid runs after the uninstall" }
if ((Get-FolderProcesses).Count -ne 0) { throw 'a program of the install folder runs after the uninstall' }
Test-NoReturnTasks
$listening = Get-NetTCPConnection -LocalAddress 127.0.0.1 -LocalPort $port -State Listen -ErrorAction SilentlyContinue
if ($listening) { throw "something still listens on $address" }
if (Get-ItemProperty -LiteralPath $RunKey -Name $RunValueName -ErrorAction SilentlyContinue) { throw "the Run value $RunValueName is still there" }
if (Get-ItemProperty -LiteralPath $ApprovedKey -Name $RunValueName -ErrorAction SilentlyContinue) { throw "the StartupApproved value $RunValueName is still there" }
Write-Output 'Run value: gone'
if ([Environment]::GetEnvironmentVariable('Path', 'Machine') -ne $PathBefore) { throw 'the system Path differs from the one before the install' }
Write-Output 'system Path: as before the install'
Write-Took

Write-Step 'left behind'
foreach ($root in @($ConfigRoot, (Join-Path $env:LOCALAPPDATA 'Gluono'), $Folder)) {
    if (Test-Path -LiteralPath $root) {
        Get-ChildItem -LiteralPath $root -Recurse -Force | Where-Object { $_.LastWriteTime -ge $marker } |
            ForEach-Object { $_.FullName }
    } else {
        Write-Output "${root}: gone"
    }
}
$include = & git config --global --get-all include.path
if ($LASTEXITCODE -ne 0) { $include = 'none' }
Write-Output "include.path: $include"
exit 0
