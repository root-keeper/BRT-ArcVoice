@echo off
chcp 65001 >nul
echo Остановка фонового процесса голосового ввода...
powershell -Command "Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -like '*voice_typing.py*' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force }"
echo Процесс остановлен.
timeout /t 2 >nul
