@echo off
REM Rusty-thing - giorno 1 in un colpo solo. Doppio click. Output anche in docs\day1-run.log
setlocal
cd /d %~dp0\..
set LOG=docs\day1-run.log
echo ==== rusty-thing day1 %date% %time% > %LOG%
call :step "1/6 rustup" "winget install --id Rustlang.Rustup -e --accept-source-agreements --accept-package-agreements --silent"
set PATH=%USERPROFILE%\.cargo\bin;%PATH%
call :step "2/6 target riscv32imafc" "rustup target add riscv32imafc-unknown-none-elf"
call :step "3/6 espflash (ci vuole qualche minuto)" "cargo install espflash --locked"
call :step "4/6 esptool" "python -m pip install --upgrade esptool"
call :step "5/6 info scheda" "python -m esptool --chip esp32p4 chip-id"
call :step "5/6 flash_id" "python -m esptool --chip esp32p4 flash-id"
if not exist factory\factory.bin (
  call :step "6/6 dump flash di fabbrica (16 MB, 2-4 minuti)" "python -m esptool --chip esp32p4 --baud 921600 read-flash 0 0x1000000 factory\factory.bin"
) else (
  echo factory.bin gia presente, salto il dump >> %LOG%
)
echo. >> %LOG%
echo ==== FINE SETUP. Se tutto ok, lancia tools\flash-hello.bat >> %LOG%
echo.
echo Finito. Log in docs\day1-run.log
pause
exit /b 0

:step
echo. >> %LOG%
echo ---- %~1 >> %LOG%
echo [%time%] %~1
%~2 >> %LOG% 2>&1
echo [exit %errorlevel%] >> %LOG%
exit /b 0
