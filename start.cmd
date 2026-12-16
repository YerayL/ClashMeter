@echo off
setlocal
where.exe pythonw.exe >nul 2>&1
if not errorlevel 1 (
  start "" pythonw.exe -E -s -B -X utf8 "%~dp0meter.py" %*
  exit /b
)
where.exe pyw.exe >nul 2>&1
if not errorlevel 1 (
  start "" pyw.exe -3 -E -s -B -X utf8 "%~dp0meter.py" %*
  exit /b
)
echo Please install Python 3.10 or newer with Tk support, then run start.cmd again.
pause
