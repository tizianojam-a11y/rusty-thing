/* I programmi delle app restano nella flash: in PSRAM toglierebbero memoria a tutte, anche da chiuse.

   Il programma d'avvio accetta due soli segmenti mappati, e uno è il codice d'avvio di esp-hal, che gira dalla flash: i
   programmi gli vanno in coda. Chi prepara l'immagine unisce solo sezioni senza buchi: al buco pensa `.apps_merge`. */
MEMORY
{
    APPS_FLASH : ORIGIN = 0x40000020, LENGTH = 0x1000000 - 0x20
}

SECTIONS
{
  .apps_merge ADDR(.init.rust) + SIZEOF(.init.rust) : ALIGN(4)
  {
    . = ALIGN(ALIGNOF(.apps));
  } > APPS_FLASH

  .apps : ALIGN(64)
  {
    _apps_start = ABSOLUTE(.);
    *(.apps .apps.*)
    . = ALIGN(4);
    _apps_end = ABSOLUTE(.);
  } > APPS_FLASH
}
INSERT AFTER .init.rust;
