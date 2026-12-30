<#
.SYNOPSIS
Fetches and verifies the pinned Windows libmpv runtime DLL for Swarm.

.DESCRIPTION
Downloads (or reuses) mpv-dev-x86_64-20261210-git-afd386480c.7z from
shinchiro/mpv-winbuild-cmake, checks its SHA-256, extracts libmpv-2.dll, and
copies it into the Tauri shell's resources directory. Local runs load it via
SWARM_LIBMPV_PATH or a copy beside the executable; release bundling must also
ship GPLv3 notices/source offer (see ADR-0020). The DLL is a GPLv3-covered
build (mpv GPLv2+ with GPLv3 FFmpeg).

.PARAMETER Dest
Destination directory (default: apps/app/src-tauri/resources). The Tauri shell
loads resources/libmpv-2.dll relative to the executable, or SWARM_LIBMPV_PATH.

.PARAMETER Archive
Optional path to an already downloaded archive. When omitted the archive is
downloaded to the local cache directory (or reused from it).

.PARAMETER Force
Re-extract and overwrite the destination even when it already matches.
#>
[CmdletBinding()]
param(
    [string]$Dest = "",
    [string]$Archive = "",
    [switch]$Force
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$Name = "mpv-dev-x86_64-20261210-git-afd386480c.7z"
$Url = "https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20261210/$Name"
$Sha256 = "9F7CB0C52E4E1297AA5AB2E33FE59273B81646A8D93B9361042D8D4C875D3AF5"
$Member = "libmpv-2.dll"

$RepoRoot = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($Dest)) {
    $Dest = Join-Path $RepoRoot "apps/app/src-tauri/resources"
}

function Get-Sha256([string]$Path) {
    return (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash.ToUpperInvariant()
}

$cacheDir = Join-Path $env:LOCALAPPDATA "swarm-libmpv"
if ([string]::IsNullOrWhiteSpace($Archive)) {
    $cached = Join-Path $cacheDir $Name
    if ((Test-Path -LiteralPath $cached) -and ((Get-Sha256 $cached) -eq $Sha256)) {
        $Archive = $cached
    } else {
        New-Item -ItemType Directory -Force -Path $cacheDir | Out-Null
        $partial = "$cached.partial"
        Write-Host "Downloading $Url"
        & curl.exe -fL --retry 3 --output $partial $Url
        if ($LASTEXITCODE -ne 0) {
            Remove-Item -LiteralPath $partial -ErrorAction SilentlyContinue
            throw "download failed (curl exit $LASTEXITCODE)"
        }
        Move-Item -Force -LiteralPath $partial -Destination $cached
        $Archive = $cached
    }
}

if (-not (Test-Path -LiteralPath $Archive)) {
    throw "archive not found: $Archive"
}
$actual = Get-Sha256 $Archive
if ($actual -ne $Sha256) {
    throw "SHA-256 mismatch for $Archive`n  expected $Sha256`n  actual   $actual"
}

$destDll = Join-Path $Dest $Member
$tar = Get-Command tar.exe -ErrorAction SilentlyContinue
if ($null -eq $tar) {
    throw "bsdtar (tar.exe) is required to extract $Member from the .7z archive"
}

$temp = Join-Path ([System.IO.Path]::GetTempPath()) ("swarm-libmpv-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $temp | Out-Null
try {
    & tar.exe -xf $Archive -C $temp $Member
    if ($LASTEXITCODE -ne 0) {
        throw "tar.exe failed to extract $Member (exit $LASTEXITCODE)"
    }
    $extracted = Join-Path $temp $Member
    if (-not (Test-Path -LiteralPath $extracted)) {
        throw "extracted archive does not contain $Member"
    }
    if ((Test-Path -LiteralPath $destDll) -and -not $Force) {
        if ((Get-Sha256 $destDll) -eq (Get-Sha256 $extracted)) {
            Write-Host "libmpv already present: $destDll"
            return
        }
    }
    New-Item -ItemType Directory -Force -Path $Dest | Out-Null
    Copy-Item -Force -LiteralPath $extracted -Destination $destDll
    Write-Host "Installed $destDll"
    Write-Host ("SHA-256 {0} ({1:N0} bytes)" -f (Get-Sha256 $destDll), (Get-Item -LiteralPath $destDll).Length)
} finally {
    Remove-Item -Recurse -Force -LiteralPath $temp -ErrorAction SilentlyContinue
}
