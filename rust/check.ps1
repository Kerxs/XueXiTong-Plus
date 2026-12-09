# Checks every change must pass (long-term maintenance rules, CLAUDE.md). Used locally and by CI.
#   pwsh rust\check.ps1            # all checks
#   pwsh rust\check.ps1 -NoDeny    # without the dependency audit (offline)
param([switch]$NoDeny)

$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

function Step($name, [scriptblock]$cmd) {
    Write-Host "==> $name" -ForegroundColor Cyan
    & $cmd
    if ($LASTEXITCODE -ne 0) {
        Write-Host "FAILED: $name" -ForegroundColor Red
        exit $LASTEXITCODE
    }
}

Step "cargo fmt --check" { cargo fmt --all -- --check }
Step "cargo clippy (-D warnings)" { cargo clippy --workspace --all-targets --locked -- -D warnings }
Step "cargo test" { cargo test --workspace --locked }
if (-not $NoDeny) {
    Step "cargo deny check (vulnerabilities, licenses, sources)" { cargo deny --locked check }
}
Write-Host "All checks passed." -ForegroundColor Green
