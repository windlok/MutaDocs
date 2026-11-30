param(
    [string]$Corpus = 'D:\corpora\verapdf',
    [string]$RefDir = 'D:\corpora\verapdf-ref',
    [string]$Mutool = 'C:\Users\tasta\Downloads\mupdf-1.28.5-windows\mupdf-1.28.5-windows\mutool.exe',
    [int]$Dpi = 96
)
$ErrorActionPreference = 'Continue'
if (-not (Test-Path $Mutool)) { throw "mutool yok: $Mutool" }
if (-not (Test-Path $Corpus)) { throw "corpus yok: $Corpus" }
New-Item -ItemType Directory -Force $RefDir | Out-Null
$pdfs = Get-ChildItem $Corpus -Recurse -Filter *.pdf
$total = $pdfs.Count
$i = 0
$errors = 0
foreach ($pdf in $pdfs) {
    $i++
    $rel = $pdf.FullName.Substring($Corpus.Length).TrimStart('\','/')
    $outDir = Join-Path $RefDir ($rel -replace '\.pdf$','')
    New-Item -ItemType Directory -Force $outDir | Out-Null
    $tmpPattern = Join-Path $outDir 'tmp-%d.png'
    & $Mutool draw -q -r $Dpi -o $tmpPattern $pdf.FullName 2>$null | Out-Null
    if ($LASTEXITCODE -ne 0) { $errors++; continue }
    Get-ChildItem $outDir -Filter 'tmp-*.png' -ErrorAction SilentlyContinue | ForEach-Object {
        if ($_.Name -match '^tmp-(\d+)\.png$') {
            $page = [int]$Matches[1] - 1
            $dst = Join-Path $outDir ("page-$page.png")
            Move-Item -Force $_.FullName $dst
        }
    }
    if ($i % 100 -eq 0) { Write-Host "[$i/$total] errors=$errors" }
}
Write-Host "DONE total=$total errors=$errors"
