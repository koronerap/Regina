<#
.SYNOPSIS
    Regina geliştirme ortamını hazırlar.

.DESCRIPTION
    1. FFmpeg paylaşımlı (shared) geliştirme paketini indirir (FFmpeg-Builds / BtbN, GitHub).
    2. bindgen için libclang.dll'i hazırlar (kurulu LLVM varsa onu kullanır, yoksa PyPI'daki
       resmi "libclang" paketinden yalnızca DLL'i çıkarır — sistem kurulumu gerekmez).
    3. Makineye özel .cargo/config.toml dosyasını yazar:
         - target-dir  → OneDrive dışında (senkron ve dosya kilidi sorunlarını önler)
         - FFMPEG_DIR, LIBCLANG_PATH → ffmpeg-sys-next derlemesi için

    Her şey varsayılan olarak %LOCALAPPDATA%\regina-dev altına kurulur. Sistem ortam
    değişkenleri değiştirilmez.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\setup-dev.ps1
.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\setup-dev.ps1 -Variant lgpl -Force
#>
param(
    [string]$DevDir = (Join-Path $env:LOCALAPPDATA 'regina-dev'),
    [string]$FfmpegVersion = '9.0',
    # gpl: libx264 dahil (geliştirme için önerilir). lgpl: dağıtım lisansı için (bkz. PLAN.md §8).
    [ValidateSet('gpl', 'lgpl')][string]$Variant = 'gpl',
    [string]$LibclangVersion = '18.1.1',
    [switch]$Force
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'   # PowerShell 5.1'de ilerleme çubuğu indirmeyi çok yavaşlatır
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$repoRoot = Split-Path -Parent $PSScriptRoot
New-Item -ItemType Directory -Force -Path $DevDir | Out-Null

function Write-Step($msg) { Write-Host "==> $msg" -ForegroundColor Cyan }

# ---------------------------------------------------------------------------
# 1. FFmpeg
# ---------------------------------------------------------------------------
$ffName = "ffmpeg-n$FfmpegVersion-latest-win64-$Variant-shared-$FfmpegVersion"
$ffDir = Join-Path $DevDir 'ffmpeg'
$ffMarker = Join-Path $ffDir 'include\libavcodec\avcodec.h'

if ($Force -or -not (Test-Path $ffMarker)) {
    $zip = Join-Path $DevDir "$ffName.zip"
    $url = "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/latest/$ffName.zip"
    Write-Step "FFmpeg indiriliyor: $url"
    Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing

    $tmp = Join-Path $DevDir 'ffmpeg-extract'
    if (Test-Path $tmp) { Remove-Item -Recurse -Force $tmp }
    Write-Step 'FFmpeg arşivi açılıyor'
    Expand-Archive -Path $zip -DestinationPath $tmp
    if (Test-Path $ffDir) { Remove-Item -Recurse -Force $ffDir }
    $inner = Get-ChildItem $tmp -Directory | Select-Object -First 1
    Move-Item $inner.FullName $ffDir
    Remove-Item -Recurse -Force $tmp
    Remove-Item -Force $zip
}
else {
    Write-Step "FFmpeg zaten kurulu: $ffDir"
}
if (-not (Test-Path (Join-Path $ffDir 'lib\avcodec.lib'))) {
    throw "FFmpeg içe aktarma kütüphaneleri (lib\avcodec.lib) bulunamadı: $ffDir"
}

# ---------------------------------------------------------------------------
# 2. libclang (bindgen)
# ---------------------------------------------------------------------------
$systemLlvm = 'C:\Program Files\LLVM\bin'
if (Test-Path (Join-Path $systemLlvm 'libclang.dll')) {
    $clangDir = $systemLlvm
    Write-Step "Kurulu LLVM kullanılıyor: $clangDir"
}
else {
    $clangDir = Join-Path $DevDir 'libclang'
    $clangDll = Join-Path $clangDir 'libclang.dll'
    if ($Force -or -not (Test-Path $clangDll)) {
        Write-Step "libclang $LibclangVersion indiriliyor (PyPI)"
        $meta = Invoke-RestMethod "https://pypi.org/pypi/libclang/$LibclangVersion/json"
        $wheel = $meta.urls | Where-Object { $_.filename -like '*win_amd64.whl' } | Select-Object -First 1
        if (-not $wheel) { throw 'libclang win_amd64 paketi bulunamadı' }
        $whl = Join-Path $DevDir $wheel.filename
        Invoke-WebRequest -Uri $wheel.url -OutFile $whl -UseBasicParsing

        $hash = (Get-FileHash $whl -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($hash -ne $wheel.digests.sha256) { throw "libclang SHA256 doğrulaması başarısız ($hash)" }

        Add-Type -AssemblyName System.IO.Compression.FileSystem
        New-Item -ItemType Directory -Force -Path $clangDir | Out-Null
        $archive = [System.IO.Compression.ZipFile]::OpenRead($whl)
        try {
            $entry = $archive.Entries | Where-Object { $_.FullName -like '*clang/native/libclang.dll' } | Select-Object -First 1
            [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $clangDll, $true)
        }
        finally { $archive.Dispose() }
        Remove-Item -Force $whl
    }
    else {
        Write-Step "libclang zaten hazır: $clangDir"
    }
}

# ---------------------------------------------------------------------------
# 3. .cargo/config.toml (makineye özel, git'e eklenmez)
# ---------------------------------------------------------------------------
$targetDir = Join-Path $DevDir 'target'
function To-TomlPath($p) { return ($p -replace '\\', '/') }

$cargoDir = Join-Path $repoRoot '.cargo'
New-Item -ItemType Directory -Force -Path $cargoDir | Out-Null
$config = @"
# Bu dosya scripts/setup-dev.ps1 tarafından üretildi. Makineye özeldir; git'e eklenmez.

[build]
# Derleme çıktıları OneDrive dışında tutulur.
target-dir = "$(To-TomlPath $targetDir)"

[env]
FFMPEG_DIR = "$(To-TomlPath $ffDir)"
LIBCLANG_PATH = "$(To-TomlPath $clangDir)"
"@
# BOM'suz UTF-8 yaz (cargo BOM'lu TOML'u sevmez)
[System.IO.File]::WriteAllText((Join-Path $cargoDir 'config.toml'), $config)
Write-Step ".cargo/config.toml yazıldı"

Write-Host ''
Write-Host 'Hazır. Şimdi şunları çalıştırabilirsiniz:' -ForegroundColor Green
Write-Host '  cargo run -p regina-app'
Write-Host '  cargo test --workspace'
