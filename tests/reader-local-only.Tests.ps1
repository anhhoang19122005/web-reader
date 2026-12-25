#requires -Version 7.4
# Run: pwsh -NoProfile -File tests/reader-local-only.Tests.ps1
$ErrorActionPreference = 'Stop'
$launcher = Join-Path (Split-Path $PSScriptRoot) 'reader.ps1'
$tokens = $null; $errors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile($launcher, [ref]$tokens, [ref]$errors)
if ($errors.Count) { throw ($errors.Message -join "`n") }
function Assert($Condition, $Message) { if (-not $Condition) { throw $Message } }
foreach ($name in 'Resolve-ReaderCredentials', 'Stop-Reader', 'Get-ReaderVieNeuProcesses') {
    $definition = $ast.Find({ param($node) $node -is [Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq $name }, $true)
    . ([scriptblock]::Create($definition.Extent.Text))
}
$fixture = Join-Path ([IO.Path]::GetTempPath()) "reader-local-only-test-$([guid]::NewGuid())"
New-Item -ItemType Directory -Path $fixture | Out-Null
$originalEnv = @{}
foreach ($name in 'API_ACCESS_TOKEN', 'READER_ACCESS_TOKEN', 'READER_WEB_PASSWORD', 'READER_DOMAIN') { $originalEnv[$name] = [Environment]::GetEnvironmentVariable($name); Remove-Item "Env:$name" -ErrorAction SilentlyContinue }
try {
    $credentialsPath = Join-Path $fixture 'credentials.json'
    $blocked = $false
    try { Resolve-ReaderCredentials $credentialsPath -RequireShared | Out-Null } catch { $blocked = $true }
    Assert $blocked 'LocalOnly accepted missing shared credentials'
    Assert (!(Test-Path $credentialsPath)) 'LocalOnly generated a machine-specific credential file'
    $env:API_ACCESS_TOKEN = 'fixture-shared-token'
    $env:READER_WEB_PASSWORD = 'fixture-shared-password'
    $resolved = Resolve-ReaderCredentials $credentialsPath -RequireShared
    Assert ($resolved.apiToken -ceq $env:API_ACCESS_TOKEN -and $resolved.password -ceq $env:READER_WEB_PASSWORD) 'Shared credentials were replaced'
    Assert (!(Test-Path $credentialsPath)) 'Environment credentials were persisted'
    $env:READER_ACCESS_TOKEN = 'fixture-different-token'
    $blocked = $false
    try { Resolve-ReaderCredentials $credentialsPath -RequireShared | Out-Null } catch { $blocked = $true }
    Assert $blocked 'Different web and API tokens were accepted'
    Remove-Item Env:API_ACCESS_TOKEN
    $resolved = Resolve-ReaderCredentials $credentialsPath -RequireShared
    Assert ($resolved.apiToken -ceq $env:READER_ACCESS_TOKEN) 'READER_ACCESS_TOKEN alias was ignored'
    Remove-Item Env:READER_ACCESS_TOKEN, Env:READER_WEB_PASSWORD
    $first = Resolve-ReaderCredentials $credentialsPath
    $second = Resolve-ReaderCredentials $credentialsPath
    Assert ($first.apiToken -ceq $second.apiToken -and $first.password -ceq $second.password) 'Legacy credentials are not stable across runs'
    $env:API_ACCESS_TOKEN = 'unrelated-inherited-token'
    $legacy = Resolve-ReaderCredentials $credentialsPath
    Assert ($legacy.apiToken -ceq $first.apiToken) 'Legacy mode changed its credential precedence'
    Remove-Item Env:API_ACCESS_TOKEN


    $root = $fixture; $work = Join-Path $root '.reader-deploy'
    New-Item -ItemType Directory -Path $work, (Join-Path $root 'web') | Out-Null
    $global:readerLocalOnlyStopped = @()
    $global:readerLocalOnlyStarted = @()
    function Get-CimInstance {
        param($ClassName, $Filter)
        @(
            [pscustomobject]@{ ProcessId = 10; Name = 'cloudflared.exe'; ExecutablePath = 'C:\cloudflared.exe'; CommandLine = 'cloudflared.exe tunnel run --token fixture'; ParentProcessId = 1 },
            [pscustomobject]@{ ProcessId = 11; Name = 'cloudflared.exe'; ExecutablePath = 'C:\cloudflared.exe'; CommandLine = 'cloudflared.exe --no-autoupdate tunnel run'; ParentProcessId = 1 },
            [pscustomobject]@{ ProcessId = 12; Name = 'node.exe'; ExecutablePath = 'C:\node.exe'; CommandLine = 'node node_modules/next/dist/bin/next start -p 3100 -H 127.0.0.1'; ParentProcessId = 1 }
        ) | Where-Object { -not $Filter -or $Filter -eq "ProcessId=$($_.ProcessId)" }
    }
    function Stop-Process { param($Id, [switch]$Force, $ErrorAction) $global:readerLocalOnlyStopped += $Id }
    function Wait-Process { param($Id, $Timeout, $ErrorAction) }
    function Get-Process { param($Id, $ErrorAction) }
    function Get-Command { param($Name, $ErrorAction) }
    Stop-Reader
    Assert (($global:readerLocalOnlyStopped -join ',') -eq '12') 'Stop touched an external connector or failed to stop Reader'

    $ZeroTrust = $true; $SelfHost = $true; $Tailscale = $false; $Domain = $false
    $Port = 8083; $localApiUrl = 'http://127.0.0.1:8083'
    $env:READER_WEB_PASSWORD = 'fixture-shared-password'
    $env:READER_DOMAIN = 'reader.example.com'
    $envFile = Join-Path $fixture '.env'
    $domainSetup = $ast.EndBlock.Statements | Where-Object { $_ -is [Management.Automation.Language.IfStatementAst] -and $_.Clauses[0].Item1.Extent.Text -eq '$Domain -or $ZeroTrust' }
    Assert ([bool]$domainSetup) 'Zero Trust domain setup not found'
    & ([scriptblock]::Create($domainSetup.Extent.Text))
    $env:READER_DOMAIN = 'https://reader.example.com/path'
    $blocked = $false
    try { & ([scriptblock]::Create($domainSetup.Extent.Text)) } catch { $blocked = $true }
    Assert $blocked 'Zero Trust accepted a URL as the hostname'
    function Read-Host { param($Prompt) ' Reader.Example.com ' }
    Remove-Item Env:READER_DOMAIN
    & ([scriptblock]::Create($domainSetup.Extent.Text))
    Assert ($env:READER_DOMAIN -ceq 'reader.example.com' -and !(Test-Path $envFile)) 'Domain prompt changed environment-only configuration'
    Set-Content -LiteralPath $envFile -Value 'MONGODB_DATABASE=fixture'
    Remove-Item Env:READER_DOMAIN
    & ([scriptblock]::Create($domainSetup.Extent.Text))
    Assert ((Get-Content -LiteralPath $envFile -Raw).Contains('READER_DOMAIN=reader.example.com')) 'Prompted domain was not saved to the existing configuration'
    # A recycled saved tunnel PID can point to the Windows service.
    @{ tunnelPid = 10; webPid = 0 } | ConvertTo-Json | Set-Content (Join-Path $work 'web-state.json')
    function Invoke-FixtureTool { $global:LASTEXITCODE = 0 }
    function Use-Tool { param($Name, $WingetId) 'Invoke-FixtureTool' }
    function Get-NetTCPConnection { param($LocalPort, $State, $ErrorAction) }
    function Start-Process {
        param($FilePath, $ArgumentList, $WorkingDirectory, $WindowStyle, [switch]$PassThru, $RedirectStandardOutput, $RedirectStandardError)
        $global:readerLocalOnlyStarted += ,$ArgumentList
        [pscustomobject]@{ Id = 99; HasExited = $false }
    }
    function Invoke-WebRequest { param($Uri, $TimeoutSec, [switch]$SkipHttpErrorCheck) [pscustomobject]@{ StatusCode = 200 } }
    function Start-Sleep { param($Seconds) }
    function Write-Step { param($Text) }
    function Stop-Step { }
    $selfHost = $ast.EndBlock.Statements | Where-Object { $_ -is [Management.Automation.Language.IfStatementAst] -and $_.Clauses[0].Item1.Extent.Text -eq '$SelfHost' } | Select-Object -Last 1
    Assert ([bool]$selfHost) 'Self-host entry point not found'
    $startupOutput = (& ([scriptblock]::Create($selfHost.Extent.Text)) 6>&1 | Out-String)
    $state = Get-Content (Join-Path $work 'web-state.json') -Raw | ConvertFrom-Json
    Assert ($state.mode -eq 'ZeroTrust' -and $state.apiPort -eq 8083 -and $state.webPid -eq 99 -and -not $state.tunnelPid -and -not $state.tunnelUrl) 'Zero Trust state does not retain Reader ownership'
    Assert ($state.publicUrl -eq 'https://reader.example.com') 'Public domain is missing from Reader state'
    Assert ($startupOutput.Contains('Reader: https://reader.example.com/library')) 'Reader did not show its public URL'
    Assert ($startupOutput.Contains('Origin cho connector Zero Trust: http://127.0.0.1:3100')) 'Connector origin diagnostic is missing'
    $modeParameter = $ast.ParamBlock.Parameters | Where-Object { $_.Name.VariablePath.UserPath -eq 'ZeroTrust' }
    Assert ($modeParameter.Extent.Text -match "Alias\('LocalOnly'\)") 'Existing LocalOnly entry point was removed'
    Assert ($global:readerLocalOnlyStarted.Count -eq 1 -and ($global:readerLocalOnlyStarted[0] -join ' ') -match 'next start -p 3100 -H 127.0.0.1') 'LocalOnly launched an unexpected process'
    Assert (($global:readerLocalOnlyStopped -join ',') -eq '12') 'LocalOnly stopped a reused external connector PID'
    Assert (!(Test-Path (Join-Path $work 'login.txt')) -and !(Test-Path (Join-Path $work 'tunnel-history.txt'))) 'LocalOnly persisted login secrets or tunnel history'
    Write-Host 'PASS: shared env credentials, legacy fallback, domain validation/prompt, public URL, Zero Trust startup/state and external connector preservation.'
} finally {
    foreach ($name in $originalEnv.Keys) { [Environment]::SetEnvironmentVariable($name, $originalEnv[$name]) }
    $resolvedFixture = (Resolve-Path -LiteralPath $fixture).Path
    if ((Split-Path $resolvedFixture -Parent) -ne ([IO.Path]::GetTempPath()).TrimEnd('\') -or (Split-Path $resolvedFixture -Leaf) -notlike 'reader-local-only-test-*') { throw 'Unexpected fixture path' }
    Remove-Item -LiteralPath $resolvedFixture -Recurse -Force
}
