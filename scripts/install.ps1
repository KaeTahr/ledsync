# Install ledsync for everyday use on Windows:
#   - builds the release program and copies it to %USERPROFILE%\LED Sync
#   - puts a config there (never overwrites your edits; upgrades its format instead)
#   - creates Desktop shortcuts "LED Sync" (starts minimized) and "LED Sync settings"
#
# Run from anywhere:  powershell -ExecutionPolicy Bypass -File scripts\install.ps1
# Re-run it after changing the code to update the installed program.
#
# Not in AppData on purpose: when this script runs inside a packaged app (e.g. a terminal
# inside a desktop app), Windows silently redirects AppData writes to that app's
# private folder, and shortcuts pointing there break outside it.

$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
$dest = Join-Path $env:USERPROFILE 'LED Sync'
$exe = Join-Path $dest 'ledsync.exe'
$config = Join-Path $dest 'ledsync.toml'
$oldConfig = Join-Path $env:LOCALAPPDATA 'ledsync\ledsync.toml'   # earlier install location
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"

# Only this user's copy matters: another user's ledsync doesn't lock this install.
# A process that exits during the check, or whose owner can't be read (another user's,
# without admin), doesn't count; an elevated copy of our own is caught when copying.
$me = [Security.Principal.WindowsIdentity]::GetCurrent().Name
$mine = Get-CimInstance Win32_Process -Filter "Name = 'ledsync.exe'" | Where-Object {
    $owner = Invoke-CimMethod -InputObject $_ -MethodName GetOwner -ErrorAction SilentlyContinue
    $owner -and $owner.ReturnValue -eq 0 -and "$($owner.Domain)\$($owner.User)" -eq $me
}
if ($mine) {
    Write-Host 'ledsync is running - close the LED Sync window first, then run this again.' -ForegroundColor Yellow
    exit 1
}

Write-Host 'Building...'
Push-Location $repo
try {
    # cargo writes warnings to stderr; don't let 'Stop' turn them into failures.
    $ErrorActionPreference = 'Continue'
    cargo build --release --quiet 2>&1 | ForEach-Object { "$_" }
    $ErrorActionPreference = 'Stop'
    if ($LASTEXITCODE -ne 0) { throw 'build failed' }
} finally {
    Pop-Location
}

New-Item -ItemType Directory -Force $dest | Out-Null
try {
    Copy-Item (Join-Path $repo 'target\release\ledsync.exe') $exe -Force
} catch {
    Write-Host "Could not replace $exe. If LED Sync is running, close its window first, then run this again." -ForegroundColor Yellow
    Write-Host "($($_.Exception.Message))"
    exit 1
}

# Config: keep the installed one (your edits); seed it the first time from the earlier
# install location if there is one, else from the repo copy, else by detecting the strips.
if (-not (Test-Path $config)) {
    $seed = Join-Path $repo 'ledsync.toml'
    if (Test-Path $oldConfig) {
        Copy-Item $oldConfig $config
    } elseif (Test-Path $seed) {
        Copy-Item $seed $config
    } else {
        Push-Location $dest
        try {
            & $exe init $config   # needs the strips connected and SyncLight closed
            if ($LASTEXITCODE -ne 0) { throw 'could not create a config' }
        } finally {
            Pop-Location
        }
    }
}
# Bring an older-format file up to the current commented format (adds new settings, keeps
# your values, makes a numbered .bak). The program itself leaves a current file alone.
& $exe init $config --upgrade
if ($LASTEXITCODE -ne 0) { throw "config problem in $config" }

$desktop = [Environment]::GetFolderPath('Desktop')
$shell = New-Object -ComObject WScript.Shell

$lnk = $shell.CreateShortcut((Join-Path $desktop 'LED Sync.lnk'))
$lnk.TargetPath = $exe
$lnk.Arguments = 'start --pause-on-error'
$lnk.WorkingDirectory = $dest
$lnk.WindowStyle = 7   # minimized
$lnk.Description = 'Start ledsync with the mode from LED Sync settings'
$lnk.Save()

$lnk = $shell.CreateShortcut((Join-Path $desktop 'LED Sync settings.lnk'))
$lnk.TargetPath = Join-Path $env:WINDIR 'notepad.exe'
$lnk.Arguments = "`"$config`""
$lnk.Description = 'Edit ledsync settings (mode, brightness, colours, effects)'
$lnk.Save()

Write-Host ''
Write-Host "Installed to $dest" -ForegroundColor Green
Write-Host 'Desktop shortcuts: "LED Sync" (start) and "LED Sync settings" (edit the config).'
Write-Host 'To change mode: close the LED Sync window, edit settings, start LED Sync again.'
