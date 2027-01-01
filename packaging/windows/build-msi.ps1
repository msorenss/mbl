# PowerShell script to build MBL Media Server WiX MSI installer
param(
    [string]$Version = "3.6.3",
    [string]$OutputDir = "staging",
    [string]$BinDir = "target\release"
)

$ErrorActionPreference = "Stop"

Write-Host "=== Building MBL Media Server MSI Installer v$Version ==="

# Check WiX Toolset
$wixCandidates = @(
    "C:\Program Files (x86)\WiX Toolset v3.11\bin",
    "C:\Program Files\WiX Toolset v3.11\bin",
    "$env:WIX\bin"
)

foreach ($cand in $wixCandidates) {
    if (Test-Path "$cand\candle.exe") {
        $env:PATH = "$cand;$env:PATH"
        break
    }
}

if (-not (Get-Command candle.exe -ErrorAction SilentlyContinue)) {
    Write-Warning "WiX Toolset (candle.exe) not found on PATH. Please install WiX v3.11."
    exit 1
}

# Ensure staging directory
New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null

foreach ($binary in @("mbl-server.exe", "mbl-cli.exe", "mbl-tv.exe", "mbl-worker.exe", "mbl-node.exe", "mbl-tray.exe")) {
    $source = Join-Path $BinDir $binary
    if (-not (Test-Path $source)) {
        throw "Required release binary not found: $source"
    }
    Copy-Item -Path $source -Destination $OutputDir -Force
}

# FFmpeg is GPL-3.0 in this build: its license and where to find the source ship with it.
Copy-Item -Path (Join-Path $PSScriptRoot "FFMPEG-NOTICE.txt") -Destination $OutputDir -Force
Copy-Item -Path (Join-Path $PSScriptRoot "..\..\LICENSES\GPL-3.0.txt") -Destination (Join-Path $OutputDir "FFMPEG-LICENSE.txt") -Force

# Ensure FFmpeg and FFprobe binaries are present in staging for out-of-the-box scanning & transcoding
$ffmpegExe = Join-Path $OutputDir "ffmpeg.exe"
$ffprobeExe = Join-Path $OutputDir "ffprobe.exe"
if (-not (Test-Path $ffmpegExe) -or -not (Test-Path $ffprobeExe)) {
    $binFfmpeg = Join-Path $BinDir "ffmpeg.exe"
    $binFfprobe = Join-Path $BinDir "ffprobe.exe"
    if ((Test-Path $binFfmpeg) -and (Test-Path $binFfprobe)) {
        Copy-Item -Path $binFfmpeg -Destination $OutputDir -Force
        Copy-Item -Path $binFfprobe -Destination $OutputDir -Force
    } else {
        & (Join-Path $PSScriptRoot "get-ffmpeg.ps1") -OutputDir $OutputDir
    }
}

Copy-Item -Path (Join-Path $PSScriptRoot "README-node.txt") -Destination $OutputDir -Force

function Build-Msi([string]$Name, [string]$MsiName) {
    $wxsPath = "packaging\windows\$Name.wxs"
    $wixObj = "$OutputDir\$Name.wixobj"
    $msiOut = "$OutputDir\$MsiName"

    Write-Host "Compiling $wxsPath to $wixObj..."
    candle.exe -arch x64 -ext WixFirewallExtension -ext WixUIExtension -ext WixUtilExtension -dVersion="$Version" -out "$wixObj" "$wxsPath"
    if ($LASTEXITCODE -ne 0) {
        throw "WiX compilation of $Name failed with exit code $LASTEXITCODE"
    }

    Write-Host "Linking $wixObj into $msiOut..."
    light.exe -ext WixFirewallExtension -ext WixUIExtension -ext WixUtilExtension -cultures:en-us -sval -b "$OutputDir" "$wixObj" -out "$msiOut"
    if ($LASTEXITCODE -ne 0) {
        throw "WiX linking of $Name failed with exit code $LASTEXITCODE"
    }

    Write-Host "Successfully created MSI installer: $msiOut"
}

# The server with everything, and the storage node alone
Build-Msi "mbl" "mbl-$Version-windows-x86_64.msi"
Build-Msi "mbl-node" "mbl-node-$Version-windows-x86_64.msi"
