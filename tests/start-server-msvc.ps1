# Teste de regressao: Find-MsvcDevCmd em start-server.ps1 ignora pastas MSVC incompletas (stub) e escolhe o toolset mais recente com link.exe
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$scriptPath = Join-Path $root 'start-server.ps1'

$tokens = $null
$parseErrors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile($scriptPath, [ref]$tokens, [ref]$parseErrors)
if ($parseErrors.Count -gt 0) {
    throw "Erro de sintaxe em start-server.ps1: $($parseErrors[0].Message)"
}

$funcAst = $ast.Find({ param($node) $node -is [Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq 'Find-MsvcDevCmd' }, $true)
if (-not $funcAst) { throw 'Funcao Find-MsvcDevCmd nao encontrada em start-server.ps1.' }
Invoke-Expression $funcAst.Extent.Text

$tmp = Join-Path ([IO.Path]::GetTempPath()) ("mc-msvc-test-" + [guid]::NewGuid().ToString('N'))
try {
    # Simula VS 2026 com 14.51.36231 incompleto (somente Auxiliary) e 14.50.35717 completo (com link.exe)
    $vsRoot = Join-Path $tmp 'VS18\Community'
    $vsDevCmd = Join-Path $vsRoot 'Common7\Tools\VsDevCmd.bat'
    $stubAux = Join-Path $vsRoot 'VC\Tools\MSVC\14.51.36231\Auxiliary'
    $validBin = Join-Path $vsRoot 'VC\Tools\MSVC\14.50.35717\bin\Hostx64\x64'
    $olderBin = Join-Path $vsRoot 'VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64'

    New-Item -ItemType Directory -Path (Split-Path $vsDevCmd), $stubAux, $validBin, $olderBin -Force | Out-Null
    Set-Content -LiteralPath $vsDevCmd -Value '@echo off' -Encoding Ascii
    Set-Content -LiteralPath (Join-Path $stubAux 'Microsoft.VC.ServicingVersion.props') -Value '<Project />' -Encoding Ascii
    Set-Content -LiteralPath (Join-Path $validBin 'link.exe') -Value '' -Encoding Ascii
    Set-Content -LiteralPath (Join-Path $olderBin 'link.exe') -Value '' -Encoding Ascii

    # Mock de Get-Command para simular link.exe ausente no PATH (ou link.exe do Git, nao MSVC)
    $mockLinkerSource = $null
    function Get-Command {
        param($Name, $ErrorAction)
        if ($Name -eq 'link.exe' -and $mockLinkerSource) {
            return [pscustomobject]@{ Source = $mockLinkerSource }
        }
        return $null
    }

    # Cenario 1: sem link.exe no PATH -> ignora 14.51.36231 (stub) e escolhe 14.50.35717 (mais novo valido)
    $res = Find-MsvcDevCmd -VsRoots @($vsRoot)
    if (-not $res) { throw 'Find-MsvcDevCmd retornou $null quando havia toolset 14.50.35717 valido.' }
    if ($res.Version -ne '14.50.35717') { throw "Esperava 14.50.35717 (ignorando stub 14.51.36231), obteve: $($res.Version)" }
    if ($res.VsDevCmd -ne $vsDevCmd) { throw "VsDevCmd inesperado: $($res.VsDevCmd)" }

    # Cenario 2: link.exe do Git no PATH nao pode impedir a deteccao do MSVC
    $mockLinkerSource = 'C:\Program Files\Git\usr\bin\link.exe'
    $resGit = Find-MsvcDevCmd -VsRoots @($vsRoot)
    if (-not $resGit -or $resGit.Version -ne '14.50.35717') { throw 'link.exe do Git no PATH causou falso positivo.' }

    # Cenario 3: link.exe do MSVC ja no PATH -> retorna $null (nao reinvoca VsDevCmd)
    $mockLinkerSource = 'C:\Program Files\Microsoft Visual Studio\18\Community\VC\Tools\MSVC\14.50.35717\bin\Hostx64\x64\link.exe'
    $resActive = Find-MsvcDevCmd -VsRoots @($vsRoot)
    if ($null -ne $resActive) { throw 'Find-MsvcDevCmd deveria retornar $null quando link.exe do MSVC ja esta no PATH.' }

    # Cenario 4: somente pasta stub sem link.exe -> retorna $null
    $mockLinkerSource = $null
    $stubOnlyRoot = Join-Path $tmp 'VSStubOnly'
    New-Item -ItemType Directory -Path (Join-Path $stubOnlyRoot 'Common7\Tools'), (Join-Path $stubOnlyRoot 'VC\Tools\MSVC\14.51.36231\Auxiliary') -Force | Out-Null
    Set-Content -LiteralPath (Join-Path $stubOnlyRoot 'Common7\Tools\VsDevCmd.bat') -Value '@echo off' -Encoding Ascii
    $resStub = Find-MsvcDevCmd -VsRoots @($stubOnlyRoot)
    if ($null -ne $resStub) { throw 'Find-MsvcDevCmd deveria retornar $null quando so existe pasta stub sem link.exe.' }

    Write-Output 'MSVC start-server tests passed.'
} finally {
    if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue }
}
