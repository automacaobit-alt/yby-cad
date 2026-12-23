@echo off
rem Abre o YBY CAD com configuracoes proprias, separadas do SolidCraft instalado.
set "D=%~dp0dados-teste"
set "SOLIDCRAFT_SETTINGS_DIR=%D%\settings"
set "SOLIDCRAFT_RECOVERY_DIR=%D%\recovery"
set "SOLIDCRAFT_CRASH_DIR=%D%\crash"
set "SOLIDCRAFT_CONTROL_DIR=%D%\control"
set "SOLIDCRAFT_NO_TELEMETRY=1"
set "SOLIDCRAFT_UPDATE_CHECK=0"
set "SOLIDCRAFT_GPU_PROBE_TIMEOUT_MS=30000"
start "" "%D%\programa\solidcraft.exe" --new-instance