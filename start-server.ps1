# Starts the ModularChat server (Rust) on Windows.
#   .\start-server.ps1                 production: encrypted vault in .\data (or $env:MODULARCHAT_DATA), LAN access
#   .\start-server.ps1 -Sandbox        isolated copy of the vault for experiments (loopback only, port 3011)
# Before opening an existing vault the script takes an encrypted, verified snapshot of it.
param(
  [int]$Port = 0,
  [switch]$Lan,            # sandbox only: also listen on the LAN
  [switch]$Loopback,       # production behind the HTTPS proxy: do not expose Rust to the LAN
  [switch]$Sandbox,        # work on an isolated copy of the vault
  [switch]$ResetSandbox,   # with -Sandbox: back up and discard the sandbox vault, then copy again
  [switch]$LocalModels,    # sandbox only: also start the local memory models
  [switch]$NoUpstream,     # disable text generation (no provider is contacted)
  [switch]$Production,     # explicit production mode (the default)
  [switch]$With9Router,    # also ensure 9Router is running (starts it if not active)
  [switch]$NineRouter,     # alias for -With9Router
  [switch]$AntigravityLogin, # sign in with Google in ModularChat's isolated Antigravity CLI profile
  [switch]$AntigravityLogout, # sign out: delete ModularChat's saved Antigravity credential and sessions, then exit
  [int]$NineRouterPort = 20128, # port used by 9Router (default: 20128)
  [string]$Upstream = '',  # OpenAI-compatible base URL when there is no providers.json
  [string]$DataDir = '',   # override the data directory
  [string]$Exe = ''        # use this server executable instead of the release build
)
$ErrorActionPreference = 'Stop'
if ($NineRouter -or ($args -contains '-9Router') -or ($args -contains '-9router') -or ($args -contains '--9router') -or ($args -contains '9router') -or ($args -contains 'with-9router')) {
  $With9Router = [switch]::Present
}
if ($Sandbox -and $Production) { throw 'Choose either -Production or -Sandbox.' }
if ($Lan -and $Loopback) { throw 'Choose either -Lan or -Loopback.' }
if ($ResetSandbox -and -not $Sandbox) { throw '-ResetSandbox requires -Sandbox; the main vault is never discarded.' }

function Find-MsvcDevCmd {
  param(
    [string[]]$VsRoots = @()
  )
  $existingLinker = Get-Command 'link.exe' -ErrorAction SilentlyContinue
  if ($existingLinker -and $existingLinker.Source -match '\\VC\\Tools\\MSVC\\') { return $null }

  $roots = [System.Collections.Generic.List[string]]::new()
  if ($VsRoots.Count -gt 0) {
    foreach ($r in $VsRoots) { if ($r) { $roots.Add($r) } }
  } else {
    $vswhere = if (${env:ProgramFiles(x86)}) { Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe' } else { $null }
    if ($vswhere -and (Test-Path -LiteralPath $vswhere)) {
      try {
        foreach ($line in (& $vswhere -all -products * -property installationPath 2>$null)) {
          $p = "$line".Trim()
          if ($p -and -not $roots.Contains($p)) { $roots.Add($p) }
        }
      } catch { }
    }
    foreach ($pf in @($env:ProgramFiles, ${env:ProgramFiles(x86)})) {
      if (-not $pf) { continue }
      $vsBase = Join-Path $pf 'Microsoft Visual Studio'
      if (Test-Path -LiteralPath $vsBase) {
        foreach ($dir in (Get-ChildItem -LiteralPath $vsBase -Directory -ErrorAction SilentlyContinue)) {
          foreach ($ed in (Get-ChildItem -LiteralPath $dir.FullName -Directory -ErrorAction SilentlyContinue)) {
            if (-not $roots.Contains($ed.FullName)) { $roots.Add($ed.FullName) }
          }
        }
      }
    }
  }

  foreach ($root in $roots) {
    $vsDevCmd = Join-Path $root 'Common7\Tools\VsDevCmd.bat'
    $msvcDir = Join-Path $root 'VC\Tools\MSVC'
    if (-not (Test-Path -LiteralPath $vsDevCmd) -or -not (Test-Path -LiteralPath $msvcDir)) { continue }
    $versions = Get-ChildItem -LiteralPath $msvcDir -Directory -ErrorAction SilentlyContinue |
      Where-Object { $_.Name -match '^\d+\.\d+' } |
      Sort-Object { try { [version]$_.Name } catch { [version]'0.0' } } -Descending
    foreach ($ver in $versions) {
      if (Test-Path -LiteralPath (Join-Path $ver.FullName 'bin\Hostx64\x64\link.exe')) {
        return [pscustomobject]@{ VsDevCmd = $vsDevCmd; Version = $ver.Name }
      }
    }
  }
  return $null
}

function Test-ServerBuildStale([string]$BuildPath, [string]$ProjectRoot) {
  if (-not (Test-Path -LiteralPath $BuildPath)) { return $true }
  $buildTime = (Get-Item -LiteralPath $BuildPath).LastWriteTimeUtc
  $manifestFiles = @(
    (Join-Path $ProjectRoot 'server-rust\Cargo.toml'),
    (Join-Path $ProjectRoot 'server-rust\Cargo.lock'),
    (Join-Path $ProjectRoot '.cargo\config.toml')
  )
  foreach ($file in $manifestFiles) {
    if ((Test-Path -LiteralPath $file) -and (Get-Item -LiteralPath $file).LastWriteTimeUtc -gt $buildTime) {
      return $true
    }
  }
  $srcDir = Join-Path $ProjectRoot 'server-rust\src'
  if (Test-Path -LiteralPath $srcDir) {
    $newer = Get-ChildItem -LiteralPath $srcDir -Recurse -File | Where-Object { $_.LastWriteTimeUtc -gt $buildTime } | Select-Object -First 1
    if ($newer) { return $true }
  }
  return $false
}

function Get-FileSha256([string]$Path) {
  $sha = [Security.Cryptography.SHA256]::Create()
  $stream = [IO.File]::OpenRead($Path)
  try { ([BitConverter]::ToString($sha.ComputeHash($stream))).Replace('-', '').ToLowerInvariant() }
  finally { $stream.Dispose(); $sha.Dispose() }
}

function Write-ConnectionAddresses([int]$ListenPort, [bool]$LanEnabled) {
  if ($LanEnabled) {
    $addresses = @(Get-NetIPAddress -AddressFamily IPv4 | Where-Object {
      $_.IPAddress -notlike '127.*' -and $_.IPAddress -notlike '169.254.*'
    })
    foreach ($address in $addresses) {
      Write-Host "NO CELULAR, use este endereco no app: http://$($address.IPAddress):$ListenPort" -ForegroundColor Green
    }
    if (-not $addresses.Count) { Write-Host 'Nenhum endereco de rede encontrado. Conecte o PC a mesma rede Wi-Fi do celular.' -ForegroundColor Yellow }
    Write-Host 'No celular, 127.0.0.1 e localhost apontam para o proprio aparelho.' -ForegroundColor Yellow
  } else {
    Write-Host 'Servidor restrito a este PC. Conexao direta do celular pela rede local desativada.'
  }
  Write-Host "SOMENTE NO NAVEGADOR DESTE PC: http://127.0.0.1:$ListenPort"
}

function Find-NineRouterExecutable {
  # Prefer the canonical cli.js directly so Node.js spawns it without intermediate cmd.exe shells
  $cliJs = Join-Path $env:APPDATA 'npm\node_modules\9router\cli.js'
  if (Test-Path -LiteralPath $cliJs) { return $cliJs }

  $cmd = Get-Command '9router.cmd' -ErrorAction SilentlyContinue
  if ($cmd -and $cmd.Source) {
    $adjacentCliJs = Join-Path (Split-Path $cmd.Source) 'node_modules\9router\cli.js'
    if (Test-Path -LiteralPath $adjacentCliJs) { return $adjacentCliJs }
    return $cmd.Source
  }

  $appDataCmd = Join-Path $env:APPDATA 'npm\9router.cmd'
  if (Test-Path -LiteralPath $appDataCmd) { return $appDataCmd }

  $plainCmd = Get-Command '9router' -ErrorAction SilentlyContinue
  if ($plainCmd -and $plainCmd.Source -and $plainCmd.Source -notlike '*.ps1') {
    $adjacentCliJs = Join-Path (Split-Path $plainCmd.Source) 'node_modules\9router\cli.js'
    if (Test-Path -LiteralPath $adjacentCliJs) { return $adjacentCliJs }
    return $plainCmd.Source
  }

  return $null
}

function Start-NineRouter {
  param(
    [int]$TargetPort = 20128,
    [int]$TimeoutSeconds = 25
  )

  $existing = Get-NetTCPConnection -State Listen -LocalPort $TargetPort -ErrorAction SilentlyContinue | Select-Object -First 1
  if ($existing) {
    Write-Host "9Router ja esta ativo na porta $TargetPort." -ForegroundColor Green
    return $existing.OwningProcess
  }

  Write-Host "Iniciando o 9Router na porta $TargetPort..." -ForegroundColor Cyan
  $exe = Find-NineRouterExecutable
  if (-not $exe) {
    throw "Executavel do 9Router (9router.cmd) nao foi encontrado no PATH nem em %APPDATA%\npm."
  }

  $routerArgs = @('--port', "$TargetPort", '--tray', '--no-browser', '--skip-update')
  $proc = $null
  $prevDataDir = $env:DATA_DIR
  $prevPort = $env:PORT
  try {
    # 9Router uses process.env.DATA_DIR if set, which would divert its db from %APPDATA%\9router
    # to ModularChat's server DATA_DIR. Clear DATA_DIR during process launch to ensure 9Router
    # uses its standard config and combos (identical to launching 9Router standalone).
    Remove-Item Env:DATA_DIR -ErrorAction SilentlyContinue

    # 9Router/Next.js standalone uses process.env.PORT || 3000. If ModularChat's $env:PORT (3000)
    # is inherited, 9Router attempts to bind to 3000 instead of TargetPort (20128). Set $env:PORT
    # to TargetPort during spawn to ensure 9Router binds to the expected port.
    $env:PORT = "$TargetPort"

    if ($exe.EndsWith('.js', [StringComparison]::OrdinalIgnoreCase)) {
      $nodeExe = (Get-Command 'node' -ErrorAction SilentlyContinue).Source
      if (-not $nodeExe) { $nodeExe = 'node' }
      $procArgs = @($exe) + $routerArgs
      $proc = Start-Process -FilePath $nodeExe -ArgumentList $procArgs -WindowStyle Hidden -PassThru
    } elseif ($exe.EndsWith('.cmd', [StringComparison]::OrdinalIgnoreCase) -or $exe.EndsWith('.bat', [StringComparison]::OrdinalIgnoreCase)) {
      $adjacent = Join-Path (Split-Path $exe) 'node_modules\9router\cli.js'
      if (Test-Path -LiteralPath $adjacent) {
        $nodeExe = (Get-Command 'node' -ErrorAction SilentlyContinue).Source
        if (-not $nodeExe) { $nodeExe = 'node' }
        $procArgs = @($adjacent) + $routerArgs
        $proc = Start-Process -FilePath $nodeExe -ArgumentList $procArgs -WindowStyle Hidden -PassThru
      } else {
        $cmdLineArgs = @('/c', "`"$exe`"") + $routerArgs
        $proc = Start-Process -FilePath 'cmd.exe' -ArgumentList $cmdLineArgs -WindowStyle Hidden -PassThru
      }
    } else {
      $proc = Start-Process -FilePath $exe -ArgumentList $routerArgs -WindowStyle Hidden -PassThru
    }
  } finally {
    if ($null -ne $prevDataDir) {
      $env:DATA_DIR = $prevDataDir
    } else {
      Remove-Item Env:DATA_DIR -ErrorAction SilentlyContinue
    }
    if ($null -ne $prevPort) {
      $env:PORT = $prevPort
    } else {
      Remove-Item Env:PORT -ErrorAction SilentlyContinue
    }
  }

  $deadline = [Diagnostics.Stopwatch]::StartNew()
  $ready = $false
  while ($deadline.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
    Start-Sleep -Milliseconds 500
    if (Get-NetTCPConnection -State Listen -LocalPort $TargetPort -ErrorAction SilentlyContinue) {
      $ready = $true
      break
    }
  }

  if ($ready) {
    Write-Host "9Router iniciado com sucesso na porta $TargetPort." -ForegroundColor Green
  } else {
    Write-Host "Aviso: Processo do 9Router iniciado (PID $($proc.Id)), mas a porta $TargetPort ainda nao respondeu." -ForegroundColor Yellow
  }

  if ($proc) { return $proc.Id } else { return $null }
}

# The executable runs from a per-build staging copy so `cargo build` can replace the original while it runs.
$appHome = Join-Path $env:LOCALAPPDATA 'ModularChat'
# The build directory may live outside the project (CARGO_TARGET_DIR or build.target-dir in a .cargo/config.toml).
$targetDir = $env:CARGO_TARGET_DIR
if (-not $targetDir) {
  # cargo reads .cargo/config.toml from the working directory upward, so ask from the project folder.
  Push-Location $PSScriptRoot
  try { $targetDir = (& cargo metadata --format-version 1 --no-deps --offline --manifest-path (Join-Path $PSScriptRoot 'server-rust\Cargo.toml') 2>$null | ConvertFrom-Json).target_directory } catch { } finally { Pop-Location }
}
if (-not $targetDir) { $targetDir = Join-Path $PSScriptRoot 'server-rust\target' }
$build = Join-Path $targetDir 'release\modularchat-server.exe'
if ($Exe) { $server = (Resolve-Path -LiteralPath $Exe).Path } else {
  if (Test-ServerBuildStale -BuildPath $build -ProjectRoot $PSScriptRoot) {
    Write-Host "Server binary missing or older than Rust sources. Building server in release mode..."
    Push-Location $PSScriptRoot
    try {
      $manifestPath = Join-Path $PSScriptRoot 'server-rust\Cargo.toml'
      $msvc = Find-MsvcDevCmd
      if ($msvc) {
        Write-Host "Using MSVC toolset $($msvc.Version) via VsDevCmd.bat..."
        $buildProc = Start-Process -FilePath 'cmd.exe' -ArgumentList "/d /c `"`"$($msvc.VsDevCmd)`" -arch=x64 -host_arch=x64 -vcvars_ver=$($msvc.Version) >nul && cargo build --release --manifest-path `"$manifestPath`"`"" -NoNewWindow -Wait -PassThru
        if ($buildProc.ExitCode -ne 0) { throw "Cargo build failed with exit code $($buildProc.ExitCode)" }
      } else {
        & cargo build --release --manifest-path $manifestPath
        if ($LASTEXITCODE -ne 0) { throw "Cargo build failed with exit code $LASTEXITCODE" }
      }
    } finally {
      Pop-Location
    }
  }
  if (-not (Test-Path -LiteralPath $build)) { throw 'Build the server first: cargo build --release --manifest-path server-rust/Cargo.toml' }
  $hash = (Get-FileSha256 $build).Substring(0, 16)
  $stage = Join-Path $appHome ('server\' + $hash)
  New-Item -ItemType Directory -Path $stage -Force | Out-Null
  $server = Join-Path $stage 'modularchat-server.exe'
  if (-not (Test-Path -LiteralPath $server)) { Copy-Item -LiteralPath $build -Destination $server }
  if ((Get-FileSha256 $server) -ne (Get-FileSha256 $build)) { throw 'Staged executable differs from the build; rebuild and try again.' }
}

$mainData = [IO.Path]::GetFullPath($(if ($env:MODULARCHAT_DATA) { $env:MODULARCHAT_DATA } else { Join-Path $PSScriptRoot 'data' }))
$data = if ($DataDir) { [IO.Path]::GetFullPath($DataDir) } elseif ($Sandbox) { Join-Path $appHome 'sandbox-data' } else { $mainData }
if ($Sandbox -and ($data -eq $mainData -or $data.StartsWith($mainData + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase))) { throw 'The sandbox must live outside the main data directory.' }
if (-not $Port) { $Port = if ($Sandbox) { 3011 } else { 3000 } }
if ($Sandbox -and $Port -in 3000, 20481, 20482) { throw 'Protected port; use 3011 (or another free port) for the sandbox.' }

# Encerra qualquer instancia anterior do ModularChat em segundo plano (na mesma porta, pelo lock do cofre ou pelo executavel)
$processesToStop = [System.Collections.Generic.List[PSObject]]::new()

# 1. Processo escutando na porta
# -State Listen: closing connections (TIME_WAIT, owned by PID 0) are not a server holding the port.
$listener = Get-NetTCPConnection -LocalPort $Port -State Listen -ErrorAction SilentlyContinue | Select-Object -First 1
if ($listener) {
  $process = Get-CimInstance Win32_Process -Filter ('ProcessId=' + $listener.OwningProcess) -ErrorAction SilentlyContinue
  if ($process) {
    if ($process.Name -eq 'modularchat-server.exe') {
      $processesToStop.Add($process)
    } else {
      throw "Port $Port is used by $($process.Name) (PID $($process.ProcessId)). Nothing was stopped."
    }
  }
}

# 2. Processo registrado no lock do cofre
$lockFile = Join-Path $data 'modularchat.db.vault.lock'
if (Test-Path -LiteralPath $lockFile) {
  $lockContent = (Get-Content -LiteralPath $lockFile -ErrorAction SilentlyContinue | Out-String).Trim()
  if ($lockContent -match '^\d+$') {
    $lockPid = [int]$lockContent
    $lockProcess = Get-CimInstance Win32_Process -Filter ('ProcessId=' + $lockPid) -ErrorAction SilentlyContinue
    if ($lockProcess -and $lockProcess.Name -eq 'modularchat-server.exe') {
      if (-not ($processesToStop | Where-Object { $_.ProcessId -eq $lockProcess.ProcessId })) {
        $processesToStop.Add($lockProcess)
      }
    }
  }
}

# Never stop other ModularChat servers: a -Sandbox run (port 3011, its own vault copy) used to kill the
# production server on port 3000 before it could write its pending vault state.

foreach ($proc in $processesToStop) {
  Write-Host "Encerrando servidor ModularChat anterior (PID $($proc.ProcessId))..."
  Stop-Process -Id $proc.ProcessId -Force -ErrorAction SilentlyContinue
}

if ($processesToStop.Count -gt 0) {
  $free = $false
  for ($i = 0; $i -lt 20; $i++) {
    Start-Sleep -Milliseconds 250
    $stillRunning = $false
    foreach ($proc in $processesToStop) {
      if (Get-Process -Id $proc.ProcessId -ErrorAction SilentlyContinue) { $stillRunning = $true; break }
    }
    if (-not $stillRunning -and -not (Get-NetTCPConnection -LocalPort $Port -State Listen -ErrorAction SilentlyContinue)) { $free = $true; break }
  }
  if (-not $free) { throw "Previous ModularChat instance could not be stopped." }
  if (Test-Path -LiteralPath $lockFile) {
    Remove-Item -LiteralPath $lockFile -Force -ErrorAction SilentlyContinue
  }
}

New-Item -ItemType Directory -Path $data -Force | Out-Null
if ($AntigravityLogout) {
  $agProfile = if ($env:MC_ANTIGRAVITY_PROFILE_DIR) { $env:MC_ANTIGRAVITY_PROFILE_DIR } else { Join-Path $data 'antigravity-profile' }
  New-Item -ItemType Directory -Path $agProfile -Force | Out-Null
  foreach ($f in @((Join-Path $agProfile 'antigravity-acp\acp_token.json'), (Join-Path $agProfile 'acp_sessions.json'))) {
    if (Test-Path -LiteralPath $f) { Remove-Item -LiteralPath $f -Force }
  }
  Set-Content -LiteralPath (Join-Path $agProfile 'disconnected') -Value '1' -Encoding Ascii
  Write-Host 'Conta Google desconectada do ModularChat (sessoes e credenciais locais desativadas).' -ForegroundColor Green
  Write-Host 'Sua sessao do Antigravity App/CLI neste PC foi preservada.' -ForegroundColor Cyan
  Write-Host 'Para reconectar no ModularChat, escolha a opcao [3].' -ForegroundColor DarkGray
  Write-Host 'Para sair tambem do Antigravity App/CLI no PC inteiro, rode: agy logout' -ForegroundColor DarkGray
  exit 0
}

$vault = Join-Path $data 'modularchat.db.vault'
if (Test-Path -LiteralPath (Join-Path $data 'modularchat.db')) { throw 'A plain-text legacy database was found. Keep it safe; this launcher only opens the encrypted vault.' }
if ($Sandbox) {
  if ((Test-Path -LiteralPath $vault) -and $ResetSandbox) {
    if (Test-Path -LiteralPath (Join-Path $data 'modularchat.db.vault.lock')) { throw 'The sandbox may be open; stop it before resetting.' }
    $recovery = Join-Path $data ('backups\before-reset-' + (Get-Date -Format yyyyMMdd-HHmmss) + '-' + [guid]::NewGuid().ToString('N'))
    & $server snapshot $vault (Join-Path $recovery 'modularchat.db.vault')
    if ($LASTEXITCODE -ne 0) { throw 'Sandbox backup could not be verified; nothing was removed.' }
    foreach ($name in @('modularchat.db.vault', 'modularchat.db.key')) {
      $item = [IO.Path]::GetFullPath((Join-Path $data $name))
      if (-not $item.StartsWith($data + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) { throw 'Invalid sandbox path.' }
      Remove-Item -LiteralPath $item
    }
  }
  if (-not (Test-Path -LiteralPath $vault) -and (Test-Path -LiteralPath (Join-Path $mainData 'modularchat.db.vault'))) {
    & $server snapshot (Join-Path $mainData 'modularchat.db.vault') $vault
    if ($LASTEXITCODE -ne 0) { throw 'Encrypted sandbox copy could not be verified.' }
    foreach ($extra in @('chats', 'route-validation.json', 'providers.json')) {
      $source = Join-Path $mainData $extra
      if (Test-Path -LiteralPath $source) { Copy-Item -LiteralPath $source -Destination $data -Recurse -Force }
    }
  }
} elseif (Test-Path -LiteralPath $vault) {
  $backup = Join-Path $data ('backups\start-' + (Get-Date -Format yyyyMMdd-HHmmss) + '-' + [guid]::NewGuid().ToString('N') + '\modularchat.db.vault')
  & $server snapshot $vault $backup
  if ($LASTEXITCODE -ne 0) { throw 'Encrypted backup could not be verified; the server was not started.' }
  $env:MC_RUST_BACKUP_FILE = $backup
}

if ($With9Router) {
  Start-NineRouter -TargetPort $NineRouterPort
}

if ($AntigravityLogin) {
  $agyBin = $env:MC_ANTIGRAVITY_BIN
  if (-not $agyBin) {
    $cmd = Get-Command 'agy.exe' -ErrorAction SilentlyContinue
    if ($cmd) { $agyBin = $cmd.Source }
  }
  if (-not $agyBin) {
    $t3Active = Join-Path $env:USERPROFILE '.t3\tools\antigravity-acp\win32-x64\active.json'
    if (Test-Path -LiteralPath $t3Active) {
      $rel = (Get-Content -LiteralPath $t3Active -Raw | ConvertFrom-Json).releaseId
      if ($rel) {
        $cand = Join-Path $env:USERPROFILE ".t3\tools\antigravity-acp\win32-x64\versions\$rel\agy.exe"
        if (Test-Path -LiteralPath $cand) { $agyBin = $cand }
      }
    }
  }
  if (-not $agyBin -or -not (Test-Path -LiteralPath $agyBin)) {
    throw 'Antigravity CLI (agy.exe) nao encontrado. Defina MC_ANTIGRAVITY_BIN ou instale o agy.'
  }
  $agProfile = if ($env:MC_ANTIGRAVITY_PROFILE_DIR) { $env:MC_ANTIGRAVITY_PROFILE_DIR } else { Join-Path $data 'antigravity-profile' }
  New-Item -ItemType Directory -Path $agProfile -Force | Out-Null
  $discFile = Join-Path $agProfile 'disconnected'
  if (Test-Path -LiteralPath $discFile) { Remove-Item -LiteralPath $discFile -Force }

  $prevEap = $ErrorActionPreference
  $ErrorActionPreference = 'Continue'
  try {
    $statusOut = (& $agyBin login --status 2>&1 | Out-String).Trim()
    $statusCode = $LASTEXITCODE
    $supportsUnifiedLogin = ($statusCode -eq 0) -or ($statusOut -notmatch 'unexpected argument "login"')

    if ($statusCode -eq 0) {
      Write-Host "Sessao Google unificada ja ativa neste PC: $statusOut" -ForegroundColor Green
      $ans = Read-Host 'Pressione Enter para usar esta conta agora, ou digite T para trocar/reautenticar (agy login)'
      if ($ans -and $ans.Trim().ToUpperInvariant() -eq 'T') {
        Write-Host 'Abrindo login oficial do Antigravity CLI (agy login)...' -ForegroundColor Cyan
        & $agyBin login
        if ($LASTEXITCODE -ne 0) { throw "Login do Antigravity CLI falhou (exit $LASTEXITCODE)." }
      } else {
        Write-Host 'Usando a sessao Google ativa do PC no ModularChat.' -ForegroundColor Green
      }
    } elseif ($supportsUnifiedLogin) {
      Write-Host 'Abrindo login oficial do Antigravity CLI (agy login)...' -ForegroundColor Cyan
      & $agyBin login
      if ($LASTEXITCODE -ne 0) { throw "Login do Antigravity CLI falhou (exit $LASTEXITCODE)." }
    } else {
      $env:GEMINI_HOME = $agProfile
      $env:AGY_ACP_FORCE_FILE_STORAGE = '1'
      $env:AGY_CLI_DISABLE_AUTO_UPDATE = 'true'
      Write-Host "Iniciando login Google no perfil isolado do Antigravity CLI ($agProfile)..." -ForegroundColor Cyan
      & $agyBin acp --login --gemini-dir $agProfile --app-data-dir antigravity-acp --include-default-customizations=false
      if ($LASTEXITCODE -ne 0) { throw "Login do Antigravity CLI falhou (exit $LASTEXITCODE)." }
    }
  } finally {
    $ErrorActionPreference = $prevEap
  }
}

$env:DATA_DIR = $data
$env:HOST = if ($Loopback -or ($Sandbox -and -not $Lan)) { '127.0.0.1' } else { '0.0.0.0' }
$env:PORT = "$Port"
$env:REQUIRE_PAIRING = '1'
# Host names (not IPs) the server answers to; anything else is refused as DNS rebinding.
# The HTTPS gateway forwards its domain as Host, so trust the one recorded by scripts/caddy-host.ps1.
$allowedHosts = @($env:MC_ALLOWED_HOSTS -split ',' | Where-Object { $_ })
$gatewayState = Join-Path $PSScriptRoot 'hosting\caddy\state.json'
if (Test-Path -LiteralPath $gatewayState) {
  try {
    $gatewayDomain = (Get-Content -LiteralPath $gatewayState -Raw | ConvertFrom-Json).domain
    if ($gatewayDomain) { $allowedHosts += $gatewayDomain }
  } catch { Write-Warning "Could not read $gatewayState; its domain will be refused until fixed." }
}
$env:MC_ALLOWED_HOSTS = ($allowedHosts | Select-Object -Unique) -join ','
$env:MC_ENCRYPTED_STORAGE = '1'
$env:MC_RUST_MODE = if ($Sandbox) { 'experimental' } else { 'production' }
$env:MC_RUST_VALIDATED = '2.7.2'   # handshake: production only opens a vault through this launcher
$env:MC_RUST_UPSTREAM_ENABLED = if ($NoUpstream) { '0' } else { '1' }
if ($Upstream) { $env:MC_UPSTREAM_URL = $Upstream.TrimEnd('/') }
$env:MC_LOCAL_MODELS_ENABLED = if ($LocalModels -or -not $Sandbox) { '1' } else { '0' }
$env:LOCAL_CHAT_PORT = if ($Sandbox) { '20581' } else { '20481' }
$env:LOCAL_EMBED_PORT = if ($Sandbox) { '20582' } else { '20482' }
foreach ($modelEnv in @('LOCAL_CHAT_MODEL', 'LOCAL_EMBED_MODEL', 'LLAMA_SERVER')) {
  $val = [Environment]::GetEnvironmentVariable($modelEnv, 'Process')
  if ($val -and -not (Test-Path -LiteralPath $val -PathType Leaf)) {
    Write-Warning "Variavel $modelEnv apontava para arquivo ausente ($val); limpando para usar deteccao automatica."
    Remove-Item -LiteralPath "Env:$modelEnv" -ErrorAction SilentlyContinue
  }
}
Remove-Item Env:MC_TEST_LOCAL_URL -ErrorAction SilentlyContinue

Write-Host "ModularChat on port $Port. Vault: $vault"
Write-ConnectionAddresses -ListenPort $Port -LanEnabled ($env:HOST -eq '0.0.0.0')
Write-Host 'The pairing code appears below. Ctrl+C stops the server and saves the vault.'
& $server
exit $LASTEXITCODE
