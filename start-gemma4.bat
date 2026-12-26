@echo off
chcp 65001 >nul
title ModularChat - Gemma 4 31B (Colab L4)
cd /d "%~dp0"
echo ModularChat - Gemma 4 31B (Colab L4)
echo.

set "ARGS=%*"

rem Atalhos rapidos passados pela linha de comando
if "%~1"=="1" set "ARGS=-KeepAlive"
if "%~1"=="2" set "ARGS=-Stop"
if "%~1"=="3" set "ARGS=-Status"
if "%~1"=="4" set "ARGS=-SwitchAccount"
if /i "%~1"=="start" set "ARGS=-KeepAlive"
if /i "%~1"=="stop" set "ARGS=-Stop"
if /i "%~1"=="-stop" set "ARGS=-Stop"
if /i "%~1"=="--stop" set "ARGS=-Stop"
if /i "%~1"=="parar" set "ARGS=-Stop"
if /i "%~1"=="status" set "ARGS=-Status"
if /i "%~1"=="-status" set "ARGS=-Status"
if /i "%~1"=="--status" set "ARGS=-Status"
if /i "%~1"=="login" set "ARGS=-SwitchAccount"
if /i "%~1"=="logout" set "ARGS=-SwitchAccount"
if /i "%~1"=="conta" set "ARGS=-SwitchAccount"
if /i "%~1"=="account" set "ARGS=-SwitchAccount"
if /i "%~1"=="-switchaccount" set "ARGS=-SwitchAccount"
if /i "%~1"=="--switch-account" set "ARGS=-SwitchAccount"

rem Menu interativo apenas quando executado sem nenhum argumento (ex: duplo clique)
if "%~1"=="" (
    echo Opcoes de inicializacao:
    echo   [1] Iniciar / manter ativo Gemma 4 31B ^(Colab L4 + keep-alive^)
    echo   [2] Encerrar sessao Colab L4 ^(parar gasto de compute units^)
    echo   [3] Ver status da sessao, compute units e /health
    echo   [4] Trocar conta Google Colab ^(logout + novo login^)
    echo.
    choice /c 1234 /t 8 /d 1 /m "Selecione uma opcao (padrao [1] em 8s): "
    if errorlevel 4 (
        set "ARGS=-SwitchAccount"
    ) else if errorlevel 3 (
        set "ARGS=-Status"
    ) else if errorlevel 2 (
        set "ARGS=-Stop"
    ) else (
        set "ARGS=-KeepAlive"
    )
    echo.
)

powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\start-colab-gemma4.ps1" %ARGS%
set "EXITCODE=%errorlevel%"
echo.
if %EXITCODE% neq 0 (
    echo Operacao encerrada com codigo %EXITCODE%. Confira a saida acima.
) else (
    echo Concluido.
)
echo.
pause
