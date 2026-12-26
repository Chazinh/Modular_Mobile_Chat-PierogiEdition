@echo off
chcp 65001 >nul
title ModularChat server
cd /d "%~dp0"
echo ModularChat server
echo.

rem Encerra instancias anteriores do servidor em segundo plano antes de iniciar
taskkill /f /im modularchat-server.exe >nul 2>&1

set "ARGS=%*"

rem Atalhos rapidos passados pela linha de comando
if "%~1"=="2" set "ARGS=-With9Router"
if "%~1"=="1" set "ARGS="
if /i "%~1"=="9router" set "ARGS=-With9Router"
if /i "%~1"=="-9router" set "ARGS=-With9Router"
if /i "%~1"=="--9router" set "ARGS=-With9Router"
if /i "%~1"=="/9router" set "ARGS=-With9Router"
if /i "%~1"=="-with9router" set "ARGS=-With9Router"
if "%~1"=="3" set "ARGS=-AntigravityLogin"
if /i "%~1"=="login" set "ARGS=-AntigravityLogin"
if /i "%~1"=="-login" set "ARGS=-AntigravityLogin"
if /i "%~1"=="--login" set "ARGS=-AntigravityLogin"
if "%~1"=="4" set "ARGS=-AntigravityLogout"
if /i "%~1"=="logout" set "ARGS=-AntigravityLogout"
if /i "%~1"=="-logout" set "ARGS=-AntigravityLogout"
if /i "%~1"=="--logout" set "ARGS=-AntigravityLogout"

rem Menu interativo apenas quando executado sem nenhum argumento (ex: duplo clique)
if "%~1"=="" (
    echo Opcoes de inicializacao:
    echo   [1] Iniciar somente ModularChat
    echo   [2] Iniciar ModularChat + 9Router
    echo   [3] Conectar conta Google ^(Gemini Helium / Antigravity^) e iniciar
    echo   [4] Desconectar conta Google ^(Gemini Helium / Antigravity^)
    echo.
    choice /c 1234 /t 5 /d 1 /m "Selecione uma opcao (padrao [1] em 5s): "
    if errorlevel 4 (
        set "ARGS=-AntigravityLogout"
    ) else if errorlevel 3 (
        set "ARGS=-AntigravityLogin"
    ) else if errorlevel 2 (
        set "ARGS=-With9Router"
    )
    echo.
)

powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0start-server.ps1" %ARGS%
set "EXITCODE=%errorlevel%"
echo.
if %EXITCODE% neq 0 (
    echo The server stopped with code %EXITCODE%. See the log above; your data was preserved.
) else (
    echo The server was stopped.
)
echo.
pause
