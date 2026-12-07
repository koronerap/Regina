<#
.SYNOPSIS
    Regina'nın taşınabilir Windows paketini (ZIP) üretir.

.DESCRIPTION
    Release derlemesi yapar; regina.exe, FFmpeg DLL'leri, README ve lisans dosyalarını
    dist\Regina-<sürüm>\ altına toplar ve dist\Regina-<sürüm>-win64.zip oluşturur.
    Önce scripts\setup-dev.ps1 çalıştırılmış olmalıdır.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\package.ps1
#>
param([switch]$SkipBuild)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo

$meta = cargo metadata --format-version 1 --no-deps | ConvertFrom-Json
$version = ($meta.packages | Where-Object { $_.name -eq 'regina-app' }).version
$target = $meta.target_directory

if (-not $SkipBuild) {
    Write-Host '==> Release derlemesi'
    cargo build --release -p regina-app -p regina-cli
    if ($LASTEXITCODE -ne 0) { throw 'derleme başarısız' }
}

$name = "Regina-$version"
$out = Join-Path $repo "dist\$name"
if (Test-Path $out) { Remove-Item -Recurse -Force $out }
New-Item -ItemType Directory -Force -Path $out | Out-Null

Copy-Item (Join-Path $target 'release\regina.exe') $out
# Komut satırı ve MCP sunucusu (yapay zeka ajanları)
Copy-Item (Join-Path $target 'release\regina-cli.exe') $out
Copy-Item -Recurse integrations (Join-Path $out 'integrations')
$ffbin = Join-Path $env:LOCALAPPDATA 'regina-dev\ffmpeg\bin'
Get-ChildItem $ffbin -Filter *.dll | Copy-Item -Destination $out
Copy-Item (Join-Path $env:LOCALAPPDATA 'regina-dev\ffmpeg\LICENSE.txt') (Join-Path $out 'FFMPEG-LICENSE.txt') -ErrorAction SilentlyContinue
Copy-Item README.md $out
Copy-Item docs\kullanim.md $out -ErrorAction SilentlyContinue
# Üçüncü taraf yazı tipi ve simge lisansları (gömülü: Inter, Fira Mono, Phosphor)
$lic = Join-Path $out 'licenses'
New-Item -ItemType Directory -Force -Path $lic | Out-Null
Copy-Item crates\regina-app\assets\fonts\*-LICENSE.txt $lic
Copy-Item crates\regina-app\assets\icons\LICENSE-PHOSPHOR.txt $lic

$zip = Join-Path $repo "dist\$name-win64.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path "$out\*" -DestinationPath $zip
Write-Host "==> Paket hazır: $zip" -ForegroundColor Green
