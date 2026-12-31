@echo off
rem Nhap dup de chon che do hoac truyen so 1-9 de bo qua menu.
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
echo   7  Zero Trust Dung domain da cau hinh trong Cloudflare Zero Trust
echo   8  Desktop    Mo Reader native tren Windows
echo   9  STOP       Dung tunnel, web, API va VieNeu dang chay ngam
echo.
choice /c 123456789 /n /m "Chon 1-9: "
set "pick=%errorlevel%"
:run
if "%pick%"=="8" goto desktop
set "flags=-"
if "%pick%"=="1" set "flags="
if "%pick%"=="2" set "flags=-Tunnel"
if "%pick%"=="3" set "flags=-Restart -Publish"
if "%pick%"=="4" set "flags=-Restart -SelfHost"
if "%pick%"=="5" set "flags=-Restart -SelfHost -Tailscale"
if "%pick%"=="6" set "flags=-Restart -SelfHost -Domain"
if "%pick%"=="7" set "flags=-Restart -ZeroTrust"
if "%pick%"=="9" set "flags=-Stop"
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
if "%pick%"=="9" if %result%==0 goto end
if %result%==0 (echo Hoan tat. Dia chi web (che do 3, 4, 5, 6^) nam trong .reader-deploy\login.txt) else (echo That bai voi ma loi %result%. Xem thong bao phia tren.)
goto end
:desktop
where pwsh >nul 2>nul
if %errorlevel%==0 (
  pwsh -NoProfile -ExecutionPolicy Bypass -File "%~dp0reader-desktop.ps1"
) else (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0reader-desktop.ps1"
)
set "result=%errorlevel%"
if %result%==0 exit /b 0
echo Khong mo duoc Reader Desktop. Xem loi phia tren.
:end
pause
exit /b %result%
