# The programs of Gluono's install folder at an install, an upgrade and a
# removal, run by the MSI as the system. build_windows.sh writes this file
# into the MSI as the property GluonoProgramsScript, and windows_msi.wxs
# runs it with the install folder and a step:
#
#   upgrade   Before the files change: each account whose window or
#             service runs gets the task gluono_return_<account's SID>,
#             which starts gluono_gui.exe --return, or gluonow.exe serve
#             when no window runs. Each program is asked to quit with the
#             message `upgrade`.
#   quit      Before a removal's files go: each task is deleted, and each
#             program is asked to quit with the message `quit`.
#   return    After the files are in place: each task of an account with a
#             desktop session is started, the script waits up to 20 s until
#             each of those accounts' service listens, and every task is
#             deleted.
#   forget    At a rollback: every task is deleted.
#
# A request to quit is the message written into the pipe
# \\.\pipe\gluono_quit_<process id> of each program. A program with no
# such pipe, as one of Gluono 0.1.x, is not asked. After 10 s each program
# still running is ended, and looked for again until none runs; after 20
# rounds the step fails, and the install with it.
param(
    [Parameter(Mandatory = $true)][string]$Folder,
    [Parameter(Mandatory = $true)][ValidateSet('upgrade', 'quit', 'return', 'forget')][string]$Step
)

$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
# The programs, in the order they are ended.
$Names = @('gluono_gui.exe', 'gluonow.exe', 'gluono.exe')
$TaskPrefix = 'gluono_return_'
$PipePrefix = 'gluono_quit_'
# How long a program has to open its pipe, in milliseconds.
$PipeConnectMilliseconds = 500
$QuitWaitSeconds = 10
$ReturnWaitSeconds = 20
$EndRounds = 20

# The processes of the install folder, of every account, in the order of
# $Names.
function Get-FolderPrograms {
    $programs = @($Names | ForEach-Object { Join-Path $Folder $_ })
    @(Get-CimInstance Win32_Process |
        Where-Object { $_.ExecutablePath -and $programs -contains $_.ExecutablePath } |
        Sort-Object { $Names.IndexOf($_.Name.ToLowerInvariant()) })
}

function Get-ReturnTasks {
    @(Get-ScheduledTask -TaskName "$TaskPrefix*" -ErrorAction SilentlyContinue)
}

function Remove-ReturnTasks {
    foreach ($task in Get-ReturnTasks) {
        Unregister-ScheduledTask -TaskName $task.TaskName -Confirm:$false -ErrorAction SilentlyContinue
        "Deleted the task $($task.TaskName)"
    }
}

# The SID of a process's account, or $null.
function Get-OwnerSid {
    param($Process)
    $owner = Invoke-CimMethod -InputObject $Process -MethodName GetOwnerSid -ErrorAction SilentlyContinue
    if ($owner) { $owner.Sid } else { $null }
}

# Whether a process runs Gluono's service.
function Test-Service {
    param($Process)
    $Process.Name -ne 'gluono_gui.exe' -and $Process.CommandLine -match '\sserve(\s|$)'
}

# Registers, for each account whose window or service runs, the task that
# starts it again: as that account, in its desktop session alone, never
# elevated, with no time limit.
function Register-Returns {
    param($Running)
    $accounts = @{}
    foreach ($process in $Running) {
        $isWindow = $process.Name -eq 'gluono_gui.exe'
        if (-not ($isWindow -or (Test-Service $process))) { continue }
        $sid = Get-OwnerSid $process
        if (-not $sid) { continue }
        if (-not $accounts.ContainsKey($sid)) {
            $owner = Invoke-CimMethod -InputObject $process -MethodName GetOwner
            $accounts[$sid] = [pscustomobject]@{ User = "$($owner.Domain)\$($owner.User)"; HasWindow = $false }
        }
        if ($isWindow) { $accounts[$sid].HasWindow = $true }
    }
    foreach ($sid in $accounts.Keys) {
        $account = $accounts[$sid]
        if ($account.HasWindow) {
            $action = New-ScheduledTaskAction -Execute (Join-Path $Folder 'gluono_gui.exe') -Argument '--return'
        } else {
            $action = New-ScheduledTaskAction -Execute (Join-Path $Folder 'gluonow.exe') -Argument 'serve'
        }
        $principal = New-ScheduledTaskPrincipal -UserId $account.User -LogonType Interactive -RunLevel Limited
        $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
            -ExecutionTimeLimit ([TimeSpan]::Zero) -Priority 5
        try {
            Register-ScheduledTask -TaskName "$TaskPrefix$sid" -Action $action -Principal $principal `
                -Settings $settings -Force -ErrorAction Stop | Out-Null
            "Recorded the return of $($account.User), window: $($account.HasWindow)"
        } catch {
            "Could not record the return of $($account.User): $_"
        }
    }
}

# Writes the step's message into a process's pipe, and returns whether it
# was written.
function Send-QuitRequest {
    param([int]$ProcessId)
    $pipe = New-Object System.IO.Pipes.NamedPipeClientStream('.', "$PipePrefix$ProcessId", [System.IO.Pipes.PipeDirection]::Out)
    try {
        $pipe.Connect($PipeConnectMilliseconds)
        $bytes = [System.Text.Encoding]::ASCII.GetBytes($Step)
        $pipe.Write($bytes, 0, $bytes.Length)
        $pipe.Flush()
        return $true
    } catch {
        return $false
    } finally {
        $pipe.Dispose()
    }
}

# Asks every program to quit, waits for those asked, and ends the rest.
function Invoke-Quit {
    $running = Get-FolderPrograms
    if ($Step -eq 'upgrade') {
        Register-Returns $running
    } else {
        Remove-ReturnTasks
    }
    $asked = @()
    $started = Get-Date
    foreach ($process in $running) {
        if (Send-QuitRequest $process.ProcessId) {
            $asked += $process.ProcessId
            "Asked $($process.ProcessId) $($process.ExecutablePath) to quit"
        } else {
            "No request pipe of $($process.ProcessId) $($process.ExecutablePath)"
        }
    }
    if ($asked.Count -gt 0) {
        $deadline = $started.AddSeconds($QuitWaitSeconds)
        while (@(Get-Process -Id $asked -ErrorAction SilentlyContinue).Count -gt 0 -and (Get-Date) -lt $deadline) {
            Start-Sleep -Milliseconds 100
        }
        $left = @(Get-Process -Id $asked -ErrorAction SilentlyContinue).Count
        "Programs asked: $($asked.Count), running after $([int]((Get-Date) - $started).TotalMilliseconds) ms: $left"
    }
    for ($round = 0; $round -lt $EndRounds; $round++) {
        $running = Get-FolderPrograms
        if ($running.Count -eq 0) { return 0 }
        foreach ($process in $running) {
            'Stopping ' + $process.ProcessId + ' ' + $process.ExecutablePath
            Stop-Process -Id $process.ProcessId -Force -ErrorAction SilentlyContinue
            Wait-Process -Id $process.ProcessId -Timeout 10 -ErrorAction SilentlyContinue
        }
    }
    return 1
}

# Starts the task of each account with a desktop session, waits until
# those accounts' service listens, and deletes every task.
function Invoke-Return {
    $desktops = @(Get-CimInstance Win32_Process -Filter "Name = 'explorer.exe'" |
        ForEach-Object { Get-OwnerSid $_ } | Where-Object { $_ } | Select-Object -Unique)
    $waiting = @()
    $started = Get-Date
    foreach ($task in Get-ReturnTasks) {
        $sid = $task.TaskName.Substring($TaskPrefix.Length)
        if ($desktops -notcontains $sid) {
            "No desktop session of $sid; its service starts at its next log on"
            continue
        }
        try {
            Start-ScheduledTask -TaskName $task.TaskName -ErrorAction Stop
            $waiting += $sid
            "Started $($task.TaskName)"
        } catch {
            "Could not start $($task.TaskName): $_"
        }
    }
    $deadline = $started.AddSeconds($ReturnWaitSeconds)
    while ($waiting.Count -gt 0 -and (Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 200
        $listening = @(Get-NetTCPConnection -State Listen -ErrorAction SilentlyContinue | ForEach-Object { $_.OwningProcess })
        $serving = @(Get-FolderPrograms | Where-Object { (Test-Service $_) -and $listening -contains $_.ProcessId } |
            ForEach-Object { Get-OwnerSid $_ })
        $waiting = @($waiting | Where-Object { $serving -notcontains $_ })
    }
    "Services started again after $([int]((Get-Date) - $started).TotalMilliseconds) ms, not started: $($waiting.Count)"
    Remove-ReturnTasks
    return 0
}

# Each step's lines go to msiexec's log, and its code is the exit code.
$result = switch ($Step) {
    'return' { Invoke-Return }
    'forget' { Remove-ReturnTasks; 0 }
    default { Invoke-Quit }
}
$result | Where-Object { $_ -isnot [int] }
exit [int](@($result | Where-Object { $_ -is [int] }) | Select-Object -Last 1)
