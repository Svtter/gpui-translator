@echo off
setlocal
cd /d "%~dp0\.."

for /f "tokens=2 delims=#" %%v in ('cargo pkgid') do set "VERSION=%%v"
if not defined VERSION set "VERSION=0.0.0"

if not exist "target\release\gpui-translator.exe" (
  echo [!] target\release\gpui-translator.exe not found, run: cargo build --release
  exit /b 1
)

set "ISCC=%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe"
if not exist "%ISCC%" set "ISCC=%ProgramFiles(x86)%\Inno Setup 6\ISCC.exe"
if not exist "%ISCC%" (
  echo [!] Inno Setup not found. Install: winget install JRSoftware.InnoSetup
  exit /b 1
)

cd installer
"%ISCC%" /Q /DMyAppVersion=%VERSION% gpui-translator.iss
if errorlevel 1 ( popd & exit /b 1 )
echo [OK] installer\Output\gpui-translator-%VERSION%-setup-x64.exe
