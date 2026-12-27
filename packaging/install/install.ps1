# Installs Gluono on Windows for the whole machine, or removes it.
#
#   irm https://github.com/iffiX/gluono/releases/latest/download/install.ps1 | iex
#   & ([scriptblock]::Create((irm https://github.com/iffiX/gluono/releases/latest/download/install.ps1))) --uninstall
#
# The script downloads SHA256SUMS and the MSI, refuses an MSI whose checksum
# differs, and runs msiexec after one administrator confirmation:
# gluono_gui.exe, gluono.exe and gluonow.exe go to C:\Program Files\Gluono
# with an entry in the Start menu, and the folder joins the system Path. It
# then runs `gluono init` for this account with no terminal: it asks
# nothing and changes nothing, starts the service of an account that is set
# up, and prints the one line of an account that is not. With --yes it sets
# the account up. An install over an installed Gluono upgrades it,
# the same build included: the MSI asks the programs of the install folder
# of every account to quit and ends what has not quit within 10 s, and
# starts each service and window that ran again in its account's desktop
# session. The script checks that gluono.exe reports the MSI's version, and
# `gluono init` starts this account's service, or the script starts a
# registered one. A further account of the machine runs a gluono command
# or the window, which requires its init.
#
# $env:GLUONO_VERSION names a release, such as 0.1.0; the latest when unset.
# $env:GLUONO_ASSET_DIR names a directory that holds SHA256SUMS and the
# MSI; nothing is downloaded.
#
#   --yes         gluono init --yes, and passed on to gluono deinit
#   --uninstall   gluono deinit for this account, then the MSI's removal

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$GluonoReleases = 'https://github.com/iffiX/gluono/releases'
$GluonoAsset = '^([0-9a-f]{64}) [ *]?(gluono_[0-9][^_ ]*_windows_x86_64\.msi)$'
# Where Windows lists the machine's programs, in the 64-bit view.
$GluonoUninstallKey = 'SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall'
# msiexec's log of the last install or removal.
$GluonoMsiexecLog = Join-Path ([IO.Path]::GetTempPath()) 'gluono_msiexec.log'
# The subcommand that removes this account's setup in a Gluono older than
# 0.1.1, which has no deinit.
$GluonoOldDeinit = 'uninstall'
# What msiexec answers when a file is left for the next restart.
$GluonoRestartCodes = @(1641, 3010)
# The service's registration, the value Gluono of this key, as gluono init
# writes it.
$GluonoRunKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$GluonoRunValue = 'Gluono'

# Gluono among the machine's programs, as its product code and its folder,
# or $null.
function Get-GluonoProduct {
    $machine = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', 'Registry64')
    $programs = $machine.OpenSubKey($GluonoUninstallKey)
    try {
        foreach ($code in $programs.GetSubKeyNames()) {
            $entry = $programs.OpenSubKey($code)
            if ($entry.GetValue('DisplayName') -eq 'Gluono' -and $entry.GetValue('WindowsInstaller') -eq 1) {
                return [pscustomobject]@{ Code = $code; Folder = ([string]$entry.GetValue('InstallLocation')).Trim('"') }
            }
        }
    } finally {
        $programs.Close()
        $machine.Close()
    }
    return $null
}

# The product code an MSI file holds.
function Get-GluonoMsiProductCode {
    param([string]$Path)
    $installer = New-Object -ComObject WindowsInstaller.Installer
    $database = $installer.GetType().InvokeMember('OpenDatabase', 'InvokeMethod', $null, $installer, @($Path, 0))
    $view = $database.GetType().InvokeMember('OpenView', 'InvokeMethod', $null, $database, @("SELECT Value FROM Property WHERE Property = 'ProductCode'"))
    try {
        $view.GetType().InvokeMember('Execute', 'InvokeMethod', $null, $view, $null) | Out-Null
        $record = $view.GetType().InvokeMember('Fetch', 'InvokeMethod', $null, $view, $null)
        return $record.GetType().InvokeMember('StringData', 'GetProperty', $null, $record, 1)
    } finally {
        $view.GetType().InvokeMember('Close', 'InvokeMethod', $null, $view, $null) | Out-Null
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($view)
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($database)
    }
}

# Runs msiexec as an administrator, after Windows' one confirmation, and
# stops with one line unless it finished with nothing left for a restart.
function Invoke-GluonoMsiexec {
    param([string[]]$Arguments, [string]$Done)
    try {
        $run = Start-Process -FilePath msiexec.exe -Verb RunAs -Wait -PassThru `
            -ArgumentList ($Arguments + @('/qn', '/norestart', '/l*v', "`"$GluonoMsiexecLog`""))
    } catch {
        throw "Windows did not grant administrator rights; nothing was $Done."
    }
    if ($run.ExitCode -in $GluonoRestartCodes) {
        throw "msiexec exited with $($run.ExitCode): a file of Gluono waits for a restart of Windows. msiexec's log: $GluonoMsiexecLog"
    }
    if ($run.ExitCode -ne 0) {
        throw "msiexec exited with $($run.ExitCode); nothing was $Done. msiexec's log: $GluonoMsiexecLog"
    }
}

# The machine's and the account's Path in this window, as they are stored.
function Import-GluonoPath {
    $stored = @([Environment]::GetEnvironmentVariable('Path', 'Machine'), [Environment]::GetEnvironmentVariable('Path', 'User'))
    $env:Path = (@($stored | Where-Object { $_ }) -join ';')
}

# Whether a person can answer a question in this window.
function Test-GluonoTerminal {
    return [Environment]::UserInteractive -and -not [Console]::IsInputRedirected
}

function Install-Gluono {
    param([bool]$Yes)
    $work = Join-Path ([IO.Path]::GetTempPath()) ("gluono-install-" + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $work | Out-Null
    try {
        if ($env:GLUONO_ASSET_DIR) {
            $source = $env:GLUONO_ASSET_DIR
            if (-not (Test-Path -LiteralPath (Join-Path $source 'SHA256SUMS'))) {
                throw "There is no SHA256SUMS in $source."
            }
        } else {
            if ($env:GLUONO_VERSION) {
                $base = "$GluonoReleases/download/v$($env:GLUONO_VERSION.TrimStart('v'))"
            } else {
                $base = "$GluonoReleases/latest/download"
            }
            $source = $work
            Invoke-WebRequest -UseBasicParsing -Uri "$base/SHA256SUMS" -OutFile (Join-Path $work 'SHA256SUMS')
        }
        $line = Get-Content -LiteralPath (Join-Path $source 'SHA256SUMS') |
            Where-Object { $_ -match $GluonoAsset } | Select-Object -First 1
        if (-not $line) { throw 'The release has no MSI for Windows: no line of SHA256SUMS names one.' }
        $null = $line -match $GluonoAsset
        $expected = $Matches[1]
        $name = $Matches[2]
        if (-not $env:GLUONO_ASSET_DIR) {
            Invoke-WebRequest -UseBasicParsing -Uri "$base/$name" -OutFile (Join-Path $work $name)
        }
        $package = (Resolve-Path -LiteralPath (Join-Path $source $name) -ErrorAction SilentlyContinue).Path
        if (-not $package) { throw "There is no $name in $source." }
        if ((Get-FileHash -Algorithm SHA256 -LiteralPath $package).Hash.ToLowerInvariant() -ne $expected) {
            throw "$name does not match its line in SHA256SUMS; nothing was installed."
        }
        $arguments = @('/i', "`"$package`"")
        $installed = Get-GluonoProduct
        # The same build again installs its files again; any other build
        # replaces the installed one.
        if ($installed -and $installed.Code -eq (Get-GluonoMsiProductCode $package)) {
            $arguments += @('REINSTALL=ALL', 'REINSTALLMODE=amus')
        }
        Write-Output "Installing $name for every account of this machine; Windows asks for an administrator's confirmation."
        Invoke-GluonoMsiexec -Arguments $arguments -Done 'installed'
    } finally {
        Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    }
    $product = Get-GluonoProduct
    if (-not $product) { throw "$name finished, and Gluono is not among this machine's programs." }
    Import-GluonoPath
    $program = Join-Path $product.Folder 'gluono.exe'
    $version = $name -replace '^gluono_([^_]+)_windows_x86_64\.msi$', '$1'
    $reported = & $program --version | Select-Object -First 1
    if ($reported -ne "gluono $version") {
        throw "$program reports '$reported' after the MSI of $version; the old program is still in place."
    }
    Write-Output "Installed $program"
    if ($Yes) {
        & $program init --yes
        if ($LASTEXITCODE -ne 0) { throw "gluono init exited with $LASTEXITCODE." }
        return
    }
    $null | & $program init
    $initCode = $LASTEXITCODE
    # The service of this account, which the MSI started again when it ran.
    $serving = @(Get-CimInstance Win32_Process -Filter "Name = 'gluonow.exe'" |
        Where-Object { $_.CommandLine -match '\sserve(\s|$)' })
    if ($initCode -ne 0 -and $serving.Count -eq 0 -and
        (Get-ItemProperty -Path $GluonoRunKey -Name $GluonoRunValue -ErrorAction SilentlyContinue)) {
        Start-Process -FilePath (Join-Path $product.Folder 'gluonow.exe') -ArgumentList 'serve'
    }
}

function Uninstall-Gluono {
    param([bool]$Yes)
    $product = Get-GluonoProduct
    if (-not $product) { throw 'Gluono is not installed on this machine.' }
    if (-not $Yes -and -not (Test-GluonoTerminal)) {
        throw 'There is no terminal to answer the uninstall. Run the script again with --yes.'
    }
    $program = Join-Path $product.Folder 'gluono.exe'
    $deinit = 'deinit'
    & $program deinit --help *> $null
    if ($LASTEXITCODE -ne 0) { $deinit = $GluonoOldDeinit }
    & $program $deinit --dry-run
    Write-Output "Remove the programs in $($product.Folder) for every account of this machine, and the folder from the system Path"
    if (-not $Yes) {
        $answer = Read-Host 'Remove Gluono? [y/N]'
        if ($answer -notin @('y', 'Y', 'yes', 'Yes')) {
            Write-Output 'Nothing was changed.'
            return
        }
    }
    & $program $deinit --yes
    if ($LASTEXITCODE -ne 0) {
        Write-Warning "gluono $deinit exited with $LASTEXITCODE; the programs are removed all the same."
    }
    Write-Output "Removing Gluono; Windows asks for an administrator's confirmation."
    Invoke-GluonoMsiexec -Arguments @('/x', $product.Code) -Done 'removed'
    Import-GluonoPath
    Write-Output 'Gluono was removed. Its config.json and secrets.json stay on this machine.'
}

function Invoke-GluonoSetup {
    $yes = $false
    $action = 'install'
    foreach ($option in $args) {
        switch -CaseSensitive ($option) {
            '--yes' { $yes = $true }
            '--uninstall' { $action = 'uninstall' }
            default { throw "Unknown option $option. The options are --yes and --uninstall." }
        }
    }
    # A 32-bit PowerShell names the machine in PROCESSOR_ARCHITEW6432.
    $machine = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
    if ($machine -ne 'AMD64') { throw "Gluono has no package for Windows on $machine." }
    if ($action -eq 'uninstall') { Uninstall-Gluono -Yes $yes } else { Install-Gluono -Yes $yes }
}

Invoke-GluonoSetup @args
