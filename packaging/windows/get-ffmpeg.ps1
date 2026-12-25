# Puts the FFmpeg that MBL ships on Windows into a folder: ffmpeg.exe from Gyan Doshi's "full"
# build, which reads teletext (libzvbi), and ffprobe.exe from the "essentials" build of the same
# release, which is half the size and only has to describe files.
#
# Both come from https://github.com/GyanD/codexffmpeg (the builds of gyan.dev) and are checked
# against the SHA-256 GitHub lists. $env:GITHUB_TOKEN is used for the list when it is set.
param(
    [Parameter(Mandatory = $true)][string]$OutputDir
)

$ErrorActionPreference = "Stop"
# The progress bar makes downloads many times slower in Windows PowerShell.
$ProgressPreference = "SilentlyContinue"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
Add-Type -AssemblyName System.IO.Compression.FileSystem

function Invoke-WithRetry([scriptblock]$Action, [string]$What) {
    for ($attempt = 1; ; $attempt++) {
        try { return & $Action } catch {
            if ($attempt -eq 5) { throw "$What failed: $_" }
            Write-Host "$What, attempt $attempt failed: $_; retrying"
            Start-Sleep -Seconds (10 * $attempt)
        }
    }
}

New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null
$OutputDir = (Resolve-Path $OutputDir).Path

$headers = @{}
if ($env:GITHUB_TOKEN) { $headers.Authorization = "Bearer $env:GITHUB_TOKEN" }
$release = Invoke-WithRetry -What "Reading the FFmpeg release" -Action {
    Invoke-RestMethod -Uri "https://api.github.com/repos/GyanD/codexffmpeg/releases/latest" -Headers $headers
}
Write-Host "FFmpeg $($release.tag_name) from GyanD/codexffmpeg"

foreach ($part in @(
        @{ Program = "ffmpeg.exe"; Build = "*-full_build.zip" },
        @{ Program = "ffprobe.exe"; Build = "*-essentials_build.zip" }
    )) {
    $asset = $release.assets | Where-Object { $_.name -like $part.Build } | Select-Object -First 1
    if (-not $asset) { throw "No $($part.Build) in GyanD/codexffmpeg $($release.tag_name)" }
    if ($asset.digest -notlike "sha256:*") { throw "GitHub lists no SHA-256 for $($asset.name)" }
    $zipPath = Join-Path $OutputDir $asset.name
    try {
        Invoke-WithRetry -What "Downloading $($asset.name)" -Action {
            Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $zipPath -UseBasicParsing -TimeoutSec 600
            $sum = (Get-FileHash -Path $zipPath -Algorithm SHA256).Hash
            if ("sha256:$sum" -ne $asset.digest) { throw "the SHA-256 does not match" }
        }
        $zip = [IO.Compression.ZipFile]::OpenRead($zipPath)
        try {
            $entry = $zip.Entries | Where-Object { $_.Name -eq $part.Program } | Select-Object -First 1
            if (-not $entry) { throw "$($asset.name) has no $($part.Program)" }
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, (Join-Path $OutputDir $part.Program), $true)
        } finally {
            $zip.Dispose()
        }
    } finally {
        Remove-Item -Path $zipPath -Force -ErrorAction SilentlyContinue
    }
}

$decoders = & (Join-Path $OutputDir "ffmpeg.exe") -hide_banner -decoders
if (-not ($decoders -match "libzvbi_teletextdec")) { throw "This FFmpeg cannot read teletext" }
Write-Host "Put ffmpeg.exe and ffprobe.exe in $OutputDir"
