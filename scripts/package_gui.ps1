param(
    [string]$Version = "0.1.0",
    [string]$OutDir = "dist/win-x64"
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$env:PATH = 'C:\Users\tasta\.cargo\bin;' + $env:PATH
$vcvars = 'C:\Program Files\Microsoft Visual Studio\18\Insiders\VC\Auxiliary\Build\vcvars64.bat'
if (Test-Path $vcvars) {
    $dump = cmd /c "`"$vcvars`" >nul 2>&1 && set"
    foreach ($line in $dump) {
        if ($line -match '^([^=]+)=(.*)$') { Set-Item -Path "env:$($matches[1])" -Value $matches[2] }
    }
    $env:PATH = 'C:\Users\tasta\.cargo\bin;' + $env:PATH
}
$env:CC = 'cl'
$env:RUSTFLAGS = '-D warnings'

cargo build -p pdf_gui --release
if ($LASTEXITCODE -ne 0) { throw "pdf_gui build failed" }

$dest = Join-Path $root $OutDir
New-Item -ItemType Directory -Force $dest | Out-Null
Copy-Item "$root\target\release\pdf_gui.exe" "$dest\MutaDocs.exe" -Force
Copy-Item "$root\README.md" "$dest\README.md" -Force
Copy-Item "$root\THIRD-PARTY-NOTICES.md" "$dest\THIRD-PARTY-NOTICES.md" -Force
Copy-Item "$root\CHANGELOG.md" "$dest\CHANGELOG.md" -Force
Copy-Item "$root\LICENSE-MIT" "$dest\LICENSE-MIT" -Force
Copy-Item "$root\LICENSE-APACHE" "$dest\LICENSE-APACHE" -Force

# Gömülü yazı tipi lisansları (OFL / Ubuntu Font License / Hack).
$fontDocs = Join-Path $dest "docs\third-party\fonts"
New-Item -ItemType Directory -Force $fontDocs | Out-Null
Copy-Item "$root\docs\third-party\fonts\*" $fontDocs -Force

$zip = Join-Path $root ("dist/MutaDocs-$Version-win-x64.zip")
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path (Join-Path $dest '*') -DestinationPath $zip -Force

Write-Host "Paket: $dest"
Write-Host "Zip:   $zip"
