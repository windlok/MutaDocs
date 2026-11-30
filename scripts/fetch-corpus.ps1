# Test kütüphanesi (corpus) indirme yardımcısı.
#
# Kullanım:
#   .\scripts\fetch-corpus.ps1 -Source veraPDF -Destination D:\corpora\verapdf
#
# Not: veraPDF test kütüphanesi birkaç GB büyüklüğündedir; indirme öncesi
# disk alanını kontrol edin. İndirilen dizin PDF_CORPUS_DIR ortam değişkeni
# ile test harness'ine verilebilir:
#   $env:PDF_CORPUS_DIR = "D:\corpora\verapdf"
#   cargo test --package pdf_core -- --ignored corpus_loads

param(
    [ValidateSet("veraPDF")]
    [string]$Source = "veraPDF",
    [Parameter(Mandatory = $true)]
    [string]$Destination
)

$ErrorActionPreference = "Stop"

if ($Source -eq "veraPDF") {
    $url = "https://github.com/veraPDF/veraPDF-corpus/archive/refs/heads/master.zip"
    $zip = Join-Path $env:TEMP "verapdf-corpus.zip"
    Write-Host "İndiriliyor: $url"
    Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing
    Write-Host "Açılıyor: $Destination"
    if (Test-Path $Destination) { Remove-Item $Destination -Recurse -Force }
    New-Item -ItemType Directory -Path $Destination -Force | Out-Null
    Expand-Archive -Path $zip -DestinationPath $Destination -Force
    Write-Host "Tamamlandı. PDF_CORPUS_DIR=$Destination"
}
