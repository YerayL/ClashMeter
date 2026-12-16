$ErrorActionPreference = 'Stop'
Push-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
try {
    cargo test --locked
    if ($LASTEXITCODE -ne 0) { throw 'Tests failed' }
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw 'Build failed' }
    New-Item -ItemType Directory -Path .\dist -Force | Out-Null
    Copy-Item -LiteralPath .\target\release\ClashMeter.exe -Destination .\dist\ClashMeter.exe -Force
    Get-FileHash -LiteralPath .\dist\ClashMeter.exe -Algorithm SHA256
} finally {
    Pop-Location
}
