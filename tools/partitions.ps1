# Estrae e stampa la tabella partizioni dal dump (offset 0x8000). Uso: .\tools\partitions.ps1
$bin = Join-Path $PSScriptRoot "..\factory\factory.bin"
$tmp = Join-Path $PSScriptRoot "..\factory\partitions.bin"
$fs = [System.IO.File]::OpenRead($bin); $fs.Seek(0x8000, 'Begin') | Out-Null
$buf = New-Object byte[] 0xC00; $fs.Read($buf, 0, $buf.Length) | Out-Null; $fs.Close()
[System.IO.File]::WriteAllBytes($tmp, $buf)
python -m esp_idf_part --help 2>$null
Write-Host "Tabella grezza salvata in factory\partitions.bin. Se hai ESP-IDF: python `$IDF_PATH/components/partition_table/gen_esp32part.py factory\partitions.bin"
