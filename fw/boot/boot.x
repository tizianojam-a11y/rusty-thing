/* Sopra comincia la scrivania: `DESK` in `crates/rusty-boot`. */
_usb_boot_top = 0x48800000;
/* Il DMA la usa: senza, esp-hal la rifiuterebbe. */
_usb_boot_end = 0x4A000000;
EXTERN(_usb_boot_entry);
EXTERN(_hop);
/* Da qui in su c'è la copia che arriva dalla flash: la sposta al suo posto `_hop`. */
ASSERT(_stack_end_cpu0 <= 0x4FF80000, "il programma d'avvio occupa troppa RAM interna");
