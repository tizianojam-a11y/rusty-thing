//! Il patto tra il sistema e le app.
//!
//! Un'app è codice nativo nel livello utente: vede la sua memoria e i framebuffer, e chiede tutto il resto con `ecall`,
//! il numero della chiamata in `a7` e fino a sei valori in `a0`-`a5`. La risposta è in `a0`, e in `a1` se ne servono due.
//! Per l'app è una chiamata di funzione C: i registri vettoriali e i cicli hardware non sopravvivono.
//!
//! # Regole
//! - **Un numero non cambia mai significato.** Una chiamata nuova si aggiunge in fondo, e [`VERSION`] sale di uno.
//! - Un'app fatta per la versione N gira su ogni sistema dalla N in poi.
//! - Le strutture crescono solo in fondo: chi le riempie scrive al massimo quanto chi le legge conosce.
//! - Ogni puntatore si controlla contro la memoria dell'app: quelli sbagliati danno [`Error::Pointer`], mai un danno.

#![no_std]

/// Cresce a ogni aggiunta. 1: schermo, fili, dita. 2: i file della microSD. 3: aprire un file con un'altra app. 4: internet,
/// numeri a caso, l'ora, e ciò che l'app vuole ritrovare. 5: le foto JPEG sciolte dal chip. 10: le sette lingue
/// ([`Start::language`]). 11: il suono ([`call::SOUND`]). 12: il microfono e il nastro ([`sound::LISTEN`], [`sound::TAPE`]).
/// 13: i video ([`call::VIDEO`]). 14: disegnarci sopra ([`call::UNDER`]). 15: quadri già in RGB565 ([`video::POINTS`]).
pub const VERSION: u32 = 15;

/// I numeri delle chiamate.
pub mod call {
    /// `(codice)`. Non torna. Chiude l'app, anche se la chiama il secondo filo.
    pub const EXIT: u32 = 0;
    /// `(testo, lunghezza)`. Una riga nel registro del sistema, UTF-8, al massimo 256 byte.
    pub const LOG: u32 = 1;
    /// `() -> (bassi, alti)`. Microsecondi dall'accensione.
    pub const NOW: u32 = 2;
    /// `(bassi, alti)`. Ferma questo filo finché qualcuno lo sveglia, c'è un tocco nuovo (solo il primo filo) o arriva
    /// quell'istante. Una sveglia arrivata prima non si perde: si torna subito. Può svegliarsi anche senza motivo.
    pub const PARK: u32 = 3;
    /// `(filo)`. Sveglia il filo 0 o 1.
    pub const UNPARK: u32 = 4;
    /// `(funzione, valore)`. Fa partire il secondo filo, sull'altro core, con una pila sua. Uno solo, e non finisce: se la
    /// funzione torna è un errore.
    pub const THREAD: u32 = 5;
    /// `(dove, byte)`. Riempie una [`Input`](super::Input).
    pub const INPUT: u32 = 6;
    /// `(a, da, byte)`. Copia col DMA, mentre il filo fa altro: indirizzi e lunghezza multipli di 64, al massimo
    /// [`ROOM`](super::ROOM)` / 2` byte. Prima aspetta la copia precedente di questo filo.
    pub const COPY: u32 = 7;
    /// `()`. Aspetta la copia di questo filo.
    pub const SYNC: u32 = 8;
    /// `() -> indice`. Manda a schermo il framebuffer appena disegnato, al prossimo quadro del pannello, e dice in quale
    /// disegnare adesso. Aspetta solo se non ce n'è uno libero.
    pub const SHOW: u32 = 9;
    /// `(richiesta, byte)`. Comincia un'operazione sui file, descritta da una [`Request`](super::file::Request), e torna
    /// subito. Una per volta: la memoria indicata resta impegnata finché [`FILED`] non dà la risposta, che sveglia il primo
    /// filo. La vuole il permesso `card = yes` nella scheda dell'app. Solo il primo filo.
    pub const FILE: u32 = 10;
    /// `(dove, byte)`. La risposta all'ultima [`FILE`], una [`Answer`](super::file::Answer); [`Error::Busy`](super::Error)
    /// se non è ancora pronta o se non c'era niente da aspettare.
    pub const FILED: u32 = 11;
    /// `(percorso, byte, dove, byte) -> byte`. Come si chiama l'app che apre questo file, in UTF-8;
    /// [`Error::NotFound`](super::Error) se non ce n'è una. Solo il primo filo.
    pub const OPENER: u32 = 12;
    /// `(percorso, byte, stato, byte)`. Passa la mano: questa app finisce, e il file lo apre chi sa farlo. Quando l'utente esce
    /// da lì questa riparte, e ritrova lo stato, al massimo [`STATE`](super::STATE) byte, in [`Start`](super::Start). Torna
    /// solo se non si può. La vuole il permesso `card = yes`. Solo il primo filo.
    pub const HAND: u32 = 13;
    /// `(dove, byte)`. Numeri imprevedibili, dal generatore del chip. Al massimo 256 byte.
    pub const RANDOM: u32 = 14;
    /// `(dove)`. L'ora universale in microsecondi dal 1970, 8 byte. [`Error::NotFound`](super::Error) se non si sa ancora.
    pub const CLOCK: u32 = 15;
    /// `(nome, byte, porta) -> presa`. Comincia un collegamento TCP e torna subito. Ce ne sono [`SOCKETS`](super::SOCKETS).
    /// La vuole, come le altre sulle prese, il permesso `net = yes`. Solo il primo filo, che ogni novità sveglia.
    pub const CONNECT: u32 = 16;
    /// `(presa, da, byte) -> byte`. Quanti ne ha presi: zero se non c'è posto o se non è ancora collegata. Se non può più,
    /// dice com'è andata: `NotFound` il nome non esiste, `Refused` nessuno risponde, `Over` l'altra parte ha chiuso, `Gone`
    /// si è persa la rete.
    pub const SEND: u32 = 17;
    /// `(presa, a, byte) -> byte`. Ciò che è arrivato, zero se per ora niente. Gli errori di [`SEND`], dopo l'ultimo byte.
    pub const RECV: u32 = 18;
    /// `(presa)`. Spedisce ciò che resta e chiude. Il numero non vale più.
    pub const HANG_UP: u32 = 19;
    /// `(dove, byte)`. Affida al sistema ciò che l'app vuole ritrovare la prossima volta, al massimo [`KEPT`](super::KEPT)
    /// byte, al posto di ciò che c'era. Zero byte: dimentica. Ci mette un decimo di secondo. Solo il primo filo.
    pub const KEEP: u32 = 20;
    /// `(dove, byte) -> byte`. Ciò che aveva affidato. [`Error::NotFound`](super::Error) se niente. Solo il primo filo.
    pub const KEPT: u32 = 21;
    /// `(dove, byte) -> (righe, passo)`. Il chip comincia a sciogliere un JPEG, descritto da un [`Plan`](super::jpeg::Plan).
    /// Le righe vanno a fasce di `righe` nella memoria `bands`, la prima all'inizio, la seconda dopo `passo` byte, la terza di
    /// nuovo all'inizio. `(0, 0)` smette. [`Error::Busy`](super::Error) se il decodificatore ce l'ha l'altro filo.
    pub const JPEG: u32 = 22;
    /// `() -> righe`. Aspetta la prossima fascia e dice quante righe ha, zero quando sono finite. Quella di prima torna al chip,
    /// che intanto riempie. [`Error::Device`](super::Error) se il file è rovinato.
    pub const BAND: u32 = 23;
    /// `(x, y, modo) -> stato`. Accende la camera e ne mette l'anteprima, [`camera::PREVIEW`](super::camera::PREVIEW), in
    /// `(x, y)` di ogni quadro che l'app manda a schermo: l'app lascia libero quel rettangolo. `modo` è fatto di
    /// [`camera::ON`](super::camera::ON) e [`camera::MIRROR`](super::camera::MIRROR); senza `ON` la spegne. Dice
    /// [`camera::LIVE`](super::camera::LIVE) quando l'immagine è pronta, zero mentre si accende;
    /// [`Error::Gone`](super::Error) se la camera non risponde. Vuole il permesso `camera = yes`. Dalla versione 9.
    pub const CAMERA: u32 = 24;
    /// `(dove, byte, qualità) -> byte`. Aspetta il prossimo quadro intero della camera, [`camera::WIDTH`](super::camera::WIDTH)
    /// × [`camera::HEIGHT`](super::camera::HEIGHT), e lo comprime in JPEG col chip, qualità da 1 a 100. `dove` e `byte` multipli
    /// di 128. [`Error::Full`](super::Error) se non ci sta, [`Error::Busy`](super::Error) se la camera è spenta o il chip
    /// JPEG è occupato. L'immagine non è specchiata. Dalla versione 9.
    pub const SNAP: u32 = 25;
    /// `(operazione, a, b) -> valore`. Il suono dell'app: lo suona il sistema, col suo sintetizzatore, insieme ai suoi, e va
    /// alla cassa e alla trasmissione. Le operazioni sono in [`sound`](super::sound). Tutti e due i fili. Dalla versione 11.
    pub const SOUND: u32 = 26;
    /// `(dove, byte)`. Mette a schermo un quadro di un video, descritto da un [`Plan`](super::video::Plan): lo converte in
    /// RGB565 e lo ingrandisce il PPA, il circuito dei punti, mentre l'app va avanti. Il rettangolo va nel framebuffer in
    /// cui l'app disegna, sopra a ciò che c'è già: prima si disegna, poi si chiama. I byte del quadro non si toccano fino
    /// al prossimo [`SHOW`], che aspetta il PPA; un secondo quadro prima di `SHOW` aspetta il primo.
    /// [`Error::Value`](super::Error) per misure dispari o fuori dallo schermo, [`Error::Pointer`](super::Error) se i byte
    /// non sono righe di cache intere. Solo il primo filo. Dalla versione 13.
    pub const VIDEO: u32 = 27;
    /// `(dove, byte)`. Aspetta il PPA, e poi fa vedere alla CPU ciò che c'è davvero in un pezzo del framebuffer in cui l'app
    /// disegna, fatto di righe di cache intere (128 byte): lì scrivono solo i DMA, e la cache può ricordare altro. Serve a chi
    /// disegna sopra un video. Solo il primo filo. Dalla versione 14.
    pub const UNDER: u32 = 28;
}

/// Le operazioni di [`call::SOUND`]. L'app consegna una volta la sua banca, effetti e brani nel formato di
/// `rusty_audio::bank`, e poi li chiama per numero: pochi millisecondi fra la richiesta e la cassa. Quando l'app si chiude,
/// i suoi suoni si spengono col loro rilascio.
pub mod sound {
    /// `(dove, byte) -> effetti + brani × 65536`. La banca dei suoni, al posto di quella di prima, al più [`MOST`] byte.
    /// [`Error::Format`](super::Error) se i byte sono sbagliati: allora la banca è vuota.
    pub const BANK: u32 = 0;
    /// `(effetto, come)`. Suona un effetto della banca; `come` lo fa [`play`]. Un numero che non c'è non suona.
    pub const EFFECT: u32 = 1;
    /// `(brano)`. Suona un brano della banca, in giro, al posto di quello di prima; [`NONE`] lo ferma.
    pub const MUSIC: u32 = 2;
    /// `(brano)`. Suona un brano della banca una volta sola, una sigla, al posto di quello di prima.
    pub const JINGLE: u32 = 3;
    /// `(livello)`. Quanti strati del brano si sentono, da 0 a 2: cambia all'inizio della battuta dopo.
    pub const INTENSITY: u32 = 4;
    /// `(suono, come)`. Un suono del sistema, numerato come `rusty_audio::sounds::Cue`: il tocco, il tasto, il cestino, lo
    /// scatto... Così tutte le app suonano uguali per le stesse cose, senza portarseli nella banca.
    pub const SYSTEM: u32 = 5;
    /// `(acceso)`. Il microfono, per le app col permesso `mic = yes`: 1 lo accende, 0 lo spegne. Accendendo, ciò che si
    /// era sentito prima si butta. Si spegne da sé quando l'app si chiude.
    pub const LISTEN: u32 = 6;
    /// `(dove, campioni) -> presi`. I campioni sentiti dall'ultima volta, mono a 48 kHz, al più `campioni`. Il sistema ne
    /// tiene due secondi: chi aspetta di più perde i più vecchi.
    pub const HEARD: u32 = 7;
    /// `() -> picco`. Il picco del microfono negli ultimi 5 ms, da 0 a 32767.
    pub const LEVEL: u32 = 8;
    /// `(dove, campioni) -> messi`. Campioni da suonare così come sono, mono a 48 kHz, in coda a quelli di prima; il
    /// sistema ne tiene un secondo e prende quelli che ci stanno.
    pub const TAPE: u32 = 9;
    /// `() -> campioni`. Quanti campioni del nastro sono ancora da suonare.
    pub const TAPE_LEFT: u32 = 10;
    /// `()`. Il nastro si ferma: ciò che resta in coda si butta.
    pub const TAPE_STOP: u32 = 11;
    /// `(dove, valori) -> presi`. Come [`TAPE`], ma stereo: sinistro e destro alternati. `valori` è pari, e così quanti
    /// ne prende; [`TAPE_LEFT`] conta le coppie.
    pub const TAPE_STEREO: u32 = 12;
    /// Nessun brano.
    pub const NONE: u32 = u32::MAX;
    /// La banca più grande.
    pub const MOST: u32 = 128 * 1024;

    /// Come suona un effetto questa volta, in una parola: volume (128 com'è scritto, 255 quasi il doppio), posizione (da -127
    /// a sinistra a 127 a destra), e quarti di semitono in su o in giù.
    pub const fn play(volume: u8, pan: i8, quarters: i8) -> u32 {
        volume as u32 | (pan as u8 as u32) << 8 | (quarters as u8 as u32) << 16
    }

    /// Le tre parti di [`play`].
    pub const fn unplay(word: u32) -> (u8, i8, i8) {
        (word as u8, (word >> 8) as u8 as i8, (word >> 16) as u8 as i8)
    }
}

/// La camera, per le app che hanno il permesso.
pub mod camera {
    /// Il quadro intero di [`SNAP`](super::call::SNAP).
    pub const WIDTH: u32 = 1288;
    pub const HEIGHT: u32 = 728;
    /// L'anteprima che il sistema mette nello schermo dell'app.
    pub const PREVIEW: (u32, u32) = (644, 364);
    pub const ON: u32 = 1;
    /// L'anteprima come in uno specchio: per chi si guarda.
    pub const MIRROR: u32 = 2;
    /// La camera dà già l'immagine.
    pub const LIVE: u32 = 1;
}

/// I quadri dei video, che il sistema mette a schermo col PPA: [`call::VIDEO`].
///
/// Il formato è YUV 4:2:0 come lo legge il PPA (`OUYY_EVYY` di ESP-IDF): ogni riga ha, per ogni coppia di punti, un
/// colore e poi le due luminosità. Sulle righe pari il colore è il blu (U, Cb), sulle dispari il rosso (V, Cr), e
/// tutti e due valgono per il quadratino di 2 × 2 punti: `U Y Y U Y Y …`, poi `V Y Y V Y Y …`.
pub mod video {
    use super::Span;

    /// Un quadro per [`VIDEO`](super::call::VIDEO). Tutte le misure sono pari.
    #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
    #[repr(C)]
    pub struct Plan {
        /// I byte, righe di [`row`] byte una dopo l'altra: inizio e lunghezza multipli di 128.
        pub data: Span,
        /// Il quadro in memoria.
        pub width: u16,
        pub height: u16,
        /// Il rettangolo da mostrare: `x`, `y`, larghezza, altezza.
        pub crop: [u16; 4],
        /// Dove va l'angolo in alto a sinistra, nello schermo.
        pub at: [u16; 2],
        /// Quanto ingrandire, in sedicesimi, in larghezza e in altezza: 16 lascia com'è, 24 è una volta e mezza. Da 16 a
        /// 4095; con [`POINTS`] anche meno di 16, che rimpicciolisce.
        pub scale: [u16; 2],
        /// [`BT709`] e [`FULL`], o [`POINTS`].
        pub colors: u32,
    }

    /// Le formule dei colori dell'alta definizione (BT.709), al posto di quelle della definizione normale (BT.601).
    pub const BT709: u32 = 1;
    /// Luminosità da 0 a 255, al posto di 16..235 della televisione.
    pub const FULL: u32 = 2;
    /// Il quadro è già fatto di punti RGB565, come quelli che scioglie il chip JPEG: righe di `width` × 2 byte.
    pub const POINTS: u32 = 4;

    /// I byte di una riga di `width` punti.
    pub const fn row(width: usize) -> usize {
        width * 3 / 2
    }

    /// Come [`row`], secondo i `colors` del [`Plan`].
    pub const fn line(width: usize, colors: u32) -> usize {
        if colors & POINTS != 0 { width * 2 } else { row(width) }
    }

    /// La scala più piccola, secondo i `colors` del [`Plan`].
    pub const fn least(colors: u32) -> u32 {
        if colors & POINTS != 0 { 1 } else { 16 }
    }

    /// I punti che diventano `size` punti ingranditi di `scale` sedicesimi.
    pub const fn scaled(size: u32, scale: u32) -> u32 {
        size * scale / 16
    }

    /// La scala più grande, in sedicesimi, con cui `width` × `height` sta in `room`, senza deformare.
    pub const fn fit(width: u32, height: u32, room: (u32, u32)) -> u32 {
        let (x, y) = (room.0 * 16 / width, room.1 * 16 / height);
        if x < y { x } else { y }
    }
}

/// Le foto JPEG, che il chip scioglie da solo. Intestazioni e tabelle le legge l'app: il sistema controlla solo le misure.
pub mod jpeg {
    use super::Span;

    /// 4:4:4, 4:2:2, 4:2:0, e un solo colore.
    pub const FULL: u8 = 0;
    pub const HALF: u8 = 1;
    pub const QUARTER: u8 = 2;
    pub const GRAY: u8 = 3;

    /// Il lato più grande.
    pub const MOST: u32 = 0x3FFF;

    /// I punti che copre insieme un quadretto di ogni colore: in larghezza e in altezza.
    pub const fn unit(sampling: u8) -> (u32, u32) {
        match sampling {
            HALF => (16, 8),
            QUARTER => (16, 16),
            _ => (8, 8),
        }
    }

    /// Una tabella di Huffman come la vuole il chip: per ogni lunghezza quanti codici ci sono fin lì, e il più piccolo
    /// allineato in alto a 16 bit, o 0xFFFF se non ce ne sono.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    #[repr(C)]
    pub struct Codes {
        pub total: [u16; 16],
        pub least: [u16; 16],
        pub values: [u8; 256],
    }

    /// Un colore: il suo nome, quanti quadretti per unità in orizzontale e in verticale, e la sua tabella in `quant`.
    #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
    #[repr(C)]
    pub struct Part {
        pub id: u8,
        pub h: u8,
        pub v: u8,
        pub quant: u8,
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    #[repr(C)]
    pub struct Plan {
        /// Dal segno SOS in poi.
        pub data: Span,
        /// Dove vanno le due fasce, multipli di 128. Le righe sono larghe un numero intero di unità, in RGB565, o un byte per
        /// punto se è grigia.
        pub bands: Span,
        /// I punti veri.
        pub width: u16,
        pub height: u16,
        /// Ogni quante unità si riparte puliti, o zero.
        pub restart: u16,
        pub sampling: u8,
        pub zero: u8,
        pub parts: [Part; 3],
        /// Le tabelle dei quadretti, riga per riga.
        pub quant: [[u8; 64]; 4],
        /// Continue 0 e 1, alternate 0 e 1.
        pub codes: [Codes; 4],
    }

    impl Plan {
        /// Quanto è larga una riga e quante ne escono, a unità intere.
        pub const fn whole(&self) -> (u32, u32) {
            let (w, h) = unit(self.sampling);
            ((self.width as u32).next_multiple_of(w), (self.height as u32).next_multiple_of(h))
        }

        /// Byte di una riga.
        pub const fn line(&self) -> u32 {
            self.whole().0 * if self.sampling == GRAY { 1 } else { 2 }
        }
    }
}

/// I file della microSD.
///
/// Un percorso comincia col numero del volume, da 1: `1/foto/mare.jpg`. Quasi tutte le schede ne hanno uno solo. I nomi si
/// separano con `/`, sono in UTF-8, e maiuscole e minuscole sono la stessa cosa.
///
/// Un file si scrive in tre tempi, `CREATE`, `WRITE` quante volte serve e `COMMIT`: finché non c'è il terzo non compare, e
/// quello che c'era prima resta intero anche se manca la corrente.
pub mod file {
    use super::Span;

    /// Il byte di `data` in una richiesta, al massimo. Per leggere, `data` comincia e finisce a multipli di 64.
    pub const MOST: u32 = 256 * 1024;
    /// Byte di un percorso, al massimo.
    pub const PATH: usize = 1024;

    /// Com'è la scheda. `value`: un numero che cambia quando la tolgono o ne mettono un'altra; `flags`: quanti volumi ha;
    /// `size`: quanto è grande. [`Error::Gone`](super::Error) se non c'è.
    pub const CARD: u32 = 0;
    /// Il volume numero `file`, da 1. `size`: quanto contiene; `flags`: [`WRITABLE`]; in `data` la sua etichetta, `value` byte.
    pub const VOLUME: u32 = 1;
    /// Quanti byte liberi ha il volume numero `file`, in `size`. Si contano davvero: può volerci mezzo secondo.
    pub const FREE: u32 = 2;
    /// Apre il file o la cartella `path`. `value`: il suo numero, per le richieste qui sotto; poi `size`, `changed`, `flags`.
    /// Se ne tengono aperti [`OPEN_MOST`].
    pub const OPEN: u32 = 3;
    /// Chiude `file`. Chiudere un file in preparazione lo butta via.
    pub const CLOSE: u32 = 4;
    /// Le prossime voci della cartella `file`, in `data`: ognuna è una [`Entry`] seguita dal nome, fino al prossimo multiplo
    /// di 8. `value`: quanti byte, zero quando sono finite; `size`: quante voci rovinate si sono saltate finora.
    pub const NEXT: u32 = 5;
    /// Legge da `at` fino a riempire `data`. `value`: quanti byte, meno solo alla fine del file.
    pub const READ: u32 = 6;
    /// Comincia a preparare un file lungo `at` byte, o zero se non si sa, nel volume di `path`. `value`: il suo numero. Se ne
    /// prepara uno per volta: il precedente va perso.
    pub const CREATE: u32 = 7;
    /// Aggiunge `data` in fondo al file in preparazione `file`.
    pub const WRITE: u32 = 8;
    /// Dà al file in preparazione `file` il nome `path`. [`Error::Exists`](super::Error) se c'è già. `at`: di quando è, come
    /// in `changed`, o zero per adesso.
    pub const COMMIT: u32 = 9;
    /// Una cartella nuova, `path`.
    pub const FOLDER: u32 = 10;
    /// Cancella `path`: un file, o una cartella vuota.
    pub const REMOVE: u32 = 11;
    /// Sposta o cambia nome: da `path` a `to`, nello stesso volume. Una cartella non può finire dentro sé stessa.
    pub const MOVE: u32 = 12;
    /// Come [`COMMIT`], ma un file con quel nome viene sostituito, tutto insieme: anche se manca la corrente resta intero quello di
    /// prima, o c'è quello nuovo. Dalla versione 6.
    pub const REPLACE: u32 = 13;
    /// Riscrive blocchi interi già scritti del file in preparazione `file`: `data` va a `at`, ed entrambi sono multipli di
    /// [`BLOCK`]. Serve per ciò che si sa solo alla fine, come quanti fotogrammi ha un video. Dalla versione 9.
    pub const PATCH: u32 = 14;
    /// Il pezzo di file che [`PATCH`] riscrive.
    pub const BLOCK: u64 = 512;

    /// File e cartelle aperti insieme.
    pub const OPEN_MOST: usize = 8;

    pub const IS_FOLDER: u32 = 1;
    /// Nascosto, o del sistema.
    pub const HIDDEN: u32 = 2;
    pub const WRITABLE: u32 = 4;

    /// Che cosa si vuole. I campi che un'operazione non nomina non contano.
    #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
    #[repr(C)]
    pub struct Request {
        pub op: u32,
        pub file: u32,
        pub path: Span,
        pub to: Span,
        pub data: Span,
        pub at: u64,
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
    #[repr(C)]
    pub struct Answer {
        /// Zero, o un [`Error`](super::Error) come in `a0`.
        pub error: u32,
        pub value: u32,
        pub size: u64,
        /// L'ultima modifica, nei 32 bit di exFAT: anno dal 1980 (7), mese (4), giorno (5), ora (5), minuto (6), secondi a due
        /// a due (5).
        pub changed: u32,
        pub flags: u32,
    }

    /// Una voce di una cartella. Dopo c'è il nome.
    #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
    #[repr(C)]
    pub struct Entry {
        pub size: u64,
        pub changed: u32,
        pub flags: u16,
        /// Byte del nome.
        pub name: u16,
    }

    impl Entry {
        pub const BYTES: usize = size_of::<Self>();

        /// Quanto occupa col suo nome.
        pub const fn span(name: usize) -> usize {
            Self::BYTES + name.next_multiple_of(8)
        }

        pub fn to_bytes(&self) -> [u8; Self::BYTES] {
            let mut b = [0; Self::BYTES];
            b[..8].copy_from_slice(&self.size.to_le_bytes());
            b[8..12].copy_from_slice(&self.changed.to_le_bytes());
            b[12..14].copy_from_slice(&self.flags.to_le_bytes());
            b[14..].copy_from_slice(&self.name.to_le_bytes());
            b
        }

        pub fn from_bytes(b: &[u8; Self::BYTES]) -> Self {
            let n = |from: usize, len: usize| b[from..from + len].iter().rev().fold(0u64, |n, &b| n << 8 | b as u64);
            Self { size: n(0, 8), changed: n(8, 4) as u32, flags: n(12, 2) as u16, name: n(14, 2) as u16 }
        }
    }
}

/// Che cosa può andare storto. In `a0` c'è il numero col segno meno.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum Error {
    /// Questo sistema non conosce la chiamata: è più vecchio dell'app.
    Unknown = 1,
    /// Un puntatore fuori dalla memoria dell'app, o non allineato.
    Pointer = 2,
    /// Un valore che non ha senso.
    Value = 3,
    /// Adesso non si può.
    Busy = 4,
    /// L'hardware ha detto di no.
    Device = 5,
    /// Non c'è niente con questo nome, o il file non è più aperto.
    NotFound = 6,
    /// C'è già qualcosa con questo nome.
    Exists = 7,
    /// Non c'è più posto.
    Full = 8,
    /// Qui si legge soltanto.
    ReadOnly = 9,
    /// Un nome che non si può dare.
    Name = 10,
    /// Non si fa: una cartella piena da cancellare, un file protetto, una cartella dentro sé stessa.
    Refused = 11,
    /// Ciò che c'è scritto sulla scheda non torna.
    Broken = 12,
    /// Un volume in un formato che non si legge.
    Format = 13,
    /// La microSD o la rete non c'è, o non c'è più.
    Gone = 14,
    /// L'app non ha chiesto questo permesso nella sua scheda.
    Denied = 15,
    /// L'altra parte ha finito e ha chiuso.
    Over = 16,
}

impl Error {
    pub const fn code(self) -> u32 {
        (self as u32).wrapping_neg()
    }

    /// `Ok` col valore, se non è un errore. Gli errori sono gli ultimi 4096 numeri.
    pub const fn check(a0: u32) -> Result<u32, Error> {
        match a0.wrapping_neg() {
            0 | 4097.. => Ok(a0),
            2 => Err(Error::Pointer),
            3 => Err(Error::Value),
            4 => Err(Error::Busy),
            5 => Err(Error::Device),
            6 => Err(Error::NotFound),
            7 => Err(Error::Exists),
            8 => Err(Error::Full),
            9 => Err(Error::ReadOnly),
            10 => Err(Error::Name),
            11 => Err(Error::Refused),
            12 => Err(Error::Broken),
            13 => Err(Error::Format),
            14 => Err(Error::Gone),
            15 => Err(Error::Denied),
            16 => Err(Error::Over),
            _ => Err(Error::Unknown),
        }
    }
}

/// Un pezzo di memoria dell'app.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(C)]
pub struct Span {
    pub start: u32,
    pub len: u32,
}

/// Byte di memoria interna per comporre, per ogni filo: due fasce di 8 righe, una in composizione e una in viaggio.
pub const ROOM: usize = 2 * 1024 * 8 * 2;
/// Il codice di [`call::EXIT`] di un'app finita in panico.
pub const PANIC: u32 = 101;
/// Il codice di un'app più nuova del sistema.
pub const TOO_OLD: u32 = 102;

/// Byte di [`call::HAND`] che un'app ritrova quando riparte.
pub const STATE: usize = 1024;

/// Byte che il sistema racconta di un'app provata, al massimo: vedi [`Start::tale`].
pub const TALE: usize = 1024;

/// Prese di rete aperte insieme.
pub const SOCKETS: usize = 4;
/// Byte di un nome di internet.
pub const NAME: usize = 253;
/// Byte di [`call::KEEP`].
pub const KEPT: usize = 3968;

/// Quanti framebuffer ha lo schermo.
pub const FRAMES: usize = 3;

/// Che cosa trova un'app quando parte: `a0` punta qui. È sua, e può riscriverla.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(C)]
pub struct Start {
    /// [`VERSION`] del sistema.
    pub version: u32,
    /// Memoria libera in PSRAM: tanta, lenta se non è in cache. Allineata a 64.
    pub heap: Span,
    /// Memoria interna: poca, veloce. Tutta per i dati dell'app: le fasce hanno la loro. Allineata a 64.
    pub fast: Span,
    /// Memoria interna per comporre, una per filo: [`ROOM`] byte l'una.
    pub rooms: [u32; 2],
    /// I framebuffer, in RGB565, una riga dopo l'altra.
    pub frames: [u32; FRAMES],
    pub width: u32,
    pub height: u32,
    /// In quale framebuffer disegnare il primo quadro.
    pub back: u32,
    /// 0 italiano, 1 inglese. Dalla versione 10 ogni lingua che non è l'italiano dà 1: un'app fatta prima la mostra in
    /// inglese. La lingua vera è in [`Start::language`].
    pub lang: u32,
    /// Il percorso del file da aprire, se la si è aperta per quello; altrimenti vuoto. Dalla versione 3, come il prossimo.
    pub document: Span,
    /// Ciò che aveva lasciato con [`call::HAND`], se sta ripartendo dopo.
    pub state: Span,
    /// Se quella a cui aveva passato la mano era un'app installata, com'è andata: la prima riga è [`tale::WELL`] o una delle altre, e sotto
    /// ci sono le ultime righe che ha scritto nel registro. Altrimenti vuoto. Dalla versione 7.
    pub tale: Span,
    /// Il fuso orario scelto dall'utente, come lo numera `rusty_time::Zone`. Dalla versione 8.
    pub zone: u32,
    /// I caratteri di `rusty-type` (regolare, grassetto, corsivo, grassetto corsivo), in sola lettura: li tiene il sistema una
    /// volta sola, invece di mezzo MB in ogni app che scrive. Dalla versione 8.
    pub fonts: [Span; 4],
    /// La lingua scelta: 0 italiano, 1 inglese, 2 tedesco, 3 francese, 4 spagnolo, 5 cinese, 6 russo. Dalla versione 10.
    pub language: u32,
}

/// Com'è finita un'app provata.
pub mod tale {
    /// È uscita da sola.
    pub const WELL: &str = "well";
    /// L'ha chiusa l'utente.
    pub const CLOSED: &str = "closed";
    /// Si è fermata per un errore.
    pub const FELL: &str = "fell";
    /// Non è nemmeno partita.
    pub const ABSENT: &str = "absent";
}

pub const FINGERS: usize = 5;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(C)]
pub struct Finger {
    /// Resta lo stesso finché il dito è appoggiato.
    pub id: u16,
    pub x: u16,
    pub y: u16,
}

/// Le dita e il gamepad in questo istante.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(C)]
pub struct Input {
    /// Dita appoggiate: le prime tante voci di `fingers`.
    pub count: u16,
    pub fingers: [Finger; FINGERS],
    /// Levette: x verso destra, y verso il basso.
    pub left: [i16; 2],
    pub right: [i16; 2],
    /// Grilletti, da 0 a 1023.
    pub triggers: [u16; 2],
    /// Un bit per tasto, come in `rusty_hal::button`. Il gamepad che non c'è ha tutto a zero.
    pub buttons: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Le misure fanno parte del patto: cambiarle rompe le app già scritte.
    #[test]
    fn layout() {
        // Dalla versione 10 c'è `language`, in fondo: i 116 byte di prima restano come erano.
        assert_eq!((size_of::<Start>(), align_of::<Start>(), core::mem::offset_of!(Start, language)), (120, 4, 116));
        assert_eq!((size_of::<Input>(), align_of::<Input>()), (48, 4));
        assert_eq!(core::mem::offset_of!(Input, buttons), 44);
        assert_eq!((size_of::<file::Request>(), align_of::<file::Request>()), (40, 8));
        assert_eq!((size_of::<file::Answer>(), align_of::<file::Answer>()), (24, 8));
        assert_eq!((size_of::<jpeg::Plan>(), align_of::<jpeg::Plan>()), (1572, 4));
        assert_eq!((size_of::<video::Plan>(), align_of::<video::Plan>(), core::mem::offset_of!(video::Plan, colors)), (32, 4, 28));
        assert_eq!(video::fit(640, 360, (1024, 600)), 25);
        assert_eq!((video::scaled(640, 25), video::scaled(360, 25)), (1000, 562));
        let e = file::Entry { size: 0x1234_5678_9ABC, changed: 77, flags: 3, name: 400 };
        assert_eq!(file::Entry::from_bytes(&e.to_bytes()), e);
    }

    #[test]
    fn come_suona() {
        for (v, p, q) in [(128, 0, 0), (255, -127, -128), (0, 127, 127), (64, -1, 5)] {
            assert_eq!(sound::unplay(sound::play(v, p, q)), (v, p, q));
        }
    }

    #[test]
    fn errors() {
        let mut known = 0;
        for n in 1..100u32 {
            match Error::check(n.wrapping_neg()) {
                Err(Error::Unknown) => assert!(n == 1 || n > known),
                Err(e) => (assert_eq!(e.code(), n.wrapping_neg()), known = n).0,
                Ok(_) => panic!("{n}"),
            }
        }
        assert_eq!(known, Error::Over as u32);
        assert_eq!(Error::check(0), Ok(0));
        assert_eq!(Error::check(0x4800_0000), Ok(0x4800_0000));
        assert_eq!(Error::check((-100i32) as u32), Err(Error::Unknown));
        assert_eq!(Error::check((-5000i32) as u32), Ok((-5000i32) as u32));
    }
}
