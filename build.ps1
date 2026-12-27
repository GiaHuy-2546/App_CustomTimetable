$ErrorActionPreference = "Stop"

$rustBin = "$env:USERPROFILE\.cargo\bin"
$env:PATH = "$rustBin;$env:PATH"

# Use Rust's bundled MSVCRT MinGW linker if available (avoids UCRT conflicts with Strawberry Perl/MSYS2)
$selfContainedGcc = "$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained\x86_64-w64-mingw32-gcc.exe"
if (Test-Path $selfContainedGcc) {
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = $selfContainedGcc
    $env:RUSTFLAGS = "-C link-self-contained=yes"
}

Write-Host "=== Building CustomTimetable (release) ===" -ForegroundColor Cyan
cargo build --release
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$exe = Get-Item "target\release\CustomTimetable.exe"
Write-Host ("Built {0} ({1:N2} MB)" -f $exe.FullName, ($exe.Length / 1MB)) -ForegroundColor Green

$isccCandidates = @(
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
    "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
    "C:\Program Files\Inno Setup 6\ISCC.exe"
)
$iscc = $isccCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($iscc) {
    Write-Host "=== Building Windows Installer (Inno Setup 6) ===" -ForegroundColor Cyan
    & $iscc "installer\setup.iss"
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    Get-ChildItem "dist\*.exe" | ForEach-Object {
        Write-Host ("Installer ready: {0} ({1:N2} MB)" -f $_.FullName, ($_.Length / 1MB)) -ForegroundColor Green
    }
} else {
    Write-Warning "Inno Setup 6 (ISCC.exe) not found; skipping installer build."
}
