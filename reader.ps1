# Novel Reader — một script duy nhất, chạy tại thư mục Reader:
#   .\reader.ps1                     Dev: Go API (8081) + web Next.js (3000)
#   .\reader.ps1 -Tunnel             API riêng + Cloudflare Quick Tunnel (không deploy)
#   .\reader.ps1 -Publish            Như -Tunnel rồi cập nhật env + redeploy web trên Vercel
#   .\reader.ps1 -Restart -Publish   Sau khi sửa backend: build lại API đang chạy
#   .\reader.ps1 -ZeroTrust          Chạy Reader qua READER_DOMAIN với connector Zero Trust do Dashboard quản lý
#   .\reader.ps1 -Restart -SelfHost  Không dùng Vercel: web Next.js chạy trên máy này, tunnel trỏ thẳng vào web
#   .\reader.ps1 -Restart -SelfHost -Tailscale   Như trên nhưng dùng Tailscale Funnel (địa chỉ <máy>.<tailnet>.ts.net cố định)
#   .\reader.ps1 -Restart -SelfHost -Domain      Như trên nhưng dùng tên miền Cloudflare của bạn (READER_DOMAIN trong .env), có mật khẩu
#   .\reader.ps1 -SelfHost -Domain -DomainTunnelName <tên> -Unattended   Khởi động khi đăng nhập Windows bằng tunnel đã chọn
# READER_DOMAIN_TUNNEL_NAME trong .env giữ tên tunnel cố định khi chạy -SelfHost -Domain.
#   .\reader.ps1 -Desktop            Chạy API + web trên máy này cho Reader Desktop, không mở tunnel (reader-desktop.ps1 gọi)
#   .\reader.ps1 -Stop               Dừng tunnel, API và web (kể cả dev local), Piper và VieNeu của Reader
#   .\reader.ps1 -LocalVoiceDevice Cpu|Gpu|Auto   Chọn thiết bị cho giọng VieNeu local (GPU cần NVIDIA CUDA)
# Khi mở trực tiếp, chọn giọng local và thiết bị VieNeu trong terminal. Không bấm phím trong 5 giây thì dùng mặc định.
# Máy mới tự cài PowerShell 7, Go, Node.js, Git, uv, cloudflared, Vercel CLI, VC++ Redistributable, Piper và VieNeu khi cần.
# Bị chặn ExecutionPolicy: powershell -ExecutionPolicy Bypass -File .\reader.ps1
# File phải giữ UTF-8 có BOM và cú pháp đọc được bằng Windows PowerShell 5.1 cho tới bước chuyển sang pwsh 7.
param(
    [switch]$Publish,
    [switch]$Tunnel,
    [switch]$Restart,
    [switch]$SelfHost,
    [Alias('LocalOnly')][switch]$ZeroTrust,
    [switch]$Tailscale,
    [switch]$Domain,
    [ValidatePattern('^[a-zA-Z0-9][a-zA-Z0-9_-]*$')][string]$DomainTunnelName = 'novel-reader',
    [switch]$Unattended,
    [switch]$Desktop,
    [switch]$Stop,
    [ValidateRange(1, 65535)][int]$Port = 8083,
    # Nội bộ: dọn binary/log cũ của chế độ tunnel (tests/cleanup-reader-home.Tests.ps1 gọi trực tiếp).
    [switch]$Cleanup,
    [string]$DeployDirectory,
    [switch]$RetireProcesses,
    [int]$PreviousPort,
    [int]$PreviousTunnelPid,
    [ValidateSet('Auto', 'Cpu', 'Gpu')][string]$LocalVoiceDevice = 'Auto'
)
$ErrorActionPreference = 'Stop'

function Update-Path {
    $env:Path = @([Environment]::GetEnvironmentVariable('Path', 'Machine'), [Environment]::GetEnvironmentVariable('Path', 'User'), (Join-Path $env:APPDATA 'npm')) -join ';'
}

# Trả về đường dẫn lệnh, cài bằng winget nếu máy chưa có.
function Use-Tool([string]$Name, [string]$WingetId) {
    $command = Get-Command $Name -ErrorAction SilentlyContinue
    if ($command) { return $command.Source }
    if (-not (Get-Command winget -ErrorAction SilentlyContinue)) { throw "Máy chưa có winget nên không tự cài được $Name. Cài 'App Installer' từ Microsoft Store (hoặc cập nhật Windows) rồi chạy lại." }
    Write-Host "Đang cài $Name ($WingetId)..."
    winget install --id $WingetId --exact --silent --accept-source-agreements --accept-package-agreements | Out-Host
    Update-Path
    $command = Get-Command $Name -ErrorAction SilentlyContinue
    if (-not $command) { throw "Không cài được $Name. Cài thủ công (winget install $WingetId) rồi chạy lại." }
    return $command.Source
}

if ($PSVersionTable.PSVersion -lt [version]'7.4') {
    $pwsh = Use-Tool 'pwsh' 'Microsoft.PowerShell'
    $arguments = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $PSCommandPath)
    foreach ($entry in $PSBoundParameters.GetEnumerator()) {
        if ($entry.Value -is [switch]) { if ($entry.Value) { $arguments += "-$($entry.Key)" } }
        else { $arguments += "-$($entry.Key)"; $arguments += [string]$entry.Value }
    }
    & $pwsh @arguments
    exit $LASTEXITCODE
}

$root = $PSScriptRoot
$work = Join-Path $root '.reader-deploy'
if ($ZeroTrust) {
    if ($Tunnel -or $Publish -or $Tailscale -or $Domain) { throw '-ZeroTrust dùng connector Zero Trust đã cấu hình; không dùng chung với -Tunnel, -Publish, -Tailscale hoặc -Domain.' }
    $SelfHost = $true
}
if ($PSBoundParameters.ContainsKey('DomainTunnelName') -and -not $Domain) { throw '-DomainTunnelName cần -Domain.' }
if ($Desktop -and ($Publish -or $Tunnel -or $SelfHost -or $Restart)) { throw '-Desktop không dùng chung với chế độ khác.' }
if ($Desktop) { $SelfHost = $true }
if ($Unattended -and -not $SelfHost) { throw '-Unattended cần chế độ self-host.' }

# Mỗi dòng ghi lại tiến độ theo số bước đã xong để đọc được cùng log của winget, npm và uv.
$script:step = 0
$script:stepTotal = if ($ZeroTrust -or $Desktop) { 7 } elseif ($SelfHost) { 8 } elseif ($Publish) { 7 } elseif ($Tunnel) { 6 } else { 5 }
$script:stepTimer = [Diagnostics.Stopwatch]::new()

function Write-StepBar([string]$Text, [switch]$Completed) {
    $done = if ($Completed) { $script:step } else { $script:step - 1 }
    $fraction = $done / $script:stepTotal
    $percent = [int][Math]::Floor(100 * $fraction)
    $width = 16
    $filled = [int][Math]::Floor($width * $fraction)
    $empty = $width - $filled
    $status = if ($Completed) { 'Xong' } else { 'Bước' }
    $counter = '{0} {1:00}/{2:00}' -f $status, $script:step, $script:stepTotal
    $bar = ('#' * $filled) + ('-' * $empty)

    if ($Host.UI.SupportsVirtualTerminal -and -not [Console]::IsOutputRedirected -and
        -not (Test-Path Env:NO_COLOR) -and $PSStyle.OutputRendering -ne 'PlainText') {
        $accent = $PSStyle.Foreground.BrightGreen
        $muted = $PSStyle.Foreground.BrightBlack
        $reset = $PSStyle.Reset
        $bar = $accent + ('█' * $filled) + $muted + ('░' * $empty) + $reset
        $counter = $accent + $counter + $reset
    }

    Write-Host ('  {0}  [{1}]  {2,3}%  {3}' -f $counter, $bar, $percent, $Text)
}

function Write-Step([string]$Text) {
    if ($script:step -eq 0) { $script:stepTimer.Start() }
    $script:step++
    Write-StepBar $Text
}

function Stop-Step {
    $script:stepTimer.Stop()
    $elapsed = $script:stepTimer.Elapsed.ToString('hh\:mm\:ss')
    Write-StepBar "Hoàn tất trong $elapsed" -Completed
}

# Chỉ dọn binary/log cũ sau khi API và tunnel mới đã chạy; không bao giờ đụng process ngoài thư mục này.
function Invoke-DeployCleanup([string]$Directory, [switch]$Retire, [int]$OldPort, [int]$OldTunnelPid) {
    $work = (Get-Item -LiteralPath $Directory).FullName
    $state = Get-Content -LiteralPath (Join-Path $work 'state.json') -Raw | ConvertFrom-Json
    $credentials = Get-Content -LiteralPath (Join-Path $work 'credentials.json') -Raw | ConvertFrom-Json
    $headers = @{ 'X-Reader-Token' = $credentials.apiToken }
    if ((Invoke-RestMethod -Uri "http://127.0.0.1:$($state.port)/api/health" -Headers $headers -TimeoutSec 5).status -ne 'UP') {
        throw 'API hiện tại chưa sẵn sàng; không dọn tài nguyên cũ.'
    }
    if ($Retire -and (Invoke-RestMethod -Uri "$($state.tunnelUrl)/api/health" -Headers $headers -TimeoutSec 10).status -ne 'UP') {
        throw 'Tunnel hiện tại chưa sẵn sàng; không dừng process cũ.'
    }
    $activeBinary = Join-Path $work "reader-home-api-$($state.port).exe"
    $processes = @(Get-CimInstance Win32_Process)
    if ($activeBinary -notin @($processes | ForEach-Object { $_.ExecutablePath })) {
        throw 'Không xác nhận được process API hiện tại thuộc thư mục này; không dọn.'
    }
    if ($Retire) {
        foreach ($process in $processes) {
            if ($process.ExecutablePath -and (Split-Path $process.ExecutablePath) -eq $work -and
                $process.Name -match '^reader-home-api(?:-\d+)?\.exe$' -and $process.ExecutablePath -ne $activeBinary) {
                Stop-Process -Id $process.ProcessId -ErrorAction Stop
                Wait-Process -Id $process.ProcessId -Timeout 10 -ErrorAction SilentlyContinue
            }
            if ($OldPort -and $OldTunnelPid -and $process.ProcessId -eq $OldTunnelPid -and
                $process.ProcessId -ne $state.tunnelPid -and $process.Name -eq 'cloudflared.exe' -and
                $process.CommandLine -match "--url\s+`"?http://(?:127\.0\.0\.1|localhost):$OldPort(?:/)?(?:\s|`"|$)") {
                Stop-Process -Id $process.ProcessId -ErrorAction Stop
                Wait-Process -Id $process.ProcessId -Timeout 10 -ErrorAction SilentlyContinue
            }
        }
        $processes = @(Get-CimInstance Win32_Process)
    }
    $runningPaths = @($processes | ForEach-Object { $_.ExecutablePath })
    $files = @(Get-ChildItem -LiteralPath $work -File | Where-Object {
        $_.Name -match '^reader-home-api(?:-\d+)?\.exe$' -and $_.FullName -ne $activeBinary -and $_.FullName -notin $runningPaths
    })
    # Preserve logs when another tunnel is still running; its website may still use it.
    $otherTunnels = @($processes | Where-Object { $_.Name -eq 'cloudflared.exe' -and $_.ProcessId -ne $state.tunnelPid })
    if (!$otherTunnels.Count -and $state.tunnelUrl) {
        foreach ($log in Get-ChildItem -LiteralPath $work -File | Where-Object { $_.Name -match '^tunnel-\d+\.log$' }) {
            if (!([string](Get-Content -LiteralPath $log.FullName -Raw)).Contains([string]$state.tunnelUrl)) {
                $files += $log
                $stdout = "$($log.FullName).stdout"
                if (Test-Path -LiteralPath $stdout) { $files += Get-Item -LiteralPath $stdout }
            }
        }
    }
    $removedBytes = 0L
    $removedCount = 0
    foreach ($file in $files) {
        # OneDrive files can be reparse points without being symbolic links.
        if ($file.DirectoryName -ne $work -or $file.LinkType) { continue }
        try {
            Remove-Item -LiteralPath $file.FullName -ErrorAction Stop
            $removedBytes += $file.Length
            $removedCount++
        } catch { Write-Warning "Giữ lại $($file.Name): $($_.Exception.Message)" }
    }
    Write-Host ('Đã dọn {0} file cũ, giải phóng {1:N2} MiB; giữ API cổng {2}.' -f $removedCount, ($removedBytes / 1MB), $state.port)
}

if ($Cleanup) {
    if (-not $DeployDirectory) { $DeployDirectory = $work }
    Invoke-DeployCleanup $DeployDirectory -Retire:$RetireProcesses -OldPort $PreviousPort -OldTunnelPid $PreviousTunnelPid
    return
}

function Get-ReaderVieNeuProcesses($Processes) {
    $venv = Join-Path $root 'test\VieNeu-TTS\.venv\'
    $launchers = @($Processes | Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith($venv, 'OrdinalIgnoreCase') -and $_.CommandLine -like '*apps.openai_speech*' })
    $launchers
    # python.exe trong .venv chỉ là launcher; server thật là process con.
    $Processes | Where-Object { $_.ParentProcessId -in $launchers.ProcessId -and $_.CommandLine -like '*apps.openai_speech*' }
}

# Nhận diện theo đường dẫn/tham số riêng của Reader, không theo PID đã lưu (PID có thể đã cấp cho process khác).
# Tunnel dừng trước để Internet ngắt ngay.
function Stop-Reader {
    $all = @(Get-CimInstance Win32_Process)
    $apiPath = (Join-Path $root 'go-api').Replace("'", "''")
    $webPath = (Join-Path $root 'web').Replace("'", "''")
    $nextCli = [regex]::Escape((Join-Path $root 'web\node_modules\next\dist\bin\next'))
    $nextDev = '(?:^|[\s"'']){0}(?:\.js)?["'']?\s+dev(?:\s|$)' -f $nextCli
    $devRoots = @($all | Where-Object {
        $command = $_.CommandLine
        if ($command -and $_.Name -eq 'pwsh.exe') {
            ($command.Contains("Set-Location -LiteralPath '$apiPath';") -and $command -match '\srun\s+\./cmd/local\s*"?$') -or
            ($command.Contains("Set-Location -LiteralPath '$webPath';") -and $command -match '\srun\s+dev\s*"?$')
        } elseif ($command -and $_.Name -eq 'node.exe') {
            $command.Replace('/', '\') -match $nextDev
        }
    })
    # Go dev ở các phiên cũ chỉ có đường dẫn tương đối trên dòng lệnh. Xác thực API trước khi dừng.
    $goRunners = @($all | Where-Object { $_.Name -eq 'go.exe' -and $_.CommandLine -match '\srun\s+\./cmd/local\s*$' })
    if ($goRunners.Count) {
        $listeners = @(Get-NetTCPConnection -State Listen -LocalPort 8081 -ErrorAction SilentlyContinue)
        $legacyApi = $all | Where-Object { $_.Name -eq 'local.exe' -and $_.ProcessId -in $listeners.OwningProcess -and $_.ParentProcessId -in $goRunners.ProcessId } | Select-Object -First 1
        $credentialsPath = Join-Path $work 'credentials.json'
        if ($legacyApi -and (Test-Path -LiteralPath $credentialsPath)) {
            try {
                $token = (Get-Content -LiteralPath $credentialsPath -Raw | ConvertFrom-Json).apiToken
                if ($token -and (Invoke-RestMethod 'http://127.0.0.1:8081/api/health' -Headers @{ 'X-Reader-Token' = $token } -TimeoutSec 3).status -eq 'UP') {
                    $devRoots += $goRunners | Where-Object { $_.ProcessId -eq $legacyApi.ParentProcessId }
                }
            } catch { Write-Verbose 'Không xác minh được phiên Go dev cũ.' }
        }
    }
    $children = $all | Group-Object ParentProcessId -AsHashTable -AsString
    $pending = [Collections.Generic.Queue[object]]::new()
    $devIds = [Collections.Generic.HashSet[uint32]]::new()
    foreach ($process in $devRoots) { $pending.Enqueue($process) }
    while ($pending.Count) {
        $process = $pending.Dequeue()
        if (-not $devIds.Add([uint32]$process.ProcessId)) { continue }
        foreach ($child in $children[[string]$process.ProcessId]) {
            if ($child.CreationDate -ge $process.CreationDate) { $pending.Enqueue($child) }
        }
    }
    $piperPath = Join-Path $root 'tools\piper\piper.exe'
    $voiceLog = Join-Path $work 'vieneu-mem.log'
    $voiceMonitors = @($all | Where-Object {
        if ($_.Name -ne 'pwsh.exe' -or $_.CommandLine -notmatch '(?:^|\s)-EncodedCommand\s+([A-Za-z0-9+/=]+)(?:\s|$)') { return $false }
        try {
            $command = [Text.Encoding]::Unicode.GetString([Convert]::FromBase64String($Matches[1]))
            $command.Contains("Add-Content -LiteralPath '$voiceLog'")
        } catch { $false }
    })
    $groups = [ordered]@{
        'Tunnel' = @($all | Where-Object { $_.Name -eq 'cloudflared.exe' -and $_.CommandLine -and ($_.CommandLine.Contains('reader-quick-tunnel-config.yml') -or $_.CommandLine.Contains((Join-Path $work 'domain-tunnel.yml'))) })
        'Web'    = @($all | Where-Object { $_.Name -eq 'node.exe' -and $_.CommandLine -like '*node_modules/next/dist/bin/next start -p 3100 -H 127.0.0.1*' })
        'API'    = @($all | Where-Object { $_.ExecutablePath -and (Split-Path $_.ExecutablePath) -eq $work -and $_.Name -match '^reader-home-api(?:-\d+)?\.exe$' })
        'Local'  = @($all | Where-Object { $devIds.Contains([uint32]$_.ProcessId) })
        'VieNeu' = @(Get-ReaderVieNeuProcesses $all)
        'Piper'  = @($all | Where-Object { $_.ExecutablePath -eq $piperPath -and -not $devIds.Contains([uint32]$_.ProcessId) })
        'Theo dõi VieNeu' = $voiceMonitors
    }
    $tailscale = Get-Command tailscale -ErrorAction SilentlyContinue
    if ($tailscale -and ((& $tailscale.Source funnel status 2>$null) -join "`n") -match '127\.0\.0\.1:3100') {
        & $tailscale.Source funnel --https=443 off | Out-Null
        if ($LASTEXITCODE -eq 0) { Write-Host 'Tailscale Funnel: đã tắt.' } else { Write-Warning 'Không tắt được Tailscale Funnel.' }
    }
    $failed = $false
    foreach ($name in $groups.Keys) {
        $ids = @($groups[$name].ProcessId | Where-Object { $_ })
        if (-not $ids.Count) { Write-Host "${name}: không chạy."; continue }
        Stop-Process -Id $ids -Force -ErrorAction SilentlyContinue
        Wait-Process -Id $ids -Timeout 10 -ErrorAction SilentlyContinue
        $left = @(Get-Process -Id $ids -ErrorAction SilentlyContinue)
        if ($left.Count) { $failed = $true; Write-Warning "${name}: chưa dừng được PID $($left.Id -join ', ')." } else { Write-Host "${name}: đã dừng." }
    }
    if ($failed) { throw 'Còn process chưa dừng được.' }
}

if ($Stop) { Stop-Reader; return }

function Read-ReaderVoiceKey {
    if ([Console]::KeyAvailable) { [Console]::ReadKey($true).Key }
}

function Show-ReaderLocalVoiceMenu($Voices, [string[]]$DefaultIds, [string]$DefaultDevice) {
    $checked = [bool[]]::new($Voices.Count)
    $device = $DefaultDevice
    $deviceKeys = @{ A = 'Auto'; C = 'Cpu'; G = 'Gpu' }
    $deviceLabels = @{ Auto = 'Tự động'; Cpu = 'CPU'; Gpu = 'GPU NVIDIA (CUDA)' }
    Write-Host "`nChọn giọng local"
    for ($index = 0; $index -lt $Voices.Count; $index++) {
        $checked[$index] = $Voices[$index].Id -in $DefaultIds
        $mark = if ($checked[$index]) { 'x' } else { ' ' }
        Write-Host ('  {0}. [{1}] {2}' -f ($index + 1), $mark, $Voices[$index].Label)
    }
    Write-Host "Thiết bị VieNeu: $($deviceLabels[$device])"
    Write-Host ('Phím số bật/tắt giọng. A = Tự động, C = CPU, G = GPU NVIDIA.')
    Write-Host 'Enter để khởi động, Esc để dùng mặc định. Không bấm phím trong 5 giây sẽ tự khởi động.'

    $clock = [Diagnostics.Stopwatch]::StartNew()
    $waitingForInput = $true
    while (-not $waitingForInput -or $clock.Elapsed.TotalSeconds -lt 5) {
        $key = Read-ReaderVoiceKey
        if ($null -eq $key) { Start-Sleep -Milliseconds 50; continue }
        if ($key -eq 'Escape') { return @{ VoiceIds = $DefaultIds; Device = $DefaultDevice } }
        if ($key -eq 'Enter') { break }
        if ($waitingForInput) {
            $waitingForInput = $false
            Write-Host 'Đang chọn. Bấm Enter khi xong.'
        }
        if ($key.ToString() -match '^(?:D|NumPad)([1-9])$') {
            $index = [int]$Matches[1] - 1
            if ($index -lt $Voices.Count) {
                $checked[$index] = -not $checked[$index]
                $mark = if ($checked[$index]) { 'x' } else { ' ' }
                Write-Host ('  {0}. [{1}] {2}' -f ($index + 1), $mark, $Voices[$index].Label)
            }
        } elseif ($deviceKeys.ContainsKey($key.ToString())) {
            $device = $deviceKeys[$key.ToString()]
            Write-Host "Thiết bị VieNeu: $($deviceLabels[$device])"
        }
    }
    if ($waitingForInput -and $clock.Elapsed.TotalSeconds -ge 5) { Write-Host 'Đã hết 5 giây, dùng lựa chọn mặc định.' }
    return @{
        VoiceIds = @(for ($index = 0; $index -lt $Voices.Count; $index++) { if ($checked[$index]) { $Voices[$index].Id } })
        Device = $device
    }
}

# Piper: piper.exe + 2 giọng Việt (~63MB/giọng), tự tải lần đầu. PIPER_ENABLED=false để bỏ qua.
function Initialize-Piper([string[]]$VoiceIds) {
    if ($env:PIPER_ENABLED -eq 'false') { return }
    $piperDir = Join-Path $root 'tools\piper'
    $voicesDir = Join-Path $piperDir 'voices'
    $piperExe = Join-Path $piperDir 'piper.exe'
    $espeakDir = Join-Path $piperDir 'espeak-ng-data'
    $hfBase = 'https://huggingface.co/datasets/lamyaya88a/tts-ngochuyen-v1/resolve/main'
    New-Item -ItemType Directory -Path $voicesDir -Force | Out-Null
    if (-not (Test-Path $piperExe) -or -not (Test-Path $espeakDir)) {
        Write-Host 'Đang tải Piper...'
        $zipFile = Join-Path ([IO.Path]::GetTempPath()) 'piper_windows_amd64.zip'
        $tmpDir = Join-Path ([IO.Path]::GetTempPath()) 'piper_extract'
        Invoke-WebRequest -Uri 'https://github.com/rhasspy/piper/releases/download/2023.11.14-2/piper_windows_amd64.zip' -OutFile $zipFile
        if (Test-Path $tmpDir) { Remove-Item -Recurse -Force $tmpDir }
        Expand-Archive -LiteralPath $zipFile -DestinationPath $tmpDir -Force
        $nested = Join-Path $tmpDir 'piper'
        $sourceDir = if (Test-Path $nested) { $nested } else { $tmpDir }
        Copy-Item -LiteralPath (Join-Path $sourceDir 'piper.exe') -Destination $piperExe -Force
        Copy-Item -LiteralPath (Join-Path $sourceDir 'espeak-ng-data') -Destination $piperDir -Recurse -Force
        foreach ($dll in @('espeak-ng.dll', 'onnxruntime.dll', 'onnxruntime_providers_shared.dll', 'piper_phonemize.dll')) {
            $src = Join-Path $sourceDir $dll
            if (Test-Path $src) { Copy-Item -LiteralPath $src -Destination (Join-Path $piperDir $dll) -Force }
        }
        Remove-Item -Force $zipFile
        Remove-Item -Recurse -Force $tmpDir
    }
    $models = @(
        if ('local-duyoryx-sieutram' -in $VoiceIds) { 'duy_oryx.onnx'; 'duy_oryx.onnx.json' }
        if ('local-ngocngan-kechuyen' -in $VoiceIds) { 'ngoc_ngan.onnx'; 'ngoc_ngan.onnx.json' }
    )
    foreach ($name in $models) {
        $file = Join-Path $voicesDir $name
        $minimum = if ($name.EndsWith('.json')) { 1KB } else { 1MB }
        if ((Test-Path $file) -and (Get-Item $file).Length -ge $minimum) { continue }
        Write-Host "Đang tải model $name..."
        Invoke-WebRequest -Uri "$hfBase/$name" -OutFile $file
    }
    $env:PIPER_ENABLED = 'true'
    $env:PIPER_BIN = $piperExe
    $env:PIPER_ESPEAK_DATA = $espeakDir
    $env:PIPER_DUYORYX_MODEL = Join-Path $voicesDir 'duy_oryx.onnx'
    $env:PIPER_DUYORYX_CONFIG = Join-Path $voicesDir 'duy_oryx.onnx.json'
    $env:PIPER_NGOCNGAN_MODEL = Join-Path $voicesDir 'ngoc_ngan.onnx'
    $env:PIPER_NGOCNGAN_CONFIG = Join-Path $voicesDir 'ngoc_ngan.onnx.json'
}

# onnxruntime >= 1.20 (VieNeu) cần VC++ Redistributable >= 14.40; bản cũ hơn báo
# "DLL initialization routine failed" khi import. Cài/nâng cấp qua winget (có hộp thoại UAC).
function Initialize-VCRedist {
    $dll = Join-Path $env:SystemRoot 'System32\msvcp140.dll'
    $minimum = [version]'14.40'
    function Get-VCRedistVersion {
        if (-not (Test-Path -LiteralPath $dll)) { return [version]'0.0' }
        $info = (Get-Item -LiteralPath $dll).VersionInfo
        return [version]::new($info.FileMajorPart, $info.FileMinorPart)
    }
    $current = Get-VCRedistVersion
    if ($current -ge $minimum) { return }
    Write-Host "Đang cài Visual C++ Redistributable (hiện có $current, cần >= $minimum)..."
    winget install --id Microsoft.VCRedist.2015+.x64 --exact --silent --accept-source-agreements --accept-package-agreements | Out-Host
    $current = Get-VCRedistVersion
    if ($current -lt $minimum) { throw "Visual C++ Redistributable vẫn là $current. Cài thủ công: winget upgrade Microsoft.VCRedist.2015+.x64" }
}

function Test-VieNeuReady([string]$ExpectedBackend, [switch]$RequireCudaDevice) {
    try { $health = Invoke-RestMethod 'http://127.0.0.1:8000/health' -TimeoutSec 2 } catch { return $false }
    if ($health.status -ne 'ok' -or $health.sample_rate -ne 48000 -or -not $health.backend) { return $false }
    if ($ExpectedBackend -and $health.backend -ne $ExpectedBackend) { return $false }
    if ($RequireCudaDevice -and $health.device -notmatch '^cuda(?::\d+)?$') { return $false }
    # The Go API splits each chunk across this many streams (see go-api/vieneu.go).
    $env:VIENEU_MAX_STREAMS = [string]$health.max_streams
    Write-Host "VieNeu sẵn sàng trên port 8000: backend=$($health.backend), $($health.max_streams) luồng."
    return $true
}

# VieNeu: server Python local ở 127.0.0.1:8000. Máy mới tự clone + uv sync (bản CUDA nếu có card NVIDIA).
function Start-VieNeu([ValidateSet('Auto', 'Cpu', 'Gpu')][string]$Device) {
    if ($env:VIENEU_ENABLED -eq 'false') { return }
    $backend = $env:VIENEU_BACKEND
    $runtimeDevice = $env:VIENEU_DEVICE
    $expectedBackend = switch ($Device) {
        Cpu { $runtimeDevice = 'cpu'; 'onnx' }
        Gpu { $runtimeDevice = 'cuda'; 'pytorch' }
    }
    if ($expectedBackend) { $backend = $expectedBackend }

    $nvidia = Get-Command nvidia-smi -ErrorAction SilentlyContinue
    if ($Device -eq 'Gpu') {
        if (-not $nvidia) { throw 'VieNeu GPU cần card NVIDIA và driver có nvidia-smi.' }
        $gpuList = & $nvidia.Source -L 2>$null
        if ($LASTEXITCODE -ne 0 -or ($gpuList -join "`n") -notmatch '(?m)^GPU \d+:') {
            throw 'Không tìm thấy GPU NVIDIA khả dụng cho VieNeu.'
        }
    }
    $env:VIENEU_API_URL = 'http://127.0.0.1:8000/v1'
    # Một số bản VieNeu chỉ báo backend, nên không dùng PyTorch để suy ra thiết bị CUDA.
    if (Test-VieNeuReady -ExpectedBackend $expectedBackend -RequireCudaDevice:($Device -eq 'Gpu')) { return }
    $listeners = @(Get-NetTCPConnection -LocalPort 8000 -State Listen -ErrorAction SilentlyContinue)
    if ($listeners.Count) {
        $owners = @($listeners.OwningProcess | Select-Object -Unique)
        $managed = @(Get-ReaderVieNeuProcesses (Get-CimInstance Win32_Process))
        if ($Device -eq 'Auto' -or @($owners | Where-Object { $_ -notin $managed.ProcessId }).Count) {
            throw 'Port 8000 đang được sử dụng. Reader chỉ đổi thiết bị cho VieNeu do launcher quản lý.'
        }
        Write-Host "Đang khởi động lại VieNeu để dùng $Device..."
        Stop-Process -Id $owners
        Wait-Process -Id $owners -Timeout 10 -ErrorAction SilentlyContinue
        if (Get-NetTCPConnection -LocalPort 8000 -State Listen -ErrorAction SilentlyContinue) {
            throw 'VieNeu chưa nhả port 8000 sau khi dừng.'
        }
    }
    Initialize-VCRedist
    $repo = Join-Path $root 'test\VieNeu-TTS'
    if (-not (Test-Path (Join-Path $repo 'pyproject.toml'))) {
        $git = Use-Tool 'git' 'Git.Git'
        Write-Host 'Đang tải VieNeu-TTS...'
        & $git clone --quiet https://github.com/pnnbao97/VieNeu-TTS.git $repo
        # VieNeu 3.8.7 giữ hợp đồng /health, /v1/voices và /v1/audio/speech của Go API.
        if ($LASTEXITCODE -eq 0) { & $git -C $repo checkout --quiet e5013a1cadc2c754e292edc89bc7da0abfb42c96 }
        if ($LASTEXITCODE -ne 0) { throw 'Không tải được VieNeu-TTS.' }
    }
    $python = Join-Path $repo '.venv\Scripts\python.exe'
    # Cài lại khi .venv hỏng (chép/đồng bộ từ máy khác trỏ tới Python không tồn tại),
    # hoặc khi máy có card NVIDIA mà .venv chưa có PyTorch CUDA (VIENEU_BACKEND=onnx để giữ CPU).
    $gpu = $backend -ne 'onnx' -and $runtimeDevice -ne 'cpu' -and [bool]$nvidia
    # vieneu imports from src/ even when site-packages lost files (OneDrive), so import real dependencies too.
    $check = if ($gpu) { 'import vieneu._v3_turbo_engine.modeling_v3_turbo, torch; assert torch.cuda.is_available()' } else { 'import vieneu, numpy, onnxruntime' }
    $healthyVenv = $false
    if (Test-Path $python) {
        Push-Location $repo
        try { & $python -c $check 2>$null; $healthyVenv = $LASTEXITCODE -eq 0 } catch {} finally { Pop-Location }
    }
    if (-not $healthyVenv) {
        $uv = Use-Tool 'uv' 'astral-sh.uv'
        $extra = if ($gpu) { @('--extra', 'cuda') } else { @() }
        # Plain sync trusts dist-info and won't restore files deleted inside installed packages.
        if (Test-Path $python) { $extra += '--reinstall' }
        Write-Host "Đang cài môi trường VieNeu (uv sync $extra), lần đầu có thể mất vài phút..."
        Push-Location $repo
        try { & $uv sync --frozen @extra; if ($LASTEXITCODE -ne 0) { throw 'uv sync thất bại.' } } finally { Pop-Location }
    }
    New-Item -ItemType Directory -Force -Path $work | Out-Null
    # GPU (uv sync --extra cuda): one stream runs at about real time, but 8 run at once,
    # so a chunk is ready roughly 6x sooner than on CPU. VIENEU_BACKEND=onnx forces CPU.
    if (-not $backend) {
        $cuda = & $python -c "import importlib.util as u; print(bool(u.find_spec('torch')) and __import__('torch').cuda.is_available())" 2>$null
        $backend = if ($runtimeDevice -ne 'cpu' -and $cuda -eq 'True') { 'auto' } else { 'onnx' }
    }
    if ($Device -eq 'Gpu' -and -not $healthyVenv) {
        Push-Location $repo
        try {
            & $python -c $check 2>$null
            if ($LASTEXITCODE -ne 0) { throw 'PyTorch không dùng được CUDA. Kiểm tra driver NVIDIA và log cài VieNeu.' }
        } finally { Pop-Location }
    }
    $oldPort = $env:PORT; $oldHost = $env:HOST; $oldBackend = $env:VIENEU_BACKEND
    $oldDevice = $env:VIENEU_DEVICE
    try {
        $env:PORT = '8000'; $env:HOST = '127.0.0.1'; $env:PYTHONUTF8 = '1'
        $env:VIENEU_BACKEND = $backend
        $env:VIENEU_DEVICE = $runtimeDevice
        # CPU serves one stream; more would only share the same cores.
        $env:VIENEU_MAX_STREAMS = if ($backend -eq 'onnx') { '1' } else { '8' }
        # int8 can distort audio on CPUs without VNNI; opt in with VIENEU_PRECISION=int8.
        if (-not $env:VIENEU_PRECISION) { $env:VIENEU_PRECISION = 'fp32' }
        $process = Start-Process -FilePath $python -ArgumentList @('-m', 'apps.openai_speech') -WorkingDirectory $repo -WindowStyle Hidden -PassThru -RedirectStandardOutput (Join-Path $work 'vieneu.stdout.log') -RedirectStandardError (Join-Path $work 'vieneu.stderr.log')
    } finally { $env:PORT = $oldPort; $env:HOST = $oldHost; $env:VIENEU_BACKEND = $oldBackend; $env:VIENEU_DEVICE = $oldDevice }
    # Lần đầu VieNeu tải model từ HuggingFace nên chờ lâu hơn.
    for ($i = 0; $i -lt 600; $i++) {
        Start-Sleep -Seconds 1
        if (Test-VieNeuReady -ExpectedBackend $expectedBackend) { return }
        if ($process.HasExited) { throw 'VieNeu không khởi động được. Xem .reader-deploy/vieneu.stderr.log.' }
    }
    throw 'VieNeu chưa sẵn sàng sau 10 phút. Xem .reader-deploy/vieneu.stderr.log.'
}

# Chẩn đoán: RAM của VieNeu tăng dần sau vài giờ mà chưa rõ vì sao. Mỗi phút ghi RAM và số
# request đã xử lý vào .reader-deploy/vieneu-mem.log; tiến trình ghi tự dừng khi VieNeu tắt.
function Start-VieNeuMemoryLog {
    $pidPath = Join-Path $work 'vieneu-mem.pid'
    if ((Test-Path $pidPath) -and (Get-Process -Id ([int](Get-Content $pidPath)) -ErrorAction SilentlyContinue)) { return }
    $log = Join-Path $work 'vieneu-mem.log'
    $requests = Join-Path $work 'vieneu.stderr.log'
    $loop = @"
while (`$true) {
    `$owner = (Get-NetTCPConnection -LocalPort 8000 -State Listen -ErrorAction SilentlyContinue | Select-Object -First 1).OwningProcess
    `$p = if (`$owner) { Get-Process -Id `$owner -ErrorAction SilentlyContinue }
    if (-not `$p) { break }
    `$done = @(Select-String -LiteralPath '$requests' -Pattern ' done: ' -SimpleMatch -ErrorAction SilentlyContinue).Count
    '{0:yyyy-MM-dd HH:mm}  pid={1}  WS={2}MB  Private={3}MB  requests={4}' -f (Get-Date), `$p.Id, [int](`$p.WorkingSet64 / 1MB), [int](`$p.PrivateMemorySize64 / 1MB), `$done | Add-Content -LiteralPath '$log'
    Start-Sleep -Seconds 60
}
"@
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($loop))
    $logger = Start-Process -FilePath (Get-Process -Id $PID).Path -ArgumentList @('-NoProfile', '-EncodedCommand', $encoded) -WindowStyle Hidden -PassThru
    $logger.Id | Set-Content -LiteralPath $pidPath
}

# Tunnel có tên cố định cho tên miền riêng. Luôn truyền --config riêng để không dính
# ~/.cloudflared/config.yml (có thể đang phục vụ dự án khác). Trả về đường dẫn config để chạy tunnel.
function Initialize-DomainTunnel([string]$Cloudflared, [string]$HostName, [string]$ServiceUrl, [string]$Name) {
    $config = Join-Path $work 'domain-tunnel.yml'
    # cloudflared ghi file này chỉ đọc và không ghi đè, nên phải xoá bằng -Force.
    $credentialsFile = Join-Path $work 'domain-tunnel.json'
    if (-not (Test-Path -LiteralPath $config)) { Set-Content -LiteralPath $config -Value 'no-autoupdate: true' -Encoding ascii }
    if (-not (Test-Path -LiteralPath (Join-Path $HOME '.cloudflared\cert.pem'))) {
        if ($Unattended) { throw 'Cần chạy cloudflared tunnel login trước khi khởi động tự động.' }
        Write-Host 'Chưa đăng nhập Cloudflare: chọn tên miền của bạn trong trình duyệt vừa mở...'
        & $Cloudflared tunnel login | Out-Host
        if ($LASTEXITCODE -ne 0) { throw 'Đăng nhập Cloudflare thất bại.' }
    }
    $listed = & $Cloudflared tunnel --config $config list --name $name --output json
    if ($LASTEXITCODE -ne 0) { throw 'Không đọc được danh sách tunnel Cloudflare.' }
    $tunnel = ($listed -join "`n") | ConvertFrom-Json | Select-Object -First 1
    if (-not $tunnel) {
        if (Test-Path -LiteralPath $credentialsFile) { Remove-Item -LiteralPath $credentialsFile -Force }
        & $Cloudflared tunnel --config $config create --credentials-file $credentialsFile $name | Out-Host
        if ($LASTEXITCODE -ne 0) { throw "Không tạo được tunnel $name." }
        $tunnel = ((& $Cloudflared tunnel --config $config list --name $name --output json) -join "`n") | ConvertFrom-Json | Select-Object -First 1
        if (-not $tunnel) { throw "Không tìm thấy tunnel $name vừa tạo." }
    }
    # Xác nhận tên miền trước khi thay credentials hoặc cấu hình của connector đang chạy.
    $route = (& $Cloudflared tunnel --config $config route dns $tunnel.id $HostName 2>&1 | ForEach-Object { "$_" }) -join "`n"
    if ($LASTEXITCODE -ne 0) { throw "Không trỏ được $HostName vào tunnel '$Name'. Kiểm tra READER_DOMAIN_TUNNEL_NAME: $route" }
    if ($route -notmatch "(^|\s)$([regex]::Escape($HostName))(\s|$)") { throw "$HostName không thuộc tên miền đã đăng nhập Cloudflare: $route" }
    # Máy khác, hoặc tunnel đã bị xoá rồi tạo lại: tải lại credentials của đúng tunnel.
    $saved = if (Test-Path -LiteralPath $credentialsFile) { (Get-Content -LiteralPath $credentialsFile -Raw | ConvertFrom-Json).TunnelID }
    if ($saved -ne $tunnel.id) {
        if (Test-Path -LiteralPath $credentialsFile) { Remove-Item -LiteralPath $credentialsFile -Force }
        & $Cloudflared tunnel --config $config token --cred-file $credentialsFile $tunnel.id | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "Không tải được credentials của tunnel $name." }
    }
    @(
        'no-autoupdate: true'
        "tunnel: $($tunnel.id)"
        "credentials-file: '$($credentialsFile.Replace("'", "''"))'"
        'ingress:'
        "  - hostname: $HostName"
        "    service: $ServiceUrl"
        '  - service: http_status:404'
    ) | Set-Content -LiteralPath $config -Encoding utf8
    return $config
}

function Test-ApiHealth([string]$Url, [hashtable]$Headers, [int]$Timeout = 2) {
    try { return (Invoke-RestMethod -Uri "$Url/api/health" -Headers $Headers -TimeoutSec $Timeout).status -eq 'UP' } catch { return $false }
}

# Cả hai máy dùng cùng token để phiên đăng nhập vẫn hợp lệ khi Cloudflare đổi connector.
function Resolve-ReaderCredentials([string]$Path, [switch]$RequireShared) {
    if ($RequireShared) {
        $token = $env:API_ACCESS_TOKEN
        if ($token -and $env:READER_ACCESS_TOKEN -and $token -cne $env:READER_ACCESS_TOKEN) { throw 'API_ACCESS_TOKEN và READER_ACCESS_TOKEN phải giống nhau khi cùng được cấu hình.' }
        if (-not $token) { $token = $env:READER_ACCESS_TOKEN }
        if ([string]::IsNullOrWhiteSpace($token) -or [string]::IsNullOrWhiteSpace($env:READER_WEB_PASSWORD)) {
            throw '-ZeroTrust cần API_ACCESS_TOKEN (hoặc READER_ACCESS_TOKEN) và READER_WEB_PASSWORD dùng chung giữa các máy, qua biến môi trường hoặc .env.'
        }
        return @{ username = 'reader'; apiToken = $token; password = $env:READER_WEB_PASSWORD }
    }
    if (-not (Test-Path -LiteralPath $Path)) {
        New-Item -ItemType Directory -Force -Path (Split-Path $Path) | Out-Null
        @{ username = 'reader'; password = [Convert]::ToHexString([Security.Cryptography.RandomNumberGenerator]::GetBytes(24)); apiToken = [Convert]::ToHexString([Security.Cryptography.RandomNumberGenerator]::GetBytes(32)) } | ConvertTo-Json | Set-Content -LiteralPath $Path -Encoding utf8
    }
    $saved = Get-Content -LiteralPath $Path -Raw | ConvertFrom-Json
    return @{ username = 'reader'; apiToken = $saved.apiToken; password = $(if ($env:READER_WEB_PASSWORD) { $env:READER_WEB_PASSWORD } else { $saved.password }) }
}

# --- Chuẩn bị chung ---
Update-Path
$envFile = Join-Path $root '.env'
Write-Step 'Kiểm tra cấu hình .env'
if (-not (Test-Path -LiteralPath $envFile) -and (-not $ZeroTrust -or [string]::IsNullOrWhiteSpace($env:MONGODB_URI))) {
    if ($Unattended -or $Desktop) { throw 'Cần cấu hình .env trước khi khởi động tự động.' }
    # Máy mới: tạo .env từ mẫu; chỉ MONGODB_URI là bí mật bắt buộc phải do bạn nhập.
    $example = Join-Path $root '.env.example'
    if (-not (Test-Path -LiteralPath $example)) { throw 'Thiếu cả .env lẫn .env.example.' }
    Write-Host 'Máy mới: tạo .env từ .env.example.'
    $uri = Read-Host 'Dán MONGODB_URI (mongodb+srv://...)'
    if ([string]::IsNullOrWhiteSpace($uri)) { throw 'Cần MONGODB_URI để chạy.' }
    Get-Content -LiteralPath $example | ForEach-Object { if ($_ -match '^MONGODB_URI=') { "MONGODB_URI=$uri" } else { $_ } } | Set-Content -LiteralPath $envFile -Encoding utf8
}
$envLines = if (Test-Path -LiteralPath $envFile) { Get-Content -LiteralPath $envFile }
foreach ($line in $envLines) {
    if ($line -match '^\s*([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*?)\s*$') {
        if (-not $ZeroTrust -or [string]::IsNullOrWhiteSpace([Environment]::GetEnvironmentVariable($Matches[1]))) {
            Set-Item -Path "Env:$($Matches[1])" -Value $Matches[2].Trim('"').Trim("'")
        }
    }
}
if ([string]::IsNullOrWhiteSpace($env:MONGODB_URI)) { throw 'Thiếu MONGODB_URI trong .env.' }
if (-not $PSBoundParameters.ContainsKey('LocalVoiceDevice') -and $env:READER_LOCAL_VOICE_DEVICE) {
    if ($env:READER_LOCAL_VOICE_DEVICE -notin 'Auto', 'Cpu', 'Gpu') { throw 'READER_LOCAL_VOICE_DEVICE phải là Auto, Cpu hoặc Gpu.' }
    $LocalVoiceDevice = $env:READER_LOCAL_VOICE_DEVICE
}
if ($Tailscale -and -not $SelfHost) { throw '-Tailscale phải đi cùng -SelfHost.' }
if ($Domain -and (-not $SelfHost -or $Tailscale)) { throw '-Domain phải đi cùng -SelfHost và không dùng chung với -Tailscale.' }
if ($Domain -or $ZeroTrust) {
    $askDomain = [string]::IsNullOrWhiteSpace($env:READER_DOMAIN)
    if ($askDomain -and $Unattended) { throw 'Cần cấu hình READER_DOMAIN trước khi khởi động tự động.' }
    if ($askDomain) { $env:READER_DOMAIN = Read-Host 'Địa chỉ web trên tên miền Cloudflare của bạn (ví dụ reader.tenmien.com)' }
    $env:READER_DOMAIN = $env:READER_DOMAIN.Trim().ToLowerInvariant()
    if ($env:READER_DOMAIN -notmatch '^([a-z0-9]([a-z0-9-]*[a-z0-9])?\.)+[a-z]{2,}$') { throw "READER_DOMAIN không hợp lệ: '$($env:READER_DOMAIN)'. Chỉ ghi tên, không có https:// hay dấu /." }
    if ($askDomain -and (Test-Path -LiteralPath $envFile)) { Add-Content -LiteralPath $envFile -Value "`nREADER_DOMAIN=$($env:READER_DOMAIN)" -Encoding utf8 }
}
$sharedToken = if ($env:API_ACCESS_TOKEN) { $env:API_ACCESS_TOKEN } else { $env:READER_ACCESS_TOKEN }
$credentials = Resolve-ReaderCredentials (Join-Path $work 'credentials.json') -RequireShared:$ZeroTrust
$env:READER_ACCESS_TOKEN = $credentials.apiToken
$env:API_ACCESS_TOKEN = $credentials.apiToken
$env:READER_WEB_PASSWORD = $credentials.password
New-Item -ItemType Directory -Force -Path $work | Out-Null

$localVoices = @(
    @{ Id = 'vieneu-thien-tam-duc'; Label = 'Thiền Tâm Đức · VieNeu' }
    @{ Id = 'vieneu-hai-dang'; Label = 'Hải Đăng · VieNeu' }
    @{ Id = 'vieneu-thien-minh'; Label = 'Thiện Minh · VieNeu' }
    @{ Id = 'vieneu-thanh-binh'; Label = 'Thanh Bình · VieNeu' }
    @{ Id = 'vieneu-thai-son'; Label = 'Thái Sơn · VieNeu' }
    @{ Id = 'vieneu-ngoc-linh'; Label = 'Ngọc Linh · VieNeu' }
    @{ Id = 'vieneu-thuc-doan'; Label = 'Thục Đoan · VieNeu' }
    @{ Id = 'local-duyoryx-sieutram'; Label = 'Duy Siêu Trầm · Piper' }
    @{ Id = 'local-ngocngan-kechuyen'; Label = 'Ngọc Ngạn · Piper' }
)
$defaultLocalVoices = @($localVoices | Where-Object { $_.Id -like 'vieneu-*' -and $env:VIENEU_ENABLED -ne 'false' } | ForEach-Object { $_.Id })
$selectedLocalVoices = $defaultLocalVoices
if (-not $Unattended -and [Environment]::UserInteractive) {
    if ([Console]::IsInputRedirected) {
        Write-Host 'Đầu vào terminal đang chuyển hướng. Dùng lựa chọn giọng local mặc định.'
    } else {
        try {
            $voiceOptions = Show-ReaderLocalVoiceMenu $localVoices $defaultLocalVoices $LocalVoiceDevice
            $selectedLocalVoices = $voiceOptions.VoiceIds
            $LocalVoiceDevice = $voiceOptions.Device
        } catch {
            Write-Warning "Không đọc được phím trong terminal. Dùng mặc định: $($_.Exception.Message)"
        }
    }
}
$env:PIPER_ENABLED = if ($selectedLocalVoices -like 'local-*') { 'true' } else { 'false' }
$env:VIENEU_ENABLED = if ($selectedLocalVoices -like 'vieneu-*') { 'true' } else { 'false' }
if ($env:VIENEU_ENABLED -eq 'false') { $env:VIENEU_API_URL = $null }

Write-Step 'Kiểm tra/cài Go'
$go = Use-Tool 'go' 'GoLang.Go'
Write-Step $(if ($env:PIPER_ENABLED -eq 'true') { 'Chuẩn bị giọng Piper đã chọn' } else { 'Bỏ qua Piper' })
Initialize-Piper $selectedLocalVoices
Write-Step $(if ($env:VIENEU_ENABLED -eq 'true') { "Chuẩn bị giọng VieNeu ($LocalVoiceDevice)" } else { 'Bỏ qua VieNeu' })
try { Start-VieNeu -Device $LocalVoiceDevice } catch {
    Remove-Item Env:VIENEU_API_URL -ErrorAction SilentlyContinue
    Write-Warning "Chạy tiếp không có giọng VieNeu: $($_.Exception.Message)"
}
if ($env:VIENEU_API_URL) {
    try { Start-VieNeuMemoryLog } catch { Write-Warning "Không ghi được RAM VieNeu: $($_.Exception.Message)" }
} else {
    $selectedLocalVoices = @($selectedLocalVoices | Where-Object { $_ -notlike 'vieneu-*' })
}
$env:READER_LOCAL_VOICE_IDS = if ($selectedLocalVoices.Count) { $selectedLocalVoices -join ',' } else { 'none' }

$env:NEXT_PUBLIC_API_BASE_URL = '/api'

if (-not ($Tunnel -or $Publish -or $SelfHost)) {
    # --- Dev: Go API + Next.js, mỗi cái một cửa sổ (kế thừa biến môi trường ở trên) ---
    $listener = Get-NetTCPConnection -LocalPort 8081 -State Listen -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($listener) {
        $owner = Get-Process -Id $listener.OwningProcess -ErrorAction SilentlyContinue
        throw "Cổng 8081 đang được dùng bởi PID $($listener.OwningProcess) ($(if ($owner) { $owner.ProcessName } else { 'unknown' })). Đóng process đó rồi chạy lại."
    }
    Write-Step 'Cài web và khởi động API + web'
    $npm = Use-Tool 'npm.cmd' 'OpenJS.NodeJS.LTS'
    $webPath = Join-Path $root 'web'
    if (-not (Test-Path (Join-Path $webPath 'node_modules'))) {
        Push-Location $webPath
        try { & $npm install; if ($LASTEXITCODE -ne 0) { throw 'Không cài được dependency cho web.' } } finally { Pop-Location }
    }
    $env:API_INTERNAL_URL = 'http://127.0.0.1:8081/api'
    Remove-Item Env:NEXT_PUBLIC_AUDIO_BASE_URL -ErrorAction SilentlyContinue
    $env:AUTO_MIGRATE = 'true'
    $env:PORT = '8081'
    $apiPath = Join-Path $root 'go-api'
    $apiCommand = "Set-Location -LiteralPath '$($apiPath.Replace("'", "''"))'; & '$($go.Replace("'", "''"))' run ./cmd/local"
    Start-Process pwsh -WorkingDirectory $apiPath -ArgumentList @('-NoExit', '-NoProfile', '-Command', $apiCommand)
    $env:PORT = '3000'
    $webCommand = "Set-Location -LiteralPath '$($webPath.Replace("'", "''"))'; & '$($npm.Replace("'", "''"))' run dev"
    Start-Process pwsh -WorkingDirectory $webPath -ArgumentList @('-NoExit', '-NoProfile', '-Command', $webCommand)
    Write-Host 'Go API: http://localhost:8081/api/health'
    Write-Host 'Web: http://localhost:3000/library'
    @('Website: http://localhost:3000/library', 'Username: reader', "Password: $($env:READER_WEB_PASSWORD)") | Set-Content -LiteralPath (Join-Path $work 'login.txt') -Encoding utf8
    Write-Host "Tài khoản web nằm trong: $(Join-Path $work 'login.txt')"
    Stop-Step
    return
}

# --- Tunnel/Publish: API riêng có token + Cloudflare Quick Tunnel (+ Vercel) ---
$statePath = Join-Path $work 'state.json'
if (-not $PSBoundParameters.ContainsKey('Port') -and (Test-Path -LiteralPath $statePath)) {
    $savedPort = (Get-Content -LiteralPath $statePath -Raw | ConvertFrom-Json).port
    if ($savedPort -ge 1 -and $savedPort -le 65535) { $Port = [int]$savedPort }
}
if ($ZeroTrust -and -not $PSBoundParameters.ContainsKey('Port') -and (Test-Path -LiteralPath (Join-Path $work 'web-state.json'))) {
    $savedPort = (Get-Content -LiteralPath (Join-Path $work 'web-state.json') -Raw | ConvertFrom-Json).apiPort
    if ($savedPort -ge 1 -and $savedPort -le 65535) { $Port = [int]$savedPort }
}
if (-not ($ZeroTrust -or $Unattended -or $Desktop)) { @('Website: https://web-reader-six.vercel.app', 'Username: reader', "Password: $($env:READER_WEB_PASSWORD)") | Set-Content -LiteralPath (Join-Path $work 'login.txt') -Encoding utf8 }
if ($Desktop) {
    # Dùng lại API Reader đang chạy của chế độ tunnel hoặc self-host, kể cả khi cổng hoặc token khác mặc định.
    $webStateFile = Join-Path $work 'web-state.json'
    $ports = @($Port, $(if (Test-Path -LiteralPath $webStateFile) { (Get-Content -LiteralPath $webStateFile -Raw | ConvertFrom-Json).apiPort }))
    $running = foreach ($candidate in ($ports | Where-Object { $_ } | Select-Object -Unique)) {
        if (-not (Get-NetTCPConnection -LocalPort $candidate -State Listen -ErrorAction SilentlyContinue)) { continue }
        foreach ($token in @($credentials.apiToken, $sharedToken) | Where-Object { $_ }) {
            if (Test-ApiHealth "http://127.0.0.1:$candidate" @{ 'X-Reader-Token' = $token }) { @{ Port = $candidate; Token = $token } }
        }
    }
    if ($running) { $Port = @($running)[0].Port; $credentials.apiToken = @($running)[0].Token }
    $env:READER_ACCESS_TOKEN = $credentials.apiToken
    $env:API_ACCESS_TOKEN = $credentials.apiToken
}
$env:PORT = [string]$Port
$localApiUrl = "http://127.0.0.1:$Port"
$headers = @{ 'X-Reader-Token' = $credentials.apiToken }
$apiHealth = try { Invoke-RestMethod "$localApiUrl/api/health" -Headers $headers -TimeoutSec 2 } catch { $null }
$healthy = $apiHealth.status -eq 'UP'
$reloadForVoice = ($LocalVoiceDevice -ne 'Auto' -and $env:VIENEU_API_URL) -or $apiHealth.localVoiceSelection -cne $env:READER_LOCAL_VOICE_IDS
if (($Restart -or $reloadForVoice) -and $healthy) {
    $pidPath = Join-Path $work 'api.pid'
    if (-not (Test-Path -LiteralPath $pidPath)) { throw 'Không tìm thấy PID của API do script quản lý.' }
    $managedPid = [int](Get-Content -LiteralPath $pidPath)
    $managed = Get-CimInstance Win32_Process -Filter "ProcessId=$managedPid"
    $expected = Join-Path $work "reader-home-api-$Port.exe"
    if (-not $managed -or $managed.ExecutablePath -ne $expected) { throw 'API không thuộc script này; không tự dừng process khác.' }
    Stop-Process -Id $managedPid
    Wait-Process -Id $managedPid -Timeout 10 -ErrorAction SilentlyContinue
    $healthy = $false
}
Write-Step 'Build và chạy API'
if (-not $healthy) {
    if (Get-NetTCPConnection -LocalPort $Port -State Listen -ErrorAction SilentlyContinue) { throw "Port $Port đã được dùng bởi process khác. Không tự dừng process." }
    $binary = Join-Path $work "reader-home-api-$Port.exe"
    Push-Location (Join-Path $root 'go-api')
    try { & $go build -o $binary ./cmd/local; if ($LASTEXITCODE -ne 0) { throw 'Build Go API thất bại.' } } finally { Pop-Location }
    $api = Start-Process -FilePath $binary -WorkingDirectory (Join-Path $root 'go-api') -WindowStyle Hidden -PassThru -RedirectStandardOutput (Join-Path $work 'api.stdout.log') -RedirectStandardError (Join-Path $work 'api.stderr.log')
    $api.Id | Set-Content -LiteralPath (Join-Path $work 'api.pid')
    for ($i = 0; $i -lt 30 -and -not $healthy; $i++) {
        Start-Sleep -Seconds 1
        $healthy = Test-ApiHealth $localApiUrl $headers
        if (-not $healthy -and $api.HasExited) { throw 'API không khởi động được. Xem .reader-deploy/api.stderr.log.' }
    }
    if (-not $healthy) { throw 'API chưa sẵn sàng. Xem .reader-deploy/api.stderr.log.' }
}

if ($SelfHost) {
    # --- Web chạy trên máy này: Next.js (mật khẩu như bản Vercel) chuyển /api sang Go API qua localhost,
    # nên chỉ web ra Internet và không tốn quota Vercel. Tunnel giữ nguyên địa chỉ khi build lại web.
    $webPort = 3100
    $webUrl = "http://127.0.0.1:$webPort"
    $webStatePath = Join-Path $work 'web-state.json'
    $webState = if (Test-Path -LiteralPath $webStatePath) { Get-Content -LiteralPath $webStatePath -Raw | ConvertFrom-Json }
    $node = Use-Tool 'node' 'OpenJS.NodeJS.LTS'
    $npm = Use-Tool 'npm.cmd' 'OpenJS.NodeJS.LTS'
    $webPath = Join-Path $root 'web'
    Remove-Item Env:NEXT_PUBLIC_AUDIO_BASE_URL -ErrorAction SilentlyContinue
    $env:API_INTERNAL_URL = "$localApiUrl/api"
    $domainUrl = if ($Domain -or $ZeroTrust) { "https://$($env:READER_DOMAIN)" }
    if ($Domain -and -not $PSBoundParameters.ContainsKey('DomainTunnelName')) {
        $configuredName = ([string]$env:READER_DOMAIN_TUNNEL_NAME).Trim()
        if (-not $configuredName -and $webState.tunnelUrl -eq $domainUrl) { $configuredName = $webState.domainTunnelName }
        if ($configuredName) {
            if ($configuredName -notmatch '^[a-zA-Z0-9][a-zA-Z0-9_-]*$') { throw 'READER_DOMAIN_TUNNEL_NAME không hợp lệ.' }
            $DomainTunnelName = $configuredName
        }
    }
    $savedTunnel = if ($webState.tunnelPid) {
        Get-CimInstance Win32_Process -Filter "ProcessId=$($webState.tunnelPid)" | Where-Object {
            $_.Name -eq 'cloudflared.exe' -and $_.CommandLine -and ($_.CommandLine.Contains('reader-quick-tunnel-config.yml') -or $_.CommandLine.Contains((Join-Path $work 'domain-tunnel.yml')))
        } | ForEach-Object { Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue }
    }
    # Desktop không đụng tới tunnel đang mở của chế độ khác.
    $sameMode = if ($ZeroTrust) { $false } elseif ($Desktop) { $true } elseif ($Domain) {
        $savedName = if ($webState.domainTunnelName) { $webState.domainTunnelName } else { 'novel-reader' }
        $webState.tunnelUrl -eq $domainUrl -and $savedName -eq $DomainTunnelName
    } else { -not $Tailscale -and $webState.tunnelUrl -like '*.trycloudflare.com' }
    $domainConfig = $null
    if ($savedTunnel -and -not $sameMode) {
        if ($Domain) {
            $cloudflared = Use-Tool 'cloudflared' 'Cloudflare.cloudflared'
            $domainConfig = Initialize-DomainTunnel $cloudflared $env:READER_DOMAIN $webUrl $DomainTunnelName
        }
        Stop-Process -Id $savedTunnel.Id
        $savedTunnel = $null
    }
    $old = if ($webState.webPid) { Get-CimInstance Win32_Process -Filter "ProcessId=$($webState.webPid)" }
    $managedWeb = $old.Name -eq 'node.exe' -and $old.CommandLine -like '*node_modules/next/dist/bin/next start -p 3100 -H 127.0.0.1*'
    $ready = $false
    if (($Unattended -or $Desktop) -and -not $Restart -and $managedWeb -and $webState.apiPort -eq $Port) {
        $listener = Get-NetTCPConnection -LocalPort $webPort -State Listen -ErrorAction SilentlyContinue | Where-Object OwningProcess -eq $old.ProcessId
        if ($listener) {
            try { $ready = (Invoke-WebRequest "$webUrl/login" -TimeoutSec 5).StatusCode -eq 200 } catch {}
        }
    }
    if ($ready) {
        Write-Step 'Dùng bản web đã build'
        Write-Step 'Web đang chạy'
        $webPid = $old.ProcessId
    } else {
        if ($managedWeb) { Stop-Process -Id $old.ProcessId; Wait-Process -Id $old.ProcessId -Timeout 10 -ErrorAction SilentlyContinue }
        if (Get-NetTCPConnection -LocalPort $webPort -State Listen -ErrorAction SilentlyContinue) { throw "Port $webPort đã được dùng bởi process khác. Không tự dừng process." }
        Write-Step 'Cài và build web (lần đầu có thể vài phút)'
        Push-Location $webPath
        try {
            if (-not (Test-Path 'node_modules')) { & $npm install; if ($LASTEXITCODE -ne 0) { throw 'Không cài được dependency cho web.' } }
            # Desktop mở hằng ngày nên chỉ build lại khi mã nguồn web mới hơn bản build.
            $build = Get-Item '.next/BUILD_ID' -ErrorAction SilentlyContinue
            $changed = Get-ChildItem 'src', 'public', 'package-lock.json', 'next.config.ts' -Recurse | Where-Object { $build -and $_.LastWriteTime -gt $build.LastWriteTime } | Select-Object -First 1
            if (-not $Desktop -or -not $build -or $changed) {
                & $npm run build; if ($LASTEXITCODE -ne 0) { throw 'Build web thất bại.' }
            }
        } finally { Pop-Location }
        # node trực tiếp (không qua npm) để PID lưu lại đúng là process web, dừng được ở lần sau.
        Write-Step 'Chạy web'
        $web = Start-Process -FilePath $node -ArgumentList @('node_modules/next/dist/bin/next', 'start', '-p', $webPort, '-H', '127.0.0.1') -WorkingDirectory $webPath -WindowStyle Hidden -PassThru -RedirectStandardOutput (Join-Path $work 'web.stdout.log') -RedirectStandardError (Join-Path $work 'web.stderr.log')
        $webPid = $web.Id
        # Lưu PID ngay: nếu bước tunnel lỗi, lần chạy sau vẫn dừng được web này.
        @{
            tunnelUrl = $(if ($savedTunnel) { $webState.tunnelUrl })
            tunnelPid = $savedTunnel.Id
            domainTunnelName = $(if ($savedTunnel) { $webState.domainTunnelName })
            webPid = $webPid
            apiPort = $Port
        } | ConvertTo-Json | Set-Content -LiteralPath $webStatePath -Encoding utf8
        for ($i = 0; $i -lt 60 -and -not $ready; $i++) {
            Start-Sleep -Seconds 1
            # Trang thư viện chuyển sang trang đăng nhập khi chưa có phiên.
            try { $ready = (Invoke-WebRequest "$webUrl/library" -TimeoutSec 5 -SkipHttpErrorCheck).StatusCode -in 200, 401 } catch {}
            if (-not $ready -and $web.HasExited) { throw 'Web không khởi động được. Xem .reader-deploy/web.stderr.log.' }
        }
    }
    if (-not $ready) { throw 'Web chưa sẵn sàng. Xem .reader-deploy/web.stderr.log.' }
    if ($Desktop) {
        # reader-desktop.ps1 chạy cùng process nên đọc được hai biến này; phiên đăng nhập không nằm trên dòng lệnh.
        $env:READER_DESKTOP_WEB_ORIGIN = $webUrl
        $login = Invoke-WebRequest "$webUrl/login/session" -Method Post -Headers @{ Origin = $webUrl } -Body @{ username = 'reader'; password = $env:READER_WEB_PASSWORD } -MaximumRedirection 0 -SkipHttpErrorCheck -ErrorAction SilentlyContinue
        $env:READER_DESKTOP_SESSION = [regex]::Match([string]$login.Headers['Set-Cookie'], 'gac-sach-session=([^;\s]+)').Groups[1].Value
        Stop-Step
        return
    }
    if ($ZeroTrust) {
        @{ mode = 'ZeroTrust'; apiPort = $Port; webPid = $webPid; publicUrl = $domainUrl; tunnelUrl = $null; tunnelPid = $null } | ConvertTo-Json | Set-Content -LiteralPath $webStatePath -Encoding utf8
        Write-Host "Reader: $domainUrl/library"
        Write-Host "Origin cho connector Zero Trust: $webUrl"
        Stop-Step
        return
    }
    $webTunnelUrl = $null
    $alive = $false
    if ($savedTunnel) {
        # Cloudflare expires quick tunnels while cloudflared keeps running, so probe the public URL too.
        try { $alive = (Invoke-WebRequest -UseBasicParsing -Uri "$($webState.tunnelUrl)/library" -TimeoutSec 15 -SkipHttpErrorCheck).StatusCode -in 200, 401 } catch { }
        if (-not $alive) { Stop-Process -Id $webState.tunnelPid -ErrorAction SilentlyContinue }
    }
    Write-Step $(if ($Tailscale) { 'Bật Tailscale Funnel' } elseif ($Domain) { "Mở tunnel cho $($env:READER_DOMAIN)" } else { 'Mở Cloudflare tunnel' })
    if ($Tailscale) {
        # Funnel do tailscaled giữ (không có process con để quản lý), nên không lưu PID.
        $tailscaleExe = Use-Tool 'tailscale' 'Tailscale.Tailscale'
        $funnelLog = Join-Path $work 'tailscale-funnel.log'
        $self = (& $tailscaleExe status --json | ConvertFrom-Json)
        if ($self.BackendState -ne 'Running') {
            # Máy mới: `tailscale up` in link đăng nhập; mở link bằng trình duyệt rồi chờ tới 5 phút.
            Write-Host 'Tailscale chưa đăng nhập: đang mở trình duyệt, hãy đăng nhập tài khoản Tailscale...'
            $upProcess = Start-Process -FilePath $tailscaleExe -ArgumentList @('up') -WindowStyle Hidden -PassThru -RedirectStandardOutput "$funnelLog.up" -RedirectStandardError "$funnelLog.up.err"
            $opened = $false
            for ($i = 0; $i -lt 150 -and $self.BackendState -ne 'Running'; $i++) {
                Start-Sleep -Seconds 2
                Write-Progress -Activity 'Tailscale' -Status 'Chờ đăng nhập trong trình duyệt' -SecondsRemaining (2 * (149 - $i))
                if (-not $opened) {
                    $link = [regex]::Match([string](Get-Content "$funnelLog.up", "$funnelLog.up.err" -Raw -ErrorAction SilentlyContinue), 'https://login\.tailscale\.com/\S+')
                    if ($link.Success) { Start-Process $link.Value; $opened = $true }
                }
                $self = (& $tailscaleExe status --json | ConvertFrom-Json)
            }
            Write-Progress -Activity 'Tailscale' -Completed
            if ($self.BackendState -ne 'Running') { Stop-Process -Id $upProcess.Id -ErrorAction SilentlyContinue; throw "Chưa đăng nhập được Tailscale (trạng thái: $($self.BackendState)). Chạy lại sau khi đăng nhập." }
        }
        # Lần đầu Funnel có thể chờ bạn bật trong trang quản trị tailnet; quá 30 giây thì dừng và in hướng dẫn.
        $funnel = Start-Process -FilePath $tailscaleExe -ArgumentList @('funnel', '--bg', $webPort) -WindowStyle Hidden -PassThru -RedirectStandardOutput $funnelLog -RedirectStandardError "$funnelLog.err"
        if (-not $funnel.WaitForExit(30000)) { Stop-Process -Id $funnel.Id -ErrorAction SilentlyContinue; throw "Tailscale Funnel chưa bật: $((Get-Content $funnelLog, "$funnelLog.err" -Raw -ErrorAction SilentlyContinue) -join ' ')" }
        if ($funnel.ExitCode -ne 0) { throw "tailscale funnel lỗi: $((Get-Content $funnelLog, "$funnelLog.err" -Raw -ErrorAction SilentlyContinue) -join ' ')" }
        $webTunnelUrl = 'https://' + $self.Self.DNSName.TrimEnd('.')
        $webTunnelPid = $null
        # Chứng chỉ HTTPS lần đầu có thể mất vài chục giây.
        $up = $false
        for ($i = 0; $i -lt 20 -and -not $up; $i++) {
            try { $up = (Invoke-WebRequest -UseBasicParsing -Uri "$webTunnelUrl/library" -TimeoutSec 10).StatusCode -eq 200 } catch { Start-Sleep -Seconds 3 }
        }
        if (-not $up) { Write-Warning "Chưa truy cập được $webTunnelUrl (có thể đang cấp chứng chỉ HTTPS). Thử lại sau ít phút." }
    } elseif ($alive) {
        $webTunnelUrl = $webState.tunnelUrl
        $webTunnelPid = $webState.tunnelPid
    } elseif ($Domain) {
        $cloudflared = Use-Tool 'cloudflared' 'Cloudflare.cloudflared'
        if (-not $domainConfig) { $domainConfig = Initialize-DomainTunnel $cloudflared $env:READER_DOMAIN $webUrl $DomainTunnelName }
        $log = Join-Path $work 'domain-tunnel.log'
        $tunnelProcess = Start-Process -FilePath $cloudflared -ArgumentList @('tunnel', '--config', "`"$domainConfig`"", 'run') -WindowStyle Hidden -PassThru -RedirectStandardError $log -RedirectStandardOutput "$log.stdout"
        $webTunnelUrl = $domainUrl
        $webTunnelPid = $tunnelProcess.Id
        $connected = $false
        for ($i = 0; $i -lt 45 -and -not $connected; $i++) {
            Start-Sleep -Seconds 1
            $connected = [string](Get-Content -LiteralPath $log -Raw -ErrorAction SilentlyContinue) -match 'Registered tunnel connection'
            if (-not $connected -and $tunnelProcess.HasExited) { throw "Tunnel không khởi động được. Xem $log" }
        }
        if (-not $connected) { Stop-Process -Id $tunnelProcess.Id -ErrorAction SilentlyContinue; throw "Tunnel không kết nối được Cloudflare. Xem $log" }
        $up = $false
        for ($i = 0; $i -lt 10 -and -not $up; $i++) {
            try { $up = (Invoke-WebRequest -UseBasicParsing -Uri "$webTunnelUrl/library" -TimeoutSec 10 -SkipHttpErrorCheck).StatusCode -in 200, 401 } catch { }
            if (-not $up) { Start-Sleep -Seconds 3 }
        }
        if (-not $up) { Write-Warning "Chưa truy cập được $webTunnelUrl (DNS mới có thể cần vài phút). Thử lại sau." }
    } else {
        $cloudflared = Use-Tool 'cloudflared' 'Cloudflare.cloudflared'
        $log = Join-Path $work "web-tunnel-$([DateTimeOffset]::UtcNow.ToUnixTimeSeconds()).log"
        $quickTunnelConfig = Join-Path ([IO.Path]::GetTempPath()) 'reader-quick-tunnel-config.yml'
        Set-Content -LiteralPath $quickTunnelConfig -Value 'no-autoupdate: true' -Encoding ascii
        $tunnelProcess = Start-Process -FilePath $cloudflared -ArgumentList @('tunnel', '--config', $quickTunnelConfig, '--url', $webUrl) -WindowStyle Hidden -PassThru -RedirectStandardError $log -RedirectStandardOutput "$log.stdout"
        for ($i = 0; $i -lt 45 -and -not $webTunnelUrl; $i++) {
            Start-Sleep -Seconds 1
            # Not -match/$Matches: a failed or empty read keeps $Matches from the .env loop above.
            $found = [regex]::Match([string](Get-Content -LiteralPath $log -Raw -ErrorAction SilentlyContinue), 'https://[a-z0-9-]+\.trycloudflare\.com')
            if ($found.Success) { $webTunnelUrl = $found.Value }
            elseif ($tunnelProcess.HasExited) { throw "Tunnel không khởi động được. Xem $log" }
        }
        if (-not $webTunnelUrl) { throw "Không nhận được URL tunnel. Xem $log" }
        $webTunnelPid = $tunnelProcess.Id
    }
    @{
        tunnelUrl = $webTunnelUrl
        tunnelPid = $webTunnelPid
        domainTunnelName = $(if ($Domain) { $DomainTunnelName })
        webPid = $webPid
        apiPort = $Port
    } | ConvertTo-Json | Set-Content -LiteralPath $webStatePath -Encoding utf8
    if ($Unattended) {
        Write-Host "Reader: $webTunnelUrl/library"
    } else {
        @("Website: $webTunnelUrl/library", 'Username: reader', "Password: $($env:READER_WEB_PASSWORD)") | Set-Content -LiteralPath (Join-Path $work 'login.txt') -Encoding utf8
        # Nối thêm vào lịch sử, chỉ khi URL khác dòng cuối (tunnel cũ được tái dùng thì không lặp).
        $historyPath = Join-Path $work 'tunnel-history.txt'
        $lastLine = if (Test-Path -LiteralPath $historyPath) { Get-Content -LiteralPath $historyPath -Tail 1 } else { '' }
        if ($lastLine -notlike "*$webTunnelUrl*") { Add-Content -LiteralPath $historyPath -Value "$((Get-Date).ToString('yyyy-MM-dd HH:mm:ss'))  $webTunnelUrl/library" -Encoding utf8 }
        Write-Host "Web (chạy trên máy này, đăng nhập theo .reader-deploy\login.txt): $webTunnelUrl/library"
        # Mở trang đọc bằng Edge ở chế độ app (cửa sổ gọn, không thanh địa chỉ/tab).
        $edge = @("${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe", "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe") | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
        if ($edge) { Start-Process -FilePath $edge -ArgumentList "--app=$webTunnelUrl/library" }
        else { Write-Host 'Không thấy Microsoft Edge; mở link trên bằng trình duyệt khác.' }
    }
    Stop-Step
    return
}

$tunnelUrl = $null
$previous = $null
if (Test-Path -LiteralPath $statePath) {
    $previous = Get-Content -LiteralPath $statePath -Raw | ConvertFrom-Json
    $process = Get-Process -Id $previous.tunnelPid -ErrorAction SilentlyContinue
    if ($previous.port -eq $Port -and $process -and $process.ProcessName -eq 'cloudflared' -and (Test-ApiHealth $previous.tunnelUrl $headers 10)) {
        $tunnelUrl = $previous.tunnelUrl
    }
}
Write-Step 'Mở Cloudflare tunnel cho API'
if (-not $tunnelUrl) {
    $cloudflared = Use-Tool 'cloudflared' 'Cloudflare.cloudflared'
    $log = Join-Path $work "tunnel-$([DateTimeOffset]::UtcNow.ToUnixTimeSeconds()).log"
    # A user's named-tunnel config may contain a catch-all 404 ingress. Isolate
    # this account-less Quick Tunnel so its hostname forwards to the local API.
    # Kept outside OneDrive: a cloud-only placeholder makes cloudflared time out reading it.
    $quickTunnelConfig = Join-Path ([IO.Path]::GetTempPath()) 'reader-quick-tunnel-config.yml'
    Set-Content -LiteralPath $quickTunnelConfig -Value 'no-autoupdate: true' -Encoding ascii
    $tunnelProcess = Start-Process -FilePath $cloudflared -ArgumentList @('tunnel', '--config', $quickTunnelConfig, '--url', $localApiUrl) -WindowStyle Hidden -PassThru -RedirectStandardError $log -RedirectStandardOutput "$log.stdout"
    for ($i = 0; $i -lt 45; $i++) {
        Start-Sleep -Seconds 1
        if ((Test-Path -LiteralPath $log) -and (Get-Content -LiteralPath $log -Raw) -match 'https://[a-z0-9-]+\.trycloudflare\.com') { $tunnelUrl = $Matches[0]; break }
        if ($tunnelProcess.HasExited) { throw "Tunnel không khởi động được. Xem $log" }
    }
    if (-not $tunnelUrl) { throw "Không nhận được URL tunnel. Xem $log" }
    @{ tunnelUrl = $tunnelUrl; tunnelPid = $tunnelProcess.Id; port = $Port } | ConvertTo-Json | Set-Content -LiteralPath $statePath -Encoding utf8
}
Write-Host "API tunnel: $tunnelUrl (được bảo vệ bằng token)"
Write-Host "Tài khoản web nằm trong: $(Join-Path $work 'login.txt')"
if ($Publish) {
    Write-Step 'Deploy web lên Vercel (cài CLI/đăng nhập lần đầu)'
    $npm = Use-Tool 'npm.cmd' 'OpenJS.NodeJS.LTS'
    if (-not (Get-Command vercel -ErrorAction SilentlyContinue)) {
        & $npm install -g vercel; if ($LASTEXITCODE -ne 0) { throw 'Không cài được Vercel CLI.' }
        Update-Path
    }
    $webPath = Join-Path $root 'web'
    Push-Location $webPath
    try {
        vercel whoami 2>$null | Out-Null
        if ($LASTEXITCODE -ne 0) { vercel login; if ($LASTEXITCODE -ne 0) { throw 'Chưa đăng nhập được Vercel.' } }
        if (-not (Test-Path (Join-Path $webPath '.vercel\project.json'))) {
            vercel link --yes --project web-reader; if ($LASTEXITCODE -ne 0) { throw 'Không link được project Vercel web-reader.' }
        }
        # Audio tải thẳng từ tunnel bằng link có chữ ký, không đi qua proxy Vercel (tốn băng thông/function).
        $variables = @{ NEXT_PUBLIC_API_BASE_URL = '/api'; NEXT_PUBLIC_AUDIO_BASE_URL = "$tunnelUrl/api"; API_INTERNAL_URL = "$tunnelUrl/api"; API_ACCESS_TOKEN = $credentials.apiToken; READER_WEB_PASSWORD = $env:READER_WEB_PASSWORD }
        foreach ($name in @('NEXT_PUBLIC_SUPABASE_URL', 'NEXT_PUBLIC_SUPABASE_ANON_KEY')) {
            $value = [Environment]::GetEnvironmentVariable($name)
            if ($value) { $variables[$name] = $value }
        }
        # Entry đổi giữa các bản CLI (dist/index.js → dist/vc.js ở v68), nên đọc từ "bin" trong package.json.
        $cliDir = Join-Path (Split-Path (Get-Command vercel).Source) 'node_modules/vercel'
        $cli = Join-Path $cliDir (Get-Content -LiteralPath (Join-Path $cliDir 'package.json') -Raw | ConvertFrom-Json).bin.vercel
        if (-not (Test-Path -LiteralPath $cli)) { throw "Không tìm thấy Vercel CLI tại $cli. Cài lại: npm install -g vercel" }
        foreach ($name in $variables.Keys) {
            # Write stdin without PowerShell's trailing newline; never put secrets in argv.
            $info = [Diagnostics.ProcessStartInfo]::new()
            $info.FileName = (Get-Command node).Source
            foreach ($argument in @($cli, 'env', 'add', $name, '--environment', 'production', '--force', '--yes')) { $info.ArgumentList.Add($argument) }
            if ($name -in @('API_ACCESS_TOKEN', 'READER_WEB_PASSWORD')) { $info.ArgumentList.Add('--sensitive') }
            $info.UseShellExecute = $false
            $info.CreateNoWindow = $true
            $info.RedirectStandardInput = $true
            $info.WorkingDirectory = $webPath
            $process = [Diagnostics.Process]::Start($info)
            $process.StandardInput.Write([string]$variables[$name])
            $process.StandardInput.Close()
            $process.WaitForExit()
            if ($process.ExitCode -ne 0) { throw "Không cập nhật được biến $name trên Vercel." }
        }
        vercel deploy --prod --yes
        if ($LASTEXITCODE -ne 0) { throw 'Deploy Vercel thất bại.' }
    } finally { Pop-Location }
}

# Only retire running backends/tunnels after the production website has switched.
try {
    Invoke-DeployCleanup $work -Retire:$Publish -OldPort $previous.port -OldTunnelPid $previous.tunnelPid
} catch { Write-Warning "Chưa dọn được tài nguyên cũ: $($_.Exception.Message)" }
Stop-Step
