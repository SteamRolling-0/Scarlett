
$ErrorActionPreference = "Stop"

cd "$HOME\Downloads\Scarlett"

git pull --ff-only origin main
if ($LASTEXITCODE -ne 0) { throw "Git sync failed" }

.\crates\scarlett-plugin-vicehook\build.ps1
if ($LASTEXITCODE -ne 0) { throw "Build failed" }

Write-Host "SCARLETT updated and built successfully."
