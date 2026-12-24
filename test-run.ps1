# Starts the newest Windows test build of this project and follows its log.
# The build is not installed: it runs from txtkit\target\test-run, with the help file beside it.
# It uses its own settings folder, so your real settings and unsaved tabs are not touched.
#
# Usage: .\test-run.ps1 [-LogsOnly] [-Config <folder>]
# Build first: cd txtkit; cargo build --release
# Stop with Ctrl+C: this ends the log view, the app keeps running.
param(
    [switch]$LogsOnly,
    [string]$Config = (Join-Path $HOME 'txtkit-test')
)
$ErrorActionPreference = 'Stop'

$target = Join-Path $PSScriptRoot 'txtkit\target'
$run = Join-Path $target 'test-run'
$log = Join-Path $Config 'txtkit.log'
New-Item -ItemType Directory -Force -Path $Config | Out-Null
if (-not (Test-Path $log)) { New-Item -ItemType File -Path $log | Out-Null }
$seen = @(Get-Content $log).Count

if (-not $LogsOnly) {
    $newest = Get-Item "$target\release\txtkit.exe", "$target\debug\txtkit.exe", "$target\*\release\txtkit.exe" -ErrorAction SilentlyContinue |
        Where-Object { $_.DirectoryName -ne $run } |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (-not $newest) { throw "no test build found under $target (run: cd txtkit; cargo build --release)" }
    # A test copy that is still open would take over the start, and you would test the old build.
    $exe = Join-Path $run 'txtkit.exe'
    if (Get-Process txtkit -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) {
        throw 'a test copy is still running: close it first (or use -LogsOnly)'
    }
    Write-Host "test build: $($newest.FullName)"
    New-Item -ItemType Directory -Force -Path (Join-Path $run 'help') | Out-Null
    Copy-Item $newest.FullName -Destination $exe -Force
    # Without Python the app still starts; only the help file is missing.
    $python = Get-Command python, py -ErrorAction SilentlyContinue | Select-Object -First 1
    $built = $false
    if ($python) {
        & $python.Source (Join-Path $PSScriptRoot 'tools\build_help.py') --out (Join-Path $run 'help\txtkit-en.dochelp') | Out-Null
        $built = $LASTEXITCODE -eq 0
    }
    if (-not $built) { Write-Warning 'the help file could not be built (is Python installed?), F1 has no pages in this run' }
    # The app has no debug switch; it always logs its events and panics.
    # A log above 1 MiB is rotated at start, so then the new file is shown from its first line.
    if ((Get-Item $log).Length -gt 1MB) { $seen = 0 }
    $env:TXTKIT_HOME = $Config
    try { Start-Process $exe } finally { Remove-Item Env:TXTKIT_HOME }
}

Write-Host "settings: $Config"
Write-Host "log:      $log (Ctrl+C ends this view)"
Get-Content $log -Wait | Select-Object -Skip $seen
