param(
    [string]$SecretsFile = (Join-Path $(if ($env:MODULARCHAT_DATA) { $env:MODULARCHAT_DATA } else { Join-Path (Split-Path -Parent $PSScriptRoot) "data" }) "colab-llm-secrets.json"),
    [string]$SessionName = "gemma4-l4",
    [string]$ColabExe = $(if ($env:MC_COLAB_EXE) { $env:MC_COLAB_EXE } else { (Get-Command colab -ErrorAction SilentlyContinue).Source }),
    [string]$RemoteScript = (Join-Path $PSScriptRoot "colab-gemma4.py"),
    [switch]$Stop,
    [switch]$Status,
    [switch]$SwitchAccount,
    [int]$PollIntervalSeconds = 8,
    [int]$MaxPollFailures = 40,
    [int]$MaxStartupSeconds = 2100,
    [int]$CreateRequestTimeoutSeconds = 45,
    [int]$CreateAttemptTimeoutSeconds = 90,
    [int]$MaxCreateAttempts = 5,
    [int[]]$CreateRetryDelaysSeconds = @(5, 10, 15, 25),
    [int]$CommandTimeoutSeconds = 45,
    [switch]$KeepAlive,
    [int]$KeepAliveIntervalSeconds = 90,
    [int]$KeepAliveMaxCycles = 0
)

$ErrorActionPreference = "Stop"

$modeCount = @($Stop, $Status, $SwitchAccount | Where-Object { $_ }).Count
if ($modeCount -gt 1) {
    throw "Choose only one of -Stop, -Status, or -SwitchAccount."
}
if (-not $ColabExe -or -not (Test-Path $ColabExe)) {
    throw "Colab CLI not found: $ColabExe (set MC_COLAB_EXE or put colab on PATH)"
}

function Invoke-ColabInteractive {
    param(
        [string[]]$CliArgs,
        [string]$FailureMessage = "",
        [switch]$IgnoreFailure
    )
    $prevPref = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        & $ColabExe @CliArgs
        $exitCode = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $prevPref
    }
    if (-not $IgnoreFailure -and $exitCode -ne 0) {
        if ($FailureMessage) {
            throw "$FailureMessage (exit code $exitCode)"
        }
        throw "Colab command '$($CliArgs -join ' ')' failed (exit code $exitCode)"
    }
}

if ($SwitchAccount) {
    Write-Host "[colab] Desconectando conta Google Colab atual..."
    Invoke-ColabInteractive -CliArgs @("logout") -FailureMessage "Failed to sign out of Google Colab CLI"
    Write-Host ""
    Write-Host "[colab] Iniciando login com a nova conta Google Colab."
    Write-Host "[colab] Dica: abra o link abaixo em uma aba anonima ou no perfil da NOVA conta Google e cole o codigo de autorizacao:"
    Write-Host ""
    Invoke-ColabInteractive -CliArgs @("whoami") -FailureMessage "Failed to authenticate new Google Colab account"
    Write-Host ""
    Write-Host "[colab] Compute units da conta vinculada:"
    Invoke-ColabInteractive -CliArgs @("usage") -IgnoreFailure
    Write-Host ""
    Write-Host "[colab] Nova conta Google Colab vinculada. Execute start-gemma4.bat [1] para iniciar o Gemma 4."
    exit 0
}

if ($Stop) {
    if (Test-Path $SecretsFile) {
        try {
            $stopSecrets = Get-Content -Path $SecretsFile -Raw | ConvertFrom-Json
            if (-not [string]::IsNullOrWhiteSpace($stopSecrets.gatewayUrl) -and -not [string]::IsNullOrWhiteSpace($stopSecrets.adminToken)) {
                $stopGw = $stopSecrets.gatewayUrl.TrimEnd("/")
                Invoke-RestMethod -Method Delete -Uri "$stopGw/_admin/upstream" -Headers @{ "X-Admin-Token" = $stopSecrets.adminToken; "User-Agent" = "modularchat-colab-gemma4" } -TimeoutSec 10 | Out-Null
                Write-Host "[gateway] Upstream cleared before stop."
            }
        } catch {
            # Best-effort: clearing upstream must never block stopping Colab compute units.
        }
    }
    Write-Host "[colab] Stopping session '$SessionName'..."
    Invoke-ColabInteractive -CliArgs @("stop", "-s", $SessionName) -FailureMessage "Failed to stop Colab session '$SessionName'"
    Write-Host "[colab] Session '$SessionName' stopped."
    Invoke-ColabInteractive -CliArgs @("usage") -IgnoreFailure
    exit 0
}

if (-not (Test-Path $SecretsFile)) {
    throw "Secrets file not found: $SecretsFile"
}

$secrets = Get-Content -Path $SecretsFile -Raw | ConvertFrom-Json
if ([string]::IsNullOrWhiteSpace($secrets.gatewayUrl) -or
    [string]::IsNullOrWhiteSpace($secrets.apiKey) -or
    [string]::IsNullOrWhiteSpace($secrets.adminToken)) {
    throw "Secrets file must define non-empty gatewayUrl, apiKey, and adminToken."
}

$gatewayUrl = $secrets.gatewayUrl.TrimEnd("/")

if ($Status) {
    Write-Host "[colab] Active account:"
    Invoke-ColabInteractive -CliArgs @("whoami") -IgnoreFailure
    Write-Host ""
    Write-Host "[colab] Active sessions:"
    Invoke-ColabInteractive -CliArgs @("sessions") -IgnoreFailure
    Write-Host ""
    Write-Host "[colab] Compute units:"
    Invoke-ColabInteractive -CliArgs @("usage") -IgnoreFailure
    Write-Host ""
    Write-Host "[gateway] Checking $gatewayUrl/health ..."
    try {
        $health = Invoke-RestMethod -Method Get -Uri "$gatewayUrl/health" -TimeoutSec 15
        Write-Host "[gateway] /health -> $($health | ConvertTo-Json -Compress)"
    } catch {
        $resp = $_.Exception.Response
        if ($resp) {
            Write-Host "[gateway] /health -> HTTP $([int]$resp.StatusCode) ($($_.Exception.Message))"
        } else {
            Write-Host "[gateway] /health unreachable: $($_.Exception.Message)"
        }
    }
    exit 0
}

if (-not (Test-Path $RemoteScript)) {
    throw "Remote script not found: $RemoteScript"
}

$secretValues = @($secrets.apiKey, $secrets.adminToken)
if (-not [string]::IsNullOrWhiteSpace($secrets.tunnelToken)) {
    $secretValues += $secrets.tunnelToken
}

function Remove-SecretText([string]$Text, [string[]]$SecretsToMask) {
    if ([string]::IsNullOrEmpty($Text)) { return "" }
    $masked = $Text
    foreach ($s in $SecretsToMask) {
        if (-not [string]::IsNullOrWhiteSpace($s)) {
            $masked = $masked.Replace($s, "[REDACTED]")
        }
    }
    return $masked
}

function Format-ProcessArguments([string[]]$ArgList) {
    $quoted = foreach ($arg in $ArgList) {
        if ($arg -match '["\r\n]') { throw 'Unsupported quote/newline in tool argument.' }
        '"' + ($arg -replace '(\\+)$', '$1$1') + '"'
    }
    return ($quoted -join ' ')
}

function Invoke-ColabProcess {
    param(
        [string[]]$CliArgs,
        [int]$TimeoutSeconds = 45,
        [string]$HeartbeatLabel = '',
        [string]$ExePath = $ColabExe
    )
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $ext = [IO.Path]::GetExtension($ExePath)
    if ($ext -in @(".cmd", ".bat")) {
        $psi.FileName = $env:ComSpec
        $psi.Arguments = '/d /s /c "' + (Format-ProcessArguments (@($ExePath) + $CliArgs)) + '"'
    } else {
        $psi.FileName = $ExePath
        $psi.Arguments = Format-ProcessArguments $CliArgs
    }
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.CreateNoWindow = $true

    $proc = [System.Diagnostics.Process]::Start($psi)
    $stdoutTask = $proc.StandardOutput.ReadToEndAsync()
    $stderrTask = $proc.StandardError.ReadToEndAsync()
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $nextHeartbeat = 10
    $timedOut = $false

    try {
        while (-not $proc.WaitForExit(1000)) {
            $elapsed = [int][Math]::Floor($timer.Elapsed.TotalSeconds)
            if ($elapsed -ge $TimeoutSeconds) {
                $timedOut = $true
                break
            }
            if ($HeartbeatLabel -and $elapsed -ge $nextHeartbeat) {
                Write-Host "[colab] $HeartbeatLabel (${elapsed}s / ${TimeoutSeconds}s)"
                $nextHeartbeat += 10
            }
        }

        if ($timedOut) {
            $prevPref = $ErrorActionPreference
            $ErrorActionPreference = "Continue"
            try {
                & taskkill.exe /T /F /PID $proc.Id 2>$null | Out-Null
            } catch { }
            finally {
                $ErrorActionPreference = $prevPref
            }
            try { if (-not $proc.HasExited) { $proc.Kill() } } catch { }
            try { $proc.WaitForExit(3000) | Out-Null } catch { }
            return @{
                ExitCode = 124
                Output = "Command timed out after ${TimeoutSeconds}s (PID $($proc.Id))"
                TimedOut = $true
            }
        }

        $proc.WaitForExit()
        $outText = ""
        $errText = ""
        try { if ($stdoutTask.Wait(2000)) { $outText = $stdoutTask.Result } } catch { }
        try { if ($stderrTask.Wait(2000)) { $errText = $stderrTask.Result } } catch { }
        return @{
            ExitCode = $proc.ExitCode
            Output = (($outText + "`n" + $errText).Trim())
            TimedOut = $false
        }
    } finally {
        $timer.Stop()
        $proc.Dispose()
    }
}

function Invoke-ColabCapture {
    param(
        [string[]]$CliArgs,
        [int]$TimeoutSeconds = $CommandTimeoutSeconds
    )
    return Invoke-ColabProcess -CliArgs $CliArgs -TimeoutSeconds $TimeoutSeconds
}

function Invoke-ColabWithRetry {
    param(
        [string]$Label,
        [string[]]$CliArgs,
        [int[]]$BackoffSeconds = @(3, 5, 8, 12, 15),
        [int]$TimeoutSeconds = 60
    )
    $maxAttempts = $BackoffSeconds.Count + 1
    for ($attempt = 1; $attempt -le $maxAttempts; $attempt++) {
        $res = Invoke-ColabCapture -CliArgs $CliArgs -TimeoutSeconds $TimeoutSeconds
        if ($res.ExitCode -eq 0) {
            return $res
        }
        $safeOut = Remove-SecretText -Text $res.Output -SecretsToMask $secretValues
        if ($attempt -lt $maxAttempts) {
            $delay = $BackoffSeconds[$attempt - 1]
            Write-Host "[colab] $Label falhou (tentativa $attempt/$maxAttempts, exit $($res.ExitCode)); aguardando ${delay}s para reconectar..."
            Start-Sleep -Seconds $delay
        } else {
            throw "$Label failed after $maxAttempts attempts (exit $($res.ExitCode)): $safeOut"
        }
    }
}

function Test-GatewayReady {
    try {
        $h = Invoke-RestMethod -Method Get -Uri "$gatewayUrl/health" -Headers @{ "User-Agent" = "modularchat-colab-gemma4" } -TimeoutSec 5
        if (-not $h.ok) { return $false }
        $m = Invoke-RestMethod -Method Get -Uri "$gatewayUrl/v1/models" -Headers @{ Authorization = "Bearer $($secrets.apiKey)"; "User-Agent" = "modularchat-colab-gemma4" } -TimeoutSec 5
        return ($null -ne $m.data -and @($m.data).Count -gt 0)
    } catch {
        return $false
    }
}

function Invoke-ColabTunnelKeepAlive([string]$Name) {
    $ext = [IO.Path]::GetExtension($ColabExe)
    if ($ext -in @(".cmd", ".bat")) { return "skip" }
    $venvPython = Join-Path (Split-Path -Parent $ColabExe) "python.exe"
    if (-not (Test-Path -LiteralPath $venvPython)) { return "skip" }
    $pyCode = "import sys; from colab_cli.common import State; st=State(); s=st.get_session(sys.argv[1], ignore_missing_session=True); print('missing' if not s else st.client.session.get(f'https://colab.research.google.com/tun/m/{s.endpoint}/keep-alive/', headers={'X-Colab-Tunnel':'Google','Accept':'application/json','X-Colab-Client-Agent':'colab-cli'}, timeout=15).status_code)"
    $res = Invoke-ColabProcess -ExePath $venvPython -CliArgs @("-c", $pyCode, $Name) -TimeoutSeconds 20
    if ($res.TimedOut) { return "timeout" }
    if ($res.ExitCode -ne 0) { return "err($($res.ExitCode))" }
    $last = ($res.Output -split "`r?`n" | Where-Object { $_.Trim() } | Select-Object -Last 1)
    if (-not $last) { return "ok" }
    return $last.Trim()
}

function Test-ColabSessionExists([string]$Name) {
    $sessionsOut = (Invoke-ColabCapture -CliArgs @("sessions") -TimeoutSeconds 30).Output
    return ($sessionsOut -match ("(?m)^\[" + [regex]::Escape($Name) + "\]\s"))
}

function Get-ColabErrorSummary([string]$Text) {
    if ([string]::IsNullOrWhiteSpace($Text)) { return "erro sem detalhes" }
    if ($Text -match '(?i)Service Unavailable|HTTP\s*503|\b503\b') {
        return "Google Colab retornou 503 (Service Unavailable) ao alocar a L4"
    }
    if ($Text -match '(?i)Bad Gateway|Gateway Timeout|HTTP\s*50[24]|\b50[24]\b') {
        return "Google Colab retornou erro temporario de gateway (502/504)"
    }
    if ($Text -match '(?i)ReadTimeout|ConnectTimeout|timed out') {
        return "tempo limite na comunicacao com o Google Colab"
    }
    $lines = $Text -split "`r?`n" | ForEach-Object { $_.Trim() } | Where-Object {
        $_ -and $_ -notmatch '^[\+\-\|\s\u2500-\u257F]+$'
    }
    $errLine = $lines | Where-Object { $_ -match 'Error:|Exception:' } | Select-Object -Last 1
    if ($errLine) { return $errLine }
    $lastLine = $lines | Select-Object -Last 1
    if ($lastLine) { return $lastLine }
    return "erro temporario do Colab"
}

function Invoke-ColabCreateSession([string]$Name) {
    for ($attempt = 1; $attempt -le $MaxCreateAttempts; $attempt++) {
        Write-Host "[colab] Creating L4 session '$Name' (tentativa $attempt/$MaxCreateAttempts, timeout ${CreateAttemptTimeoutSeconds}s)..."
        $res = Invoke-ColabProcess -CliArgs @("new", "-s", $Name, "--gpu", "L4") -TimeoutSeconds $CreateAttemptTimeoutSeconds -HeartbeatLabel "Aguardando alocacao da L4..."
        $combined = Remove-SecretText -Text $res.Output -SecretsToMask $secretValues

        if (-not $res.TimedOut -and $res.ExitCode -eq 0) {
            if ($combined) { Write-Host $combined }
            return
        }

        if ($res.TimedOut) {
            Write-Host "[colab] Criacao da sessao excedeu ${CreateAttemptTimeoutSeconds}s; encerrando tentativa travada ($combined)..."
        }

        if ($combined -match "Allocation refused \(precondition failed\)|Backend rejected accelerator") {
            throw "Failed to create Colab L4 session '$Name': $combined"
        }

        if (Test-ColabSessionExists -Name $Name) {
            Write-Host "[colab] Sessao '$Name' ja foi alocada no servidor; prosseguindo..."
            return
        }

        if ($attempt -lt $MaxCreateAttempts) {
            $delayIdx = if ($CreateRetryDelaysSeconds.Count -gt 0) { [Math]::Min($attempt - 1, $CreateRetryDelaysSeconds.Count - 1) } else { 0 }
            $delay = if ($CreateRetryDelaysSeconds.Count -gt 0) { [Math]::Max(1, $CreateRetryDelaysSeconds[$delayIdx]) } else { 5 }
            if (-not $res.TimedOut) {
                $summary = Get-ColabErrorSummary -Text $combined
                Write-Host "[colab] Aviso temporario na tentativa $attempt/${MaxCreateAttempts}: $summary (nao e falha fatal; tentando novamente em ${delay}s...)"
            } else {
                Write-Host "[colab] Tentativa $attempt/$MaxCreateAttempts nao concluiu; tentando novamente em ${delay}s..."
            }
            Start-Sleep -Seconds $delay
        } else {
            $reason = if ($res.TimedOut) { "timed out after ${CreateAttemptTimeoutSeconds}s" } else { "exit code $($res.ExitCode)" }
            $summary = Get-ColabErrorSummary -Text $combined
            throw "Failed to create Colab L4 session '$Name' after $MaxCreateAttempts attempts ($reason - $summary). $combined"
        }
    }
}

$prevColabEnv = @{
    COLAB_CLI_REQUEST_TIMEOUT = [Environment]::GetEnvironmentVariable("COLAB_CLI_REQUEST_TIMEOUT", "Process")
    COLAB_CLI_ASSIGN_RETRIES  = [Environment]::GetEnvironmentVariable("COLAB_CLI_ASSIGN_RETRIES", "Process")
    COLAB_CLI_RETRY_BACKOFF   = [Environment]::GetEnvironmentVariable("COLAB_CLI_RETRY_BACKOFF", "Process")
}
$env:COLAB_CLI_REQUEST_TIMEOUT = "$CreateRequestTimeoutSeconds"
$env:COLAB_CLI_ASSIGN_RETRIES = "1"
$env:COLAB_CLI_RETRY_BACKOFF = "5"

$tempPrefix = "mc-colab-" + [guid]::NewGuid().ToString("N")
$launchScript = Join-Path ([IO.Path]::GetTempPath()) "$tempPrefix-launch.py"
$pollScript = Join-Path ([IO.Path]::GetTempPath()) "$tempPrefix-poll.py"

try {
    Write-Host "[colab] Verificando conta Google Colab vinculada (se desconectado, o login interativo sera aberto abaixo)..."
    Invoke-ColabInteractive -CliArgs @("whoami") -FailureMessage "Falha ao autenticar/verificar conta Google Colab (use 'start-gemma4.bat conta' para trocar a conta)"
    Write-Host "[colab] Checking active sessions..."
    if (-not (Test-ColabSessionExists -Name $SessionName)) {
        Invoke-ColabCreateSession -Name $SessionName
    } else {
        Write-Host "[colab] Reusing existing session '$SessionName'."
    }
    $launchPy = @'
import json
import os
import subprocess
from pathlib import Path

STATE = Path("/tmp/colab-bootstrap-state.json")
LOG = Path("/tmp/colab-bootstrap.log")
TARGET = "/content/colab-gemma4.py"

def pid_alive(pid):
    if not isinstance(pid, int) or pid <= 0:
        return False
    try:
        os.kill(pid, 0)
    except OSError:
        return False
    stat_path = Path(f"/proc/{pid}/stat")
    if stat_path.exists():
        try:
            parts = stat_path.read_text(encoding="utf-8", errors="replace").rsplit(")", 1)
            if len(parts) == 2 and parts[1].strip().startswith("Z"):
                return False
        except Exception:
            pass
    return True

if STATE.exists():
    try:
        cur = json.loads(STATE.read_text(encoding="utf-8"))
        if cur.get("status") == "running" and pid_alive(cur.get("pid")):
            print(f"[bootstrap] Reattaching to running PID {cur['pid']} (stage={cur.get('stage')})", flush=True)
            raise SystemExit(0)
    except SystemExit:
        raise
    except Exception:
        pass

LOG.parent.mkdir(parents=True, exist_ok=True)
log_f = open(LOG, "w", encoding="utf-8")
proc = subprocess.Popen(
    ["python3", "-u", TARGET],
    stdin=subprocess.DEVNULL,
    stdout=log_f,
    stderr=subprocess.STDOUT,
    start_new_session=True,
    env=os.environ.copy(),
)
log_f.close()
STATE.write_text(json.dumps({
    "status": "running",
    "stage": "starting",
    "error": "",
    "pid": proc.pid,
}), encoding="utf-8")
print(f"[bootstrap] Started PID {proc.pid}", flush=True)
'@

    $pollPy = @'
import json
import os
from pathlib import Path

STATE = Path("/tmp/colab-bootstrap-state.json")
LOG = Path("/tmp/colab-bootstrap.log")

def pid_alive(pid):
    if not isinstance(pid, int) or pid <= 0:
        return False
    try:
        os.kill(pid, 0)
    except OSError:
        return False
    stat_path = Path(f"/proc/{pid}/stat")
    if stat_path.exists():
        try:
            parts = stat_path.read_text(encoding="utf-8", errors="replace").rsplit(")", 1)
            if len(parts) == 2 and parts[1].strip().startswith("Z"):
                return False
        except Exception:
            pass
    return True

offset = int(os.environ.get("LOG_OFFSET", "0") or "0")
chunk = ""
if LOG.exists():
    size = LOG.stat().st_size
    if offset < 0 or offset > size:
        offset = 0
    with open(LOG, "rb") as f:
        f.seek(offset)
        raw = f.read(65536)
    offset += len(raw)
    chunk = raw.decode("utf-8", errors="replace")

state = {"status": "missing", "stage": "", "error": "", "pid": None}
if STATE.exists():
    try:
        state = json.loads(STATE.read_text(encoding="utf-8"))
    except Exception as exc:
        state = {"status": "error", "stage": "read_state", "error": str(exc), "pid": None}

payload = {
    "offset": offset,
    "chunk": chunk,
    "status": state.get("status", "unknown"),
    "stage": state.get("stage", ""),
    "error": state.get("error", ""),
    "alive": pid_alive(state.get("pid")),
}
print("__MC_POLL_JSON__:" + json.dumps(payload), flush=True)
'@

    $utf8NoBom = New-Object System.Text.UTF8Encoding $false
    [IO.File]::WriteAllText($launchScript, $launchPy, $utf8NoBom)
    [IO.File]::WriteAllText($pollScript, $pollPy, $utf8NoBom)

    Write-Host "[colab] Uploading colab-gemma4.py to '$SessionName'..."
    [void](Invoke-ColabWithRetry -Label "upload" -CliArgs @("upload", "-s", $SessionName, $RemoteScript, "/content/colab-gemma4.py") -BackoffSeconds @(3, 5, 8, 12))

    $launchArgs = @(
        "exec",
        "-s", $SessionName,
        "-f", $launchScript,
        "--timeout", "60",
        "--env", "LLM_API_KEY=$($secrets.apiKey)",
        "--env", "FIXED_GATEWAY_URL=$gatewayUrl",
        "--env", "CLOUDFLARE_ADMIN_TOKEN=$($secrets.adminToken)"
    )
    if (-not [string]::IsNullOrWhiteSpace($secrets.tunnelToken)) {
        $launchArgs += @("--env", "CLOUDFLARE_TUNNEL_TOKEN=$($secrets.tunnelToken)")
    }

    $gatewayWasReadyBeforeLaunch = Test-GatewayReady
    $launchStartedAt = Get-Date

    Write-Host "[colab] Provisioning and starting Gemma 4 31B on '$SessionName'..."
    $launchRes = Invoke-ColabWithRetry -Label "launch" -CliArgs $launchArgs -BackoffSeconds @(3, 5, 8, 12, 15)
    if ($launchRes.Output) {
        Write-Host (Remove-SecretText -Text $launchRes.Output -SecretsToMask $secretValues)
    }

    $logOffset = [int64]0
    $consecutiveFailures = 0
    $deadline = (Get-Date).AddSeconds($MaxStartupSeconds)

    while ($true) {
        if ((Get-Date) -gt $deadline) {
            throw "Timed out waiting for Gemma 4 31B bootstrap after $MaxStartupSeconds seconds."
        }

        $pollRes = Invoke-ColabCapture -CliArgs @(
            "exec",
            "-s", $SessionName,
            "-f", $pollScript,
            "--timeout", "45",
            "--env", "LOG_OFFSET=$logOffset"
        )

        if ($pollRes.ExitCode -ne 0) {
            $consecutiveFailures++
            $canTrustGateway = (-not $gatewayWasReadyBeforeLaunch) -or (((Get-Date) - $launchStartedAt).TotalSeconds -ge 20)
            if ($canTrustGateway -and (Test-GatewayReady)) {
                Write-Host "[colab] WebSocket do Colab oscilou, mas o gateway ja esta online; prosseguindo para verificacao final..."
                break
            } elseif ($gatewayWasReadyBeforeLaunch -and -not (Test-GatewayReady)) {
                $gatewayWasReadyBeforeLaunch = $false
            }
            if ($consecutiveFailures -ge $MaxPollFailures) {
                $safeErr = Remove-SecretText -Text $pollRes.Output -SecretsToMask $secretValues
                $summary = Get-ColabErrorSummary -Text $safeErr
                throw "Colab connection lost $consecutiveFailures times consecutively ($summary): $safeErr"
            }
            Write-Host "[colab] Conexao WebSocket oscilou; servidor continua iniciando na VM — reconectando ($consecutiveFailures/$MaxPollFailures)..."
            Start-Sleep -Seconds $PollIntervalSeconds
            continue
        }

        $markerLine = ($pollRes.Output -split "`r?`n" | Where-Object { $_ -like "__MC_POLL_JSON__:*" } | Select-Object -Last 1)
        if (-not $markerLine) {
            $consecutiveFailures++
            $canTrustGateway = (-not $gatewayWasReadyBeforeLaunch) -or (((Get-Date) - $launchStartedAt).TotalSeconds -ge 20)
            if ($canTrustGateway -and (Test-GatewayReady)) {
                Write-Host "[colab] Resposta do kernel oscilou, mas o gateway ja esta online; prosseguindo para verificacao final..."
                break
            }
            if ($consecutiveFailures -ge $MaxPollFailures) {
                $safeErr = Remove-SecretText -Text $pollRes.Output -SecretsToMask $secretValues
                throw "Missing poll JSON marker after $consecutiveFailures attempts: $safeErr"
            }
            Write-Host "[colab] Resposta incompleta do kernel; tentando novamente ($consecutiveFailures/$MaxPollFailures)..."
            Start-Sleep -Seconds $PollIntervalSeconds
            continue
        }

        $consecutiveFailures = 0
        $poll = $markerLine.Substring("__MC_POLL_JSON__:".Length) | ConvertFrom-Json
        $logOffset = [int64]$poll.offset
        if (-not [string]::IsNullOrEmpty($poll.chunk)) {
            $safeChunk = Remove-SecretText -Text $poll.chunk -SecretsToMask $secretValues
            Write-Host -NoNewline $safeChunk
            if (-not $safeChunk.EndsWith("`n")) {
                Write-Host ""
            }
        }

        if ($poll.status -eq "ready") {
            break
        }
        if ($poll.status -eq "error") {
            $safeErrMsg = Remove-SecretText -Text $poll.error -SecretsToMask $secretValues
            throw "Remote Colab bootstrap failed ($($poll.stage)): $safeErrMsg"
        }
        if ($poll.status -eq "running" -and -not $poll.alive) {
            # Re-read once in case the process finished writing 'ready' right after the previous read.
            Start-Sleep -Seconds 2
            $recheck = Invoke-ColabCapture -CliArgs @(
                "exec", "-s", $SessionName, "-f", $pollScript, "--timeout", "45", "--env", "LOG_OFFSET=$logOffset"
            )
            $recheckLine = ($recheck.Output -split "`r?`n" | Where-Object { $_ -like "__MC_POLL_JSON__:*" } | Select-Object -Last 1)
            if ($recheckLine) {
                $poll2 = $recheckLine.Substring("__MC_POLL_JSON__:".Length) | ConvertFrom-Json
                if (-not [string]::IsNullOrEmpty($poll2.chunk)) {
                    Write-Host (Remove-SecretText -Text $poll2.chunk -SecretsToMask $secretValues)
                }
                if ($poll2.status -eq "ready") {
                    break
                }
                if ($poll2.status -eq "error") {
                    throw "Remote Colab bootstrap failed ($($poll2.stage)): $(Remove-SecretText -Text $poll2.error -SecretsToMask $secretValues)"
                }
            }
            throw "Remote Colab bootstrap process exited unexpectedly during stage '$($poll.stage)'."
        }

        Start-Sleep -Seconds $PollIntervalSeconds
    }
} finally {
    foreach ($k in $prevColabEnv.Keys) {
        if ($null -eq $prevColabEnv[$k]) {
            Remove-Item -LiteralPath "Env:$k" -ErrorAction SilentlyContinue
        } else {
            [Environment]::SetEnvironmentVariable($k, $prevColabEnv[$k], "Process")
        }
    }
    Remove-Item -LiteralPath $launchScript, $pollScript -Force -ErrorAction SilentlyContinue
}

$verifyHeaders = @{ "User-Agent" = "modularchat-colab-gemma4" }
Write-Host "[verify] Checking $gatewayUrl/health ..."
$health = $null
for ($vAttempt = 1; $vAttempt -le 3; $vAttempt++) {
    try {
        $health = Invoke-RestMethod -Method Get -Uri "$gatewayUrl/health" -Headers $verifyHeaders -TimeoutSec 15
        if ($health.ok) { break }
    } catch {
        if ($vAttempt -eq 3) { throw }
    }
    Start-Sleep -Seconds 2
}
if (-not $health -or -not $health.ok) {
    throw "Gateway health check did not return ok=true: $($health | ConvertTo-Json -Compress)"
}
Write-Host "[verify] /health OK: $($health | ConvertTo-Json -Compress)"

Write-Host "[verify] Checking $gatewayUrl/v1/models ..."
$headers = @{ Authorization = "Bearer $($secrets.apiKey)"; "User-Agent" = "modularchat-colab-gemma4" }
$models = $null
for ($vAttempt = 1; $vAttempt -le 3; $vAttempt++) {
    try {
        $models = Invoke-RestMethod -Method Get -Uri "$gatewayUrl/v1/models" -Headers $headers -TimeoutSec 15
        break
    } catch {
        if ($vAttempt -eq 3) { throw }
    }
    Start-Sleep -Seconds 2
}
$modelIds = @()
if ($models.data) {
    $modelIds = @($models.data | ForEach-Object { $_.id })
}
Write-Host "[verify] /v1/models OK: $($modelIds -join ', ')"

if ($KeepAlive) {
    $interval = [Math]::Max(1, $KeepAliveIntervalSeconds)
    Write-Host ""
    Write-Host "[keepalive] Gemma 4 31B pronto! MANTENHA ESTA JANELA ABERTA enquanto estiver usando o chat."
    Write-Host "[keepalive] Keep-alive ativo a cada ${interval}s (Colab TFE + kernel + gateway) para impedir encerramento por inatividade."
    Write-Host "[keepalive] Para encerrar a GPU e parar o gasto de compute units, rode: start-gemma4.bat stop"

    $keepAliveScript = Join-Path ([IO.Path]::GetTempPath()) ("mc-colab-ka-" + [guid]::NewGuid().ToString("N") + ".py")
    $keepAlivePy = "print('__MC_KEEPALIVE_OK__', flush=True)`n"
    [IO.File]::WriteAllText($keepAliveScript, $keepAlivePy, (New-Object System.Text.UTF8Encoding $false))

    $prevTimeout = [Environment]::GetEnvironmentVariable("COLAB_CLI_REQUEST_TIMEOUT", "Process")
    $env:COLAB_CLI_REQUEST_TIMEOUT = "$CreateRequestTimeoutSeconds"
    $cycle = 0
    $gatewayFailStreak = 0
    try {
        while ($KeepAliveMaxCycles -le 0 -or $cycle -lt $KeepAliveMaxCycles) {
            Start-Sleep -Seconds $interval
            $cycle++
            $stamp = Get-Date -Format "HH:mm:ss"
            $tfeStatus = Invoke-ColabTunnelKeepAlive -Name $SessionName
            $kaRes = Invoke-ColabCapture -CliArgs @(
                "exec",
                "-s", $SessionName,
                "-f", $keepAliveScript,
                "--timeout", "30"
            ) -TimeoutSeconds ([Math]::Min($CommandTimeoutSeconds, 35))
            $kernelOk = (-not $kaRes.TimedOut -and $kaRes.ExitCode -eq 0 -and $kaRes.Output -match "__MC_KEEPALIVE_OK__")
            $gwOk = Test-GatewayReady

            if ($gwOk) {
                $gatewayFailStreak = 0
            } else {
                $gatewayFailStreak++
            }

            $kLabel = if ($kernelOk) { "ok" } else { "oscilou" }
            $gLabel = if ($gwOk) { "ok" } else { "offline($gatewayFailStreak)" }
            Write-Host "[keepalive $stamp] ciclo=$cycle | tfe=$tfeStatus | kernel=$kLabel | gateway=$gLabel"

            if ($tfeStatus -eq "missing" -or (-not $kernelOk -and -not $gwOk -and -not (Test-ColabSessionExists -Name $SessionName))) {
                throw "Sessao Colab '$SessionName' foi encerrada pelo servidor Google Colab. Execute start-gemma4.bat novamente para abrir uma nova sessao."
            }
            if ($gatewayFailStreak -ge 3) {
                Write-Host "[keepalive $stamp] Aviso: gateway offline por $gatewayFailStreak ciclos; o watchdog na VM esta tentando recriar o tunel cloudflared..."
            }
        }
    } finally {
        if ($null -eq $prevTimeout) {
            Remove-Item -LiteralPath "Env:COLAB_CLI_REQUEST_TIMEOUT" -ErrorAction SilentlyContinue
        } else {
            [Environment]::SetEnvironmentVariable("COLAB_CLI_REQUEST_TIMEOUT", $prevTimeout, "Process")
        }
        Remove-Item -LiteralPath $keepAliveScript -Force -ErrorAction SilentlyContinue
    }
}
