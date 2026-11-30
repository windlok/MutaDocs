param(
    [ValidateSet('lexer','parser','interpreter','document','all')]
    [string]$Target = 'all',
    [int]$Seconds = 60,
    [string]$Jobs = '1'
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$fuzzDir = Join-Path $repo 'fuzz'
$cargo = 'C:\Users\tasta\.cargo\bin\cargo.exe'
$rustup = 'C:\Users\tasta\.cargo\bin\rustup.exe'

if (-not (Test-Path $cargo)) { throw "cargo bulunamadı: $cargo" }

# cargo-fuzz nightly ister
$prevEAP = $ErrorActionPreference
$ErrorActionPreference = 'Continue'
& $rustup toolchain install nightly --profile minimal 2>&1 | Out-Host
$rc = $LASTEXITCODE
$ErrorActionPreference = $prevEAP
if ($rc -ne 0) { throw "nightly kurulamadı" }

# cargo-fuzz yoksa kur
if (-not (Test-Path 'C:\Users\tasta\.cargo\bin\cargo-fuzz.exe')) {
    $prevEAP = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    & $cargo +nightly install cargo-fuzz 2>&1 | Out-Host
    $rc = $LASTEXITCODE
    $ErrorActionPreference = $prevEAP
    if ($rc -ne 0) { throw "cargo-fuzz kurulamadı" }
}

# Windows/MSVC libFuzzer hedefleri ASAN runtime DLL'sine ihtiyaç duyar.
$asan = Get-ChildItem 'C:\Program Files\Microsoft Visual Studio' -Recurse -Filter 'clang_rt.asan_dynamic-x86_64.dll' -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -match 'Hostx64\\x64' } |
    Select-Object -First 1 -ExpandProperty DirectoryName
if ($asan -and ($env:PATH -notlike "*$asan*")) {
    $env:PATH = "$asan;$env:PATH"
}

$targets = if ($Target -eq 'all') { @('fuzz_lexer','fuzz_parser','fuzz_interpreter','fuzz_document') } else { @("fuzz_$Target") }

Push-Location $repo
try {
    foreach ($t in $targets) {
        Write-Host "==> Fuzzing $t for ${Seconds}s"
        & $cargo +nightly fuzz run $t -- "-max_total_time=$Seconds" "-jobs=$Jobs"
        if ($LASTEXITCODE -ne 0) { throw "Fuzz hedefi basarisiz: $t (exit=$LASTEXITCODE)" }
    }
} finally {
    Pop-Location
}
