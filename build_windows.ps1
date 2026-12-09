$ErrorActionPreference = "Stop"

# 1.3.6: the whole app is Rust (rust\ cargo workspace). Builds three files in dist\ with the same
# names as before: the setup program, the portable zip, and the release folder they are made from.
# Needs: Rust (stable, x86_64-pc-windows-msvc) and the Visual Studio build tools.

$projectRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
$rustRoot = Join-Path $projectRoot "rust"
$buildRoot = Join-Path $projectRoot ".build"
$distRoot = Join-Path $projectRoot "dist"
New-Item -ItemType Directory -Path $buildRoot, $distRoot -Force | Out-Null

$versionMatch = Select-String -LiteralPath (Join-Path $rustRoot "Cargo.toml") -Pattern '^version = "([^"]+)"' | Select-Object -First 1
if (-not $versionMatch) { throw "No version in rust\Cargo.toml." }
$appVersion = $versionMatch.Matches[0].Groups[1].Value

# Panic locations name source files: shorten the paths of this machine (they held the user name and
# the project folder) to "cargo/…" and "xxtplus/…". Smaller exe, nothing personal in the release.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }
$env:RUSTFLAGS = "--remap-path-prefix=$cargoHome=cargo --remap-path-prefix=$rustRoot=xxtplus"
& cargo build --release --manifest-path (Join-Path $rustRoot "Cargo.toml") -p xxt-desktop -p xxt-setup -p xxt-uninstall
if ($LASTEXITCODE -ne 0) { throw "cargo build failed." }
$release = Join-Path $rustRoot "target\release"

# Old outputs (also the Python build's) so nothing stale is shipped.
foreach ($old in @("Chaoxing", "Chaoxing-Windows", "chaoxing-worker.exe", "Chaoxing-Windows.zip", "学习通PLUS-Windows.zip", "学习通PLUS-Setup-*.exe", "XueXiTong-Plus-Setup-*.exe", "XueXiTong-Plus-Windows-*.zip")) {
    Remove-Item -Path (Join-Path $distRoot $old) -Recurse -Force -ErrorAction SilentlyContinue  # -Path: entries may be wildcards
}

# dist\学习通PLUS (学习通PLUS.exe is also the task process; 卸载学习通PLUS.exe is the small
# xxt-uninstall launcher), the zip, and the setup program: a small launcher with the setup UI and
# the folder appended as one .tar.xz stream (crates\xxt-winsetup\src\payload.rs).
& (Join-Path $release "xxt-pack.exe") --release $release --repo $projectRoot --out $distRoot --version $appVersion
if ($LASTEXITCODE -ne 0) { throw "Packing failed." }
$releaseDir = Join-Path $distRoot "学习通PLUS"
$installer = Join-Path $distRoot "XueXiTong-Plus-Setup-$appVersion.exe"
$releaseZip = Join-Path $distRoot "XueXiTong-Plus-Windows-$appVersion.zip"

# The task process loads and uses every heavy part once (captcha model, AI client, TLS, font, crypto).
# 学习通PLUS.exe is a GUI program: capturing its output makes PowerShell wait for it.
$selftest = & (Join-Path $releaseDir "学习通PLUS.exe") --selftest | ForEach-Object { $_ }
if ($LASTEXITCODE -ne 0 -or ($selftest -join "`n") -match "FAILED") { throw "Worker self-test failed:`n$selftest" }
$selftest | Set-Content -LiteralPath (Join-Path $buildRoot "selftest.json") -Encoding UTF8

# The setup program unpacks exactly the release folder (no install, no registry).
$check = Join-Path $buildRoot "extract-check"
Remove-Item -LiteralPath $check -Recurse -Force -ErrorAction SilentlyContinue
$p = Start-Process -FilePath $installer -ArgumentList @("--extract", "`"$check`"") -Wait -PassThru
if ($p.ExitCode -ne 0) { throw "setup --extract failed." }
$want = Get-ChildItem -LiteralPath $releaseDir -Recurse -File
foreach ($f in $want) {
    $rel = $f.FullName.Substring($releaseDir.Length + 1)
    $got = Join-Path $check $rel
    if (-not (Test-Path -LiteralPath $got) -or (Get-FileHash -LiteralPath $got).Hash -ne (Get-FileHash -LiteralPath $f.FullName).Hash) {
        throw "Setup payload differs from the release folder: $rel"
    }
}
if ((Get-ChildItem -LiteralPath $check -Recurse -File).Count -ne $want.Count) { throw "Setup payload has extra files." }
Remove-Item -LiteralPath $check -Recurse -Force

Write-Host "Build complete: $(Join-Path $releaseDir '学习通PLUS.exe')"
Write-Host "Release archive: $releaseZip"
Write-Host "Installer: $installer"
