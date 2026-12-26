<#
Syncs the single root VERSION (CalVer YYYY.M.N without leading month zero) across all manifests:
  - VERSION
  - package.json
  - src-tauri/Cargo.toml
  - src-tauri/tauri.conf.json
Usage:
  .\scripts\bump-version.ps1 2026.12.2
  .\scripts\bump-version.ps1              # syncs manifests from current VERSION
#>
param(
    [Parameter(Position = 0)]
    [string]$NewVersion = ""
)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
$VersionFile = Join-Path $Root 'VERSION'

if ($NewVersion) {
    $Version = $NewVersion.Trim()
} elseif (Test-Path $VersionFile) {
    $Version = (Get-Content $VersionFile -Raw -Encoding UTF8).Trim()
} else {
    throw "Root VERSION file not found and no version argument supplied."
}

if ($Version -notmatch '^\d{4}\.[1-9]\d?\.\d+$') {
    throw "Invalid CalVer '$Version': expected YYYY.M.N without leading month zero (e.g. 2026.12.1 or 2027.1.0)."
}

$Month = [int]($Version.Split('.')[1])
if ($Month -lt 1 -or $Month -gt 12) {
    throw "Invalid month in CalVer '$Version': expected 1..12."
}

$Utf8NoBom = [System.Text.UTF8Encoding]::new($false)
[System.IO.File]::WriteAllText($VersionFile, "$Version`n", $Utf8NoBom)

# 1. package.json
$PkgPath = Join-Path $Root 'package.json'
$PkgRaw = [System.IO.File]::ReadAllText($PkgPath, $Utf8NoBom)
$PkgNew = [regex]::Replace($PkgRaw, '("version"\s*:\s*")[^"]+(")', "`${1}$Version`${2}", 1)
[System.IO.File]::WriteAllText($PkgPath, $PkgNew, $Utf8NoBom)

# 2. src-tauri/Cargo.toml (only [package] version)
$CargoPath = Join-Path $Root 'src-tauri\Cargo.toml'
$CargoRaw = [System.IO.File]::ReadAllText($CargoPath, $Utf8NoBom)
$CargoNew = [regex]::Replace($CargoRaw, '(?m)^(version\s*=\s*")[^"]+(")', "`${1}$Version`${2}", 1)
[System.IO.File]::WriteAllText($CargoPath, $CargoNew, $Utf8NoBom)

# 3. src-tauri/tauri.conf.json
$TauriPath = Join-Path $Root 'src-tauri\tauri.conf.json'
$TauriRaw = [System.IO.File]::ReadAllText($TauriPath, $Utf8NoBom)
$TauriNew = [regex]::Replace($TauriRaw, '("version"\s*:\s*")[^"]+(")', "`${1}$Version`${2}", 1)
[System.IO.File]::WriteAllText($TauriPath, $TauriNew, $Utf8NoBom)

Write-Host "Synchronized all manifests to VERSION=$Version"
