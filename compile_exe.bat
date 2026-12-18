@echo off
cd /d "%~dp0"
echo Compiling Project Gallery One (Rust Edition)...
taskkill /F /IM "Project Gallery One.exe" >nul 2>&1
cargo build --release
if errorlevel 1 (
    echo Build failed!
    pause
    exit /b 1
)
copy /Y "target\release\project-gallery-one.exe" "Project Gallery One.exe" >nul
copy /Y "target\release\DirectML.dll" "DirectML.dll" >nul
echo Done! Built Project Gallery One.exe
