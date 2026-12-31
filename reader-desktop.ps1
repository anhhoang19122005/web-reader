#requires -Version 5.1
param([switch]$BuildOnly)

$ErrorActionPreference = 'Stop'
if ([Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne 'X64') {
    throw 'Reader Desktop supports Windows x64.'
}

function Install-DesktopDependency([string]$Id, [string[]]$Options = @()) {
    $winget = Get-Command winget.exe -ErrorAction SilentlyContinue
    if (-not $winget) { throw 'Install Microsoft App Installer to enable WinGet, then run reader.cmd 8 again.' }
    & $winget.Source install --id $Id --exact --source winget --accept-source-agreements --accept-package-agreements --disable-interactivity @Options | Out-Host
    if ($LASTEXITCODE -eq 3010) { throw 'Restart Windows to complete tool installation, then run reader.cmd 8 again.' }
    if ($LASTEXITCODE -ne 0) { throw "WinGet could not install $Id (exit $LASTEXITCODE)." }
}

# reader.ps1 needs PowerShell 7 and hands over the API token through this process.
if (-not $BuildOnly -and $PSVersionTable.PSVersion.Major -lt 7) {
    $pwsh = Join-Path $env:ProgramFiles 'PowerShell\7\pwsh.exe'
    $existingPwsh = Get-Command pwsh.exe -ErrorAction SilentlyContinue
    if ($existingPwsh) { $pwsh = $existingPwsh.Source }
    elseif (-not (Test-Path -LiteralPath $pwsh)) { Install-DesktopDependency 'Microsoft.PowerShell' }
    & $pwsh -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath
    exit $LASTEXITCODE
}

$vsInstaller = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer'
$vswhere = Join-Path $vsInstaller 'vswhere.exe'
$vcComponent = 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64'
$vsWorkload = 'Microsoft.VisualStudio.Workload.VCTools'
$sdkComponent = 'Microsoft.VisualStudio.Component.Windows11SDK.26100'
$vsComponents = @('--add', $vsWorkload, '--add', $vcComponent, '--add', $sdkComponent)

function Find-DesktopCompiler {
    if (Test-Path -LiteralPath $vswhere) {
        & $vswhere -products '*' -latest -requires $vcComponent -property installationPath
    }
}

function Test-DesktopSDK {
    $kit = Get-ItemPropertyValue 'HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots' -Name KitsRoot10 -ErrorAction SilentlyContinue
    if (-not $kit) { $kit = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10' }
    $lib = Join-Path $kit 'Lib'
    return [bool](Get-ChildItem -LiteralPath $lib -Directory -ErrorAction SilentlyContinue | Where-Object {
        (Test-Path -LiteralPath (Join-Path $_.FullName 'um\x64\kernel32.lib')) -and
        (Test-Path -LiteralPath (Join-Path $_.FullName 'ucrt\x64\ucrt.lib'))
    } | Select-Object -First 1)
}

if (-not (Find-DesktopCompiler) -or -not (Test-DesktopSDK)) {
    $existing = if (Test-Path -LiteralPath $vswhere) { & $vswhere -products Microsoft.VisualStudio.Product.BuildTools -latest -property installationPath }
    if ($existing) {
        Write-Host 'Adding the MSVC compiler and Windows SDK to Visual Studio Build Tools...'
        $setup = Join-Path $vsInstaller 'setup.exe'
        $arguments = @('modify', '--installPath', ('"' + $existing + '"'), '--quiet', '--norestart') + $vsComponents
        $result = Start-Process -FilePath $setup -ArgumentList $arguments -WindowStyle Hidden -Wait -PassThru
        if ($result.ExitCode -eq 3010) { throw 'Restart Windows to finish installing MSVC, then run reader.cmd 8 again.' }
        if ($result.ExitCode -ne 0) { throw "Visual Studio Installer failed (exit $($result.ExitCode))." }
    } else {
        Write-Host 'Installing Visual Studio C++ Build Tools and the Windows SDK...'
        Install-DesktopDependency 'Microsoft.VisualStudio.2022.BuildTools' @('--override', ((@('--wait', '--quiet', '--norestart') + $vsComponents) -join ' '))
    }
    if (-not (Find-DesktopCompiler) -or -not (Test-DesktopSDK)) { throw 'The MSVC compiler or Windows SDK was not detected after installation.' }
}

$rustup = Join-Path $env:USERPROFILE '.cargo\bin\rustup.exe'
if ($env:CARGO_HOME) { $rustup = Join-Path $env:CARGO_HOME 'bin\rustup.exe' }
if (-not (Test-Path -LiteralPath $rustup)) {
    $existingRustup = Get-Command rustup.exe -ErrorAction SilentlyContinue
    if ($existingRustup) { $rustup = $existingRustup.Source }
    else { Install-DesktopDependency 'Rustlang.Rustup' @('--silent') }
}
if (-not (Test-Path -LiteralPath $rustup)) { throw 'Rustup was not detected after installation.' }
$target = 'x86_64-pc-windows-msvc'
$toolchain = "stable-$target"
if (-not (& $rustup toolchain list | Where-Object { $_ -match ('^' + [regex]::Escape($toolchain) + '(?:\s|$)') })) {
    & $rustup toolchain install $toolchain --profile minimal
    if ($LASTEXITCODE -ne 0) { throw "Rustup could not install $toolchain (exit $LASTEXITCODE)." }
}

$desktop = Join-Path $PSScriptRoot 'desktop'
$targetDirectory = Join-Path $desktop 'target'
Push-Location -LiteralPath $desktop
try {
    & $rustup run $toolchain cargo build --target-dir $targetDirectory --target $target --locked --release
    if ($LASTEXITCODE -ne 0) { throw "Reader Desktop build failed (exit $LASTEXITCODE)." }
} finally {
    Pop-Location
}
$app = Join-Path $targetDirectory "$target\release\reader-desktop.exe"
if (-not (Test-Path -LiteralPath $app)) { throw 'Reader Desktop executable was not created.' }
Write-Host "Reader Desktop: $app"
if ($BuildOnly) { return }

# The API is optional: local EPUB files must open even when MongoDB is unreachable.
$apiVariables = 'READER_DESKTOP_API_ENDPOINT', 'READER_DESKTOP_API_TOKEN'
$apiVariables | ForEach-Object { Remove-Item "Env:$_" -ErrorAction SilentlyContinue }
$start = @{ FilePath = $app }
try { & (Join-Path $PSScriptRoot 'reader.ps1') -Desktop } catch {
    # Without this the app would run this script again.
    $start.ArgumentList = '--offline'
    Write-Warning "Reader API is unavailable; opening for local EPUB files only. $($_.Exception.Message)"
}
Start-Process @start
$apiVariables | ForEach-Object { Remove-Item "Env:$_" -ErrorAction SilentlyContinue }
