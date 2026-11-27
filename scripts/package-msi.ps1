<#
.SYNOPSIS
    Regina'nın Windows kurulum paketini (MSI) üretir.

.DESCRIPTION
    1. scripts\package.ps1 ile dist\Regina-<sürüm>\ klasörünü hazırlar (-SkipBuild verilirse
       mevcut klasörü kullanır).
    2. installer\Regina.wixproj'u .NET SDK ile derler (WiX Toolset v5, NuGet'ten).
    3. dist\Regina-<sürüm>-x64.msi oluşturur.
    Gereksinim: .NET SDK 8+ (dotnet), önceden scripts\setup-dev.ps1.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\package-msi.ps1
#>
param([switch]$SkipBuild)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo

$meta = cargo metadata --format-version 1 --no-deps | ConvertFrom-Json
$version = ($meta.packages | Where-Object { $_.name -eq 'regina-app' }).version
$src = Join-Path $repo "dist\Regina-$version"

if (-not $SkipBuild -or -not (Test-Path (Join-Path $src 'regina.exe'))) {
    & powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'package.ps1')
    if (-not (Test-Path (Join-Path $src 'regina.exe'))) { throw 'dist klasörü hazırlanamadı' }
}

Write-Host '==> MSI derleniyor (WiX v5)'
dotnet build (Join-Path $repo 'installer\Regina.wixproj') -c Release -p:Version=$version -p:SourceDir=$src --no-incremental -nologo -v:minimal
if ($LASTEXITCODE -ne 0) { throw 'MSI derlemesi başarısız' }

$msi = Get-ChildItem (Join-Path $repo 'installer\bin') -Recurse -Filter 'Regina.msi' | Sort-Object LastWriteTime -Descending | Select-Object -First 1
if (-not $msi) { throw 'Regina.msi bulunamadı' }
$out = Join-Path $repo "dist\Regina-$version-x64.msi"
Copy-Item $msi.FullName $out -Force
Write-Host "==> Kurulum paketi hazır: $out" -ForegroundColor Green
