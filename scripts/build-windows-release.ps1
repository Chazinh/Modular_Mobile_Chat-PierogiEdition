# Builds ModularChat 5.1.3 Windows release binaries:
#   - dist-windows/ModularChat.exe               (Native Rust PC Server Manager)
#   - dist-windows/ModularChat-5.1.3-Setup.exe   (Native Rust Windows Installer with embedded payload)
#
# CRITICAL SAFETY: NEVER bundles or touches personal data (`data/`, vaults, keys, `.env`, `providers.json`, `remote-llm.json`, `backups/`).
param(
    [switch]$SkipClient,
    [switch]$SkipServer,
    [switch]$AllowMissingIcon
)

$ErrorActionPreference = 'Stop'
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$DistDir = Join-Path $RepoRoot 'dist-windows'

function Find-MsvcToolchain {
    $roots = [System.Collections.Generic.List[string]]::new()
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

function Invoke-CargoWithMsvc {
    param(
        [string]$CargoArgs,
        [hashtable]$ExtraEnv = @{}
    )
    $msvc = Find-MsvcToolchain
    $scratchCmd = Join-Path ([IO.Path]::GetTempPath()) ("mc-cargo-" + [guid]::NewGuid().ToString('N') + ".cmd")
    try {
        $lines = [System.Collections.Generic.List[string]]::new()
        $lines.Add('@echo off')
        if ($msvc) {
            Write-Host "Using MSVC $($msvc.Version) via $($msvc.VsDevCmd)" -ForegroundColor DarkCyan
            $lines.Add("call `"$($msvc.VsDevCmd)`" -arch=x64 -host_arch=x64 -vcvars_ver=$($msvc.Version) >nul")
            $lines.Add('if errorlevel 1 exit /b %errorlevel%')
        }
        foreach ($k in $ExtraEnv.Keys) {
            $lines.Add("set `"$k=$($ExtraEnv[$k])`"")
        }
        $lines.Add("cargo $CargoArgs")
        [IO.File]::WriteAllText($scratchCmd, ($lines -join "`r`n") + "`r`n", (New-Object System.Text.UTF8Encoding $false))

        Push-Location $RepoRoot
        try {
            & cmd.exe /d /c $scratchCmd
            if ($LASTEXITCODE -ne 0) {
                throw "Cargo command failed (exit $LASTEXITCODE): cargo $CargoArgs"
            }
        } finally {
            Pop-Location
        }
    } finally {
        Remove-Item -LiteralPath $scratchCmd -Force -ErrorAction SilentlyContinue
    }
}

$icoPath = Join-Path $RepoRoot 'assets\pierogi.ico'
if (-not $AllowMissingIcon -and -not (Test-Path -LiteralPath $icoPath)) {
    throw "Required Windows icon not found: $icoPath (wait for icon-artist or pass -AllowMissingIcon for dev builds)."
}

# 1. Build web client
if (-not $SkipClient) {
    Write-Host '[1/5] Building web client (client/dist)...' -ForegroundColor Cyan
    Push-Location $RepoRoot
    try {
        & npm.cmd --prefix client run build
        if ($LASTEXITCODE -ne 0) { throw "Client build failed (exit $LASTEXITCODE)." }
    } finally {
        Pop-Location
    }
}

$clientDist = Join-Path $RepoRoot 'client\dist'
if (-not (Test-Path -LiteralPath (Join-Path $clientDist 'index.html'))) {
    throw "Missing client/dist/index.html; run without -SkipClient."
}

# 2. Build Rust server
if (-not $SkipServer) {
    Write-Host '[2/5] Building server-rust (release)...' -ForegroundColor Cyan
    $serverManifest = Join-Path $RepoRoot 'server-rust\Cargo.toml'
    Invoke-CargoWithMsvc -CargoArgs "build --release --manifest-path `"$serverManifest`""
}

$serverExe = Join-Path $RepoRoot 'server-rust\target\release\modularchat-server.exe'
if (-not (Test-Path -LiteralPath $serverExe)) {
    throw "Missing server binary: $serverExe"
}

# 3. Build native Rust PC Server Manager
Write-Host '[3/5] Building launcher-rust -> ModularChat.exe (release)...' -ForegroundColor Cyan
$launcherManifest = Join-Path $RepoRoot 'launcher-rust\Cargo.toml'
Invoke-CargoWithMsvc -CargoArgs "build --release --manifest-path `"$launcherManifest`""
$launcherExe = Join-Path $RepoRoot 'launcher-rust\target\release\ModularChat.exe'
if (-not (Test-Path -LiteralPath $launcherExe)) {
    throw "Missing launcher binary: $launcherExe"
}

# 4. Assemble clean compressed payload in %TEMP% with strict personal-data safety gate
Write-Host '[4/5] Packaging compressed installer payload in %TEMP%...' -ForegroundColor Cyan
$stageRoot = Join-Path ([IO.Path]::GetTempPath()) ("mc-release-stage-" + [guid]::NewGuid().ToString('N'))
$payloadDir = Join-Path $stageRoot 'payload'
$payloadTarGz = Join-Path $stageRoot 'payload.tar.gz'

try {
    New-Item -ItemType Directory -Path $payloadDir -Force | Out-Null
    New-Item -ItemType Directory -Path (Join-Path $payloadDir 'assets') -Force | Out-Null

    Copy-Item -LiteralPath $launcherExe -Destination (Join-Path $payloadDir 'ModularChat.exe')
    Copy-Item -LiteralPath $serverExe -Destination (Join-Path $payloadDir 'modularchat-server.exe')
    Copy-Item -LiteralPath $clientDist -Destination (Join-Path $payloadDir 'client-dist') -Recurse
    if (Test-Path -LiteralPath $icoPath) {
        Copy-Item -LiteralPath $icoPath -Destination (Join-Path $payloadDir 'assets\pierogi.ico')
    }
    foreach ($variantIco in @('pierogi-dark.ico', 'pierogi-light.ico')) {
        $srcIco = Join-Path $RepoRoot ("assets\" + $variantIco)
        if (Test-Path -LiteralPath $srcIco) {
            Copy-Item -LiteralPath $srcIco -Destination (Join-Path $payloadDir ("assets\" + $variantIco))
        }
    }
    Copy-Item -LiteralPath (Join-Path $RepoRoot 'providers.example.json') -Destination (Join-Path $payloadDir 'providers.example.json')
    Copy-Item -LiteralPath (Join-Path $RepoRoot '.env.example') -Destination (Join-Path $payloadDir '.env.example')

    # Personal-data safety verification BEFORE archiving
    $forbiddenNames = @('.env', 'providers.json', 'remote-llm.json', 'route-validation.json', 'core-prompt.txt', 'modularchat.db', 'modularchat.db.vault', 'modularchat.db.key', 'jwt-secret', 'colab-llm-secrets.json')
    $allStaged = Get-ChildItem -LiteralPath $payloadDir -Recurse -File
    foreach ($f in $allStaged) {
        $lower = $f.Name.ToLowerInvariant()
        if ($forbiddenNames -contains $lower -or $lower.EndsWith('.vault') -or $lower.EndsWith('.key') -or $lower.EndsWith('.db') -or $lower.EndsWith('.sqlite')) {
            throw "SAFETY ABORT: Personal/sensitive file detected in installer staging: $($f.FullName)"
        }
    }

    # Pack deterministic gzip tar via Python tarfile (POSIX forward-slash paths)
    $pyPack = @"
import os, sys, tarfile
src_dir, out_file = sys.argv[1], sys.argv[2]
with tarfile.open(out_file, 'w:gz', compresslevel=9) as tf:
    for root, dirs, files in os.walk(src_dir):
        dirs.sort()
        files.sort()
        for name in files:
            full = os.path.join(root, name)
            rel = os.path.relpath(full, src_dir).replace('\\\\', '/')
            tf.add(full, arcname=rel, recursive=False)
"@
    $pyScript = Join-Path $stageRoot 'pack.py'
    [IO.File]::WriteAllText($pyScript, $pyPack, (New-Object System.Text.UTF8Encoding $false))
    & python $pyScript $payloadDir $payloadTarGz
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $payloadTarGz)) {
        throw "Failed to create payload.tar.gz (exit $LASTEXITCODE)"
    }
    $payloadMb = [Math]::Round((Get-Item -LiteralPath $payloadTarGz).Length / 1MB, 2)
    Write-Host "Payload archive built cleanly ($payloadMb MB, $($allStaged.Count) files, 0 personal files)." -ForegroundColor Green

    # 5. Build native Rust Windows Installer embedding payload.tar.gz
    Write-Host '[5/5] Building installer-rust -> ModularChat-5.1.3-Setup.exe (release)...' -ForegroundColor Cyan
    $installerManifest = Join-Path $RepoRoot 'installer-rust\Cargo.toml'
    Invoke-CargoWithMsvc -CargoArgs "build --release --manifest-path `"$installerManifest`"" -ExtraEnv @{ MC_INSTALLER_PAYLOAD = $payloadTarGz }

    $setupExe = Join-Path $RepoRoot 'installer-rust\target\release\ModularChatSetup.exe'
    if (-not (Test-Path -LiteralPath $setupExe)) {
        throw "Missing installer binary: $setupExe"
    }

    New-Item -ItemType Directory -Path $DistDir -Force | Out-Null
    Copy-Item -LiteralPath $launcherExe -Destination (Join-Path $DistDir 'ModularChat.exe') -Force
    Copy-Item -LiteralPath $setupExe -Destination (Join-Path $DistDir 'ModularChat-5.1.3-Setup.exe') -Force

    Write-Host ''
    Write-Host '=== ModularChat 5.1.3 Windows Release Artifacts ===' -ForegroundColor Green
    foreach ($outFile in @((Join-Path $DistDir 'ModularChat.exe'), (Join-Path $DistDir 'ModularChat-5.1.3-Setup.exe'))) {
        $item = Get-Item -LiteralPath $outFile
        $hash = (Get-FileHash -LiteralPath $outFile -Algorithm SHA256).Hash
        $sizeMb = [Math]::Round($item.Length / 1MB, 2)
        Write-Host ("  {0}  ({1} MB)  SHA256={2}" -f $item.FullName, $sizeMb, $hash)
    }
} finally {
    if (Test-Path -LiteralPath $stageRoot) {
        Remove-Item -LiteralPath $stageRoot -Recurse -Force -ErrorAction SilentlyContinue
    }
}
