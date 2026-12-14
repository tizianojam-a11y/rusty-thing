# Identifica la scheda: chip, flash, PSRAM (via esptool). Uso: .\tools\info.ps1 [COMx]
param([string]$Port = "")
$p = if ($Port) { "--port $Port" } else { "" }
Write-Host "== chip_id" -ForegroundColor Cyan
Invoke-Expression "esptool --chip esp32p4 $p chip_id"
Write-Host "== flash_id" -ForegroundColor Cyan
Invoke-Expression "esptool --chip esp32p4 $p flash_id"
Write-Host "== eFuse summary (prime righe)" -ForegroundColor Cyan
Invoke-Expression "espefuse --chip esp32p4 $p summary" | Select-Object -First 60
