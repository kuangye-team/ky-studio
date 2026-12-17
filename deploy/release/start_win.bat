@echo off
setlocal DisableDelayedExpansion
cd /d "%~dp0"
if errorlevel 1 exit /b 1

if not exist ".env" (
  copy /y ".env.example" ".env" >nul
  if errorlevel 1 exit /b 1
)
for /f "usebackq eol=# tokens=1,* delims==" %%A in (".env") do set "%%A=%%B"
set "STUDIO_RESOURCE_PACK=.\bin\resources.pak"
if not exist "bin\server_windows_amd64.exe" goto missing
if not exist "%STUDIO_RESOURCE_PACK%" goto missing
"bin\server_windows_amd64.exe"
exit /b %errorlevel%

:missing
echo Missing workspace files. Extract the complete release archive. >&2
exit /b 1
