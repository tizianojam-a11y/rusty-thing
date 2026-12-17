/* Le app non risalgono mai la pila: chi cade si chiude. Le tabelle per farlo sarebbero solo peso. */
SECTIONS
{
  /DISCARD/ : { *(.eh_frame) *(.eh_frame_hdr) }
}
INSERT AFTER .text;
