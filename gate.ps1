# Quality gate run before every commit: format, lint (Windows + Linux), test.
Set-StrictMode -Version Latest
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
Set-Location $PSScriptRoot
# cargo writes progress to stderr; merge it as plain text so PowerShell doesn't treat it as errors.
function Step($name, [scriptblock]$cmd) {
    $out = & $cmd 2>&1 | ForEach-Object { "$_" }
    $failed = $LASTEXITCODE -ne 0 -or ($out -match '^warning: unused dependency')
    $out | Where-Object { $_ -notmatch '^\s*(Compiling|Checking|Finished|Running|Downloaded|Downloading|Updating|Locking|Adding|Blocking)\b' }
    if ($failed) { Write-Host "GATE FAILED: $name" -ForegroundColor Red; exit 1 }
}
Step 'fmt' { cargo fmt --check }
Step 'clippy (windows)' { cargo clippy --all-targets -q -- -D warnings }
Step 'clippy (linux)' { cargo clippy --all-targets --target x86_64-unknown-linux-gnu -q -- -D warnings }
Step 'test' { cargo test -q }
Write-Host 'GATE OK' -ForegroundColor Green
