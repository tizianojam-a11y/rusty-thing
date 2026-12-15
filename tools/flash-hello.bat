@echo off
REM Compila e flasha fw\hello, poi apre il monitor seriale. Chiudi con Ctrl+C.
setlocal
cd /d %~dp0\..\fw\hello
set PATH=%USERPROFILE%\.cargo\bin;%PATH%
set LOG=..\..\docs\hello-build.log
echo ==== build %date% %time% > %LOG%
cargo build --release >> %LOG% 2>&1
echo [build exit %errorlevel%] >> %LOG%
type %LOG%
espflash flash --chip esp32p4 --monitor target\riscv32imafc-unknown-none-elf\release\rusty-hello
pause
