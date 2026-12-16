param([string]$Python = 'python')
$ErrorActionPreference = 'Stop'
Push-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
try {
    & $Python -B -m PyInstaller --onefile --windowed --name ClashMeter --icon icon.ico --add-data 'icon.ico;.' --noconfirm meter.py
    if ($LASTEXITCODE -ne 0) { throw "PyInstaller returned $LASTEXITCODE" }
    Get-FileHash -LiteralPath '.\dist\ClashMeter.exe' -Algorithm SHA256
} finally {
    Pop-Location
}
