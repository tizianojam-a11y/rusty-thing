# Dump completo della flash di fabbrica (16 MB). Uso: .\tools\dump.ps1 [COMx]
param([string]$Port = "")
$p = if ($Port) { "--port $Port" } else { "" }
$out = Join-Path $PSScriptRoot "..\factory\factory.bin"
Write-Host "Dump della flash in $out (ci vogliono 2-4 minuti)..." -ForegroundColor Cyan
Invoke-Expression "python -m esptool --chip esp32p4 $p --baud 921600 read-flash 0 0x1000000 `"$out`""
Get-FileHash $out -Algorithm SHA256 | Tee-Object -FilePath (Join-Path $PSScriptRoot "..\factory\factory.sha256")
Write-Host "Fatto. Copia factory.bin anche su un secondo disco." -ForegroundColor Green
