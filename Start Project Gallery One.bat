@echo off
cd /d "%~dp0"
echo Checking for updates...
git pull
if exist ".venv\Scripts\pythonw.exe" (
    start "" ".venv\Scripts\pythonw.exe" app.py --bridge
) else (
    start "" pythonw app.py --bridge
)
