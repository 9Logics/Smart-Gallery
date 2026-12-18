@echo off
cd /d "%~dp0"
echo Checking for updates...
git pull
if exist "Project Gallery One.exe" (
    start "" "Project Gallery One.exe"
) else (
    cargo run --release
)
