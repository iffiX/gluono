# Installs Gluono on Windows for this account, or removes it.
#
#   irm https://github.com/iffiX/gluono/releases/latest/download/install.ps1 | iex
#   & ([scriptblock]::Create((irm https://github.com/iffiX/gluono/releases/latest/download/install.ps1))) --uninstall
#
# The script downloads SHA256SUMS and the installer, refuses an installer
# whose checksum differs, and runs it for this account alone, with no
# administrator rights: gluono_gui.exe and gluono.exe go to
# %LOCALAPPDATA%\Gluono with an entry in the Start menu, and the folder
# joins the account's Path. It then runs `gluono install` in this window.
# An install over an older one upgrades it: the installer stops the running
# service, the script checks that gluono.exe reports the installer's
# version, and `gluono install` starts the new one.
#
# $env:GLUONO_VERSION names a release, such as 0.1.0; the latest when unset.
# $env:GLUONO_ASSET_DIR names a directory that holds SHA256SUMS and the
# installer; nothing is downloaded.
#
#   --yes         passed on to gluono install and gluono uninstall
#   --uninstall   gluono uninstall, then the installer's uninstall

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$GluonoReleases = 'https://github.com/iffiX/gluono/releases'
$GluonoAsset = '^([0-9a-f]{64}) [ *]?(gluono_[0-9][^_ ]*_windows_x86_64_setup\.exe)$'
# The installer's entry among the account's programs, as the NSIS installer
# writes it.
$GluonoUninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Gluono'

# The folder Gluono is installed in for this account, or $null.
function Get-GluonoFolder {
    $entry = Get-ItemProperty -LiteralPath $GluonoUninstallKey -ErrorAction SilentlyContinue
    if (-not $entry -or -not $entry.InstallLocation) { return $null }
    return $entry.InstallLocation.Trim('"')
}

# Whether a person can answer a question in this window.
function Test-GluonoTerminal {
    return [Environment]::UserInteractive -and -not [Console]::IsInputRedirected
}

# The account's Path, as stored, split into its folders. A caller wraps it in
# @(), since PowerShell returns an array of one folder as the folder alone.
function Get-GluonoUserPath {
    $path = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (-not $path) { return @() }
    return @($path.Split(';') | Where-Object { $_ })
}

function Add-GluonoUserPath {
    param([string]$Folder)
    $folders = @(Get-GluonoUserPath)
    if ($folders -notcontains $Folder) {
        [Environment]::SetEnvironmentVariable('Path', (($folders + $Folder) -join ';'), 'User')
    }
    if (($env:Path.Split(';')) -notcontains $Folder) { $env:Path = "$env:Path;$Folder" }
}

function Remove-GluonoUserPath {
    param([string]$Folder)
    $folders = @(Get-GluonoUserPath)
    if ($folders -contains $Folder) {
        [Environment]::SetEnvironmentVariable('Path', (@($folders | Where-Object { $_ -ne $Folder }) -join ';'), 'User')
    }
}

# Stops gluono_gui.exe, then gluono.exe, when they run from the install
# folder, and looks again until neither runs. Windows refuses to replace or
# delete a running program's file, and the silent installer then keeps the
# old one.
function Stop-GluonoPrograms {
    param([string]$Folder)
    $names = @('gluono_gui', 'gluono')
    $programs = @($names | ForEach-Object { Join-Path $Folder "$_.exe" })
    for ($try = 0; $try -lt 20; $try++) {
        $running = @(Get-Process $names -ErrorAction SilentlyContinue |
            Where-Object { $programs -contains $_.Path } |
            Sort-Object { $names.IndexOf($_.ProcessName) })
        if ($running.Count -eq 0) { return }
        Write-Output "Stopping $($running.Count) running program(s) of $Folder"
        foreach ($process in $running) {
            Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
            Wait-Process -Id $process.Id -Timeout 10 -ErrorAction SilentlyContinue
        }
    }
    throw "Gluono's programs in $Folder still run after 20 stops."
}

function Install-Gluono {
    param([bool]$Yes)
    if (-not $Yes -and -not (Test-GluonoTerminal)) {
        throw 'There is no terminal to answer gluono install. Run the script again with --yes.'
    }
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
        if (-not $line) { throw 'The release has no installer for Windows: no line of SHA256SUMS names one.' }
        $null = $line -match $GluonoAsset
        $expected = $Matches[1]
        $name = $Matches[2]
        if (-not $env:GLUONO_ASSET_DIR) {
            Invoke-WebRequest -UseBasicParsing -Uri "$base/$name" -OutFile (Join-Path $work $name)
        }
        $installer = Join-Path $source $name
        if (-not (Test-Path -LiteralPath $installer)) { throw "There is no $name in $source." }
        if ((Get-FileHash -Algorithm SHA256 -LiteralPath $installer).Hash.ToLowerInvariant() -ne $expected) {
            throw "$name does not match its line in SHA256SUMS; nothing was installed."
        }
        $previous = Get-GluonoFolder
        if ($previous) { Stop-GluonoPrograms $previous }
        Write-Output "Installing $name"
        $run = Start-Process -FilePath $installer -ArgumentList '/S' -Wait -PassThru
        if ($run.ExitCode -ne 0) { throw "$name exited with $($run.ExitCode); Gluono was not installed." }
    } finally {
        Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    }
    $folder = Get-GluonoFolder
    if (-not $folder) { throw "$name finished, and Gluono is not among this account's programs." }
    Add-GluonoUserPath $folder
    $program = Join-Path $folder 'gluono.exe'
    # An installer that could not replace a running program's file keeps the
    # old one and still exits 0.
    $version = $name -replace '^gluono_([^_]+)_windows_x86_64_setup\.exe$', '$1'
    $reported = & $program --version | Select-Object -First 1
    if ($reported -ne "gluono $version") {
        throw "$program reports '$reported' after the installer of $version; the old program is still in place."
    }
    Write-Output "Installed $program"
    if ($Yes) { & $program install --yes } else { & $program install }
    if ($LASTEXITCODE -ne 0) { throw "gluono install exited with $LASTEXITCODE." }
}

function Uninstall-Gluono {
    param([bool]$Yes)
    $folder = Get-GluonoFolder
    if (-not $folder) { throw 'Gluono is not installed for this account.' }
    if (-not $Yes -and -not (Test-GluonoTerminal)) {
        throw 'There is no terminal to answer the uninstall. Run the script again with --yes.'
    }
    $program = Join-Path $folder 'gluono.exe'
    & $program uninstall --dry-run
    Write-Output "Remove the programs in $folder and $folder from Path"
    if (-not $Yes) {
        $answer = Read-Host 'Remove Gluono? [y/N]'
        if ($answer -notin @('y', 'Y', 'yes', 'Yes')) {
            Write-Output 'Nothing was changed.'
            return
        }
    }
    & $program uninstall --yes
    if ($LASTEXITCODE -ne 0) {
        Write-Warning "gluono uninstall exited with $LASTEXITCODE; the programs are removed all the same."
    }
    Remove-GluonoUserPath $folder
    Stop-GluonoPrograms $folder
    $uninstaller = Join-Path $folder 'uninstall.exe'
    # _?= runs the uninstaller in place, so the wait covers it. It ends the line, unquoted.
    $run = Start-Process -FilePath $uninstaller -ArgumentList "/S _?=$folder" -Wait -PassThru
    if ($run.ExitCode -ne 0) { throw "uninstall.exe exited with $($run.ExitCode)." }
    Remove-Item -LiteralPath $uninstaller -Force -ErrorAction SilentlyContinue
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
