@echo off
setlocal
if exist "%~dp0dist\ClashMeter.exe" (
  start "" "%~dp0dist\ClashMeter.exe" %*
  exit /b
)
if exist "%~dp0target\release\ClashMeter.exe" (
  start "" "%~dp0target\release\ClashMeter.exe" %*
  exit /b
)
echo Run cargo build --locked --release in the project folder first.
pause
