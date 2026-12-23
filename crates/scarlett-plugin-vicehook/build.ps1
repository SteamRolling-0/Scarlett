$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
Set-Location $RepoRoot

cargo build --release -p scarlett-plugin-vicehook
if ($LASTEXITCODE -ne 0) {
    throw "Cargo build failed with exit code $LASTEXITCODE"
}

$Artifact = Join-Path $RepoRoot "target\release\scarlett_plugin_vicehook.dll"
if (-not (Test-Path $Artifact)) {
    throw "Compiled plugin not found: $Artifact"
}

$Dist = Join-Path $RepoRoot "dist"
New-Item -ItemType Directory -Force -Path $Dist | Out-Null
Copy-Item -Force $Artifact (Join-Path $Dist "Scarlett.asi")

$Destination = "D:\fox\vodka\mods"
if (Test-Path $Destination) {
    Copy-Item -Force $Artifact (Join-Path $Destination "Scarlett.asi")
    Write-Host "Copied Scarlett.asi to $Destination" -ForegroundColor Green
}

Write-Host "Created $Dist\Scarlett.asi" -ForegroundColor Green
