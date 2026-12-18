/* Come `apps.x`, per l'avvio dal PC: la flash non c'è, e i programmi delle app stanno in fondo alla PSRAM. Sotto di loro
   comincia la memoria che il sistema distribuisce (`vendor/esp-hal/src/psram/usb_boot.rs`).
   Primi, attaccati a quella memoria, i programmi grandi: copiati sulla microSD, il loro posto va alle app (`programs.rs`). */
MEMORY
{
    APPS_PSRAM : ORIGIN = 0x49480000, LENGTH = 0x4A000000 - 0x49480000
}

SECTIONS
{
  .apps : ALIGN(64)
  {
    _apps_start = ABSOLUTE(.);
    *(.apps.card .apps.card.*)
    . = ALIGN(128);
    _apps_card_end = ABSOLUTE(.);
    *(.apps .apps.*)
    . = ALIGN(4);
    _apps_end = ABSOLUTE(.);
  } > APPS_PSRAM
}
INSERT AFTER .init.rust;

_usb_boot_top = ORIGIN(APPS_PSRAM);
_usb_boot_end = ORIGIN(APPS_PSRAM);
EXTERN(_usb_boot_entry);
