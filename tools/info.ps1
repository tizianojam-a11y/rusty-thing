# Identifica la scheda: chip, flash, PSRAM (via esptool). Uso: .\tools\info.ps1 [COMx]
param([string]$Port = "")
$p = if ($Port) { "--port $Port" } else { "" }
Write-Host "== chip-id" -ForegroundColor Cyan
Invoke-Expression "python -m esptool --chip esp32p4 $p chip-id"
Write-Host "== flash-id" -ForegroundColor Cyan
Invoke-Expression "python -m esptool --chip esp32p4 $p flash-id"
Write-Host "== eFuse summary (prime righe)" -ForegroundColor Cyan
Invoke-Expression "python -m espefuse --chip esp32p4 $p summary" | Select-Object -First 60
