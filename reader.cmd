@echo off
rem Nhap dup de chon che do chay reader.ps1. Hoac: reader.cmd 1|2|3|4|5 de bo qua menu.
chcp 65001 >nul
cd /d "%~dp0"
set "PATH=%PATH%;%APPDATA%\npm"
set "pick=%~1"
if defined pick goto run
echo.
echo   1  Dev        API (8081) + web (3000) tren may nay
echo   2  Tunnel     API + Cloudflare tunnel, khong deploy
echo   3  Vercel     Build lai API + tunnel + deploy web len Vercel
echo   4  Self-host  Build lai API + web chay tren may nay qua tunnel (khong Vercel)
echo   5  Tailscale  Nhu 4 nhung dung Tailscale Funnel (dia chi ts.net co dinh)
echo.
choice /c 12345 /n /m "Chon 1-5: "
set "pick=%errorlevel%"
:run
set "flags=-"
if "%pick%"=="1" set "flags="
if "%pick%"=="2" set "flags=-Tunnel"
if "%pick%"=="3" set "flags=-Restart -Publish"
if "%pick%"=="4" set "flags=-Restart -SelfHost"
if "%pick%"=="5" set "flags=-Restart -SelfHost -Tailscale"
if "%flags%"=="-" (
  echo Lua chon khong hop le: %pick%
  pause
  exit /b 1
)
where pwsh >nul 2>nul
if %errorlevel%==0 (
  pwsh -NoProfile -ExecutionPolicy Bypass -File "%~dp0reader.ps1" %flags%
) else (
  rem Chua co PowerShell 7: reader.ps1 tu cai pwsh roi chay lai chinh no.
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0reader.ps1" %flags%
)
set "result=%errorlevel%"
echo.
if %result%==0 (echo Hoan tat. Dia chi web (che do 3, 4, 5^) nam trong .reader-deploy\login.txt) else (echo That bai voi ma loi %result%. Xem thong bao phia tren.)
pause
exit /b %result%
