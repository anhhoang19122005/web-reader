@echo off
rem Nhap dup de chon che do chay reader.ps1. Hoac: reader.cmd 1|2|3|4|5|6|7|8 de bo qua menu.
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
echo   6  Domain     Nhu 4 nhung dung ten mien Cloudflare cua ban, co mat khau
echo   7  STOP       Dung tunnel, web, API va VieNeu dang chay ngam
echo   8  Zero Trust Web ^(3100^) + API local, dung connector Cloudflare da cai
echo.
choice /c 12345678 /n /m "Chon 1-8: "
set "pick=%errorlevel%"
:run
set "flags=-"
if "%pick%"=="1" set "flags="
if "%pick%"=="2" set "flags=-Tunnel"
if "%pick%"=="3" set "flags=-Restart -Publish"
if "%pick%"=="4" set "flags=-Restart -SelfHost"
if "%pick%"=="5" set "flags=-Restart -SelfHost -Tailscale"
if "%pick%"=="6" set "flags=-Restart -SelfHost -Domain"
if "%pick%"=="7" set "flags=-Stop"
if "%pick%"=="8" set "flags=-Restart -LocalOnly"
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
if "%pick%"=="7" if %result%==0 goto end
if "%pick%"=="8" if %result%==0 (
  echo Hoan tat. Reader local: http://127.0.0.1:3100/library
  goto end
)
if %result%==0 (echo Hoan tat. Dia chi web (che do 3, 4, 5, 6^) nam trong .reader-deploy\login.txt) else (echo That bai voi ma loi %result%. Xem thong bao phia tren.)
:end
pause
exit /b %result%
