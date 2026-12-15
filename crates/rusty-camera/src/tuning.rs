//! La taratura dei colori di questo sensore, letta dal firmware di fabbrica della scheda.
//!
//! Correzioni per temperatura di luce: file 0x39dc00. Punti di bianco: file 0x39df98. Le due voci agli
//! estremi (1200 e 12000 K) sono senza correzione e qui non servono.

/// Una luce: come il sensore vede il bianco sotto di lei, e come rimettere a posto i colori.
pub struct Light {
    /// In gradi kelvin.
    pub temperature: u16,
    /// Rosso e blu di un oggetto bianco, per 1024 di verde.
    pub white: (i32, i32),
    /// Da colore del sensore a colore vero, in duecentocinquantaseiesimi. Ogni riga fa 256, così il
    /// grigio resta grigio.
    pub matrix: [[i32; 3]; 3],
}

#[rustfmt::skip]
pub const LIGHTS: [Light; 11] = [
    Light { temperature: 2300, white: (1015, 273), matrix: [[491, -85, -150], [-128, 388, -4], [-90, -851, 1197]] },
    Light { temperature: 2830, white: (911, 351), matrix: [[479, -131, -92], [-147, 410, -7], [-64, -413, 733]] },
    Light { temperature: 3560, white: (800, 436), matrix: [[474, -154, -64], [-128, 390, -6], [-59, -267, 582]] },
    Light { temperature: 4150, white: (725, 490), matrix: [[460, -136, -68], [-123, 396, -17], [-68, -195, 519]] },
    Light { temperature: 4750, white: (656, 531), matrix: [[461, -145, -60], [-113, 388, -19], [-68, -166, 490]] },
    Light { temperature: 5200, white: (610, 563), matrix: [[485, -165, -64], [-99, 390, -35], [-50, -175, 481]] },
    Light { temperature: 5450, white: (591, 580), matrix: [[486, -168, -62], [-95, 411, -60], [-51, -169, 476]] },
    Light { temperature: 6100, white: (540, 617), matrix: [[486, -170, -60], [-88, 380, -36], [-51, -154, 461]] },
    Light { temperature: 6630, white: (503, 643), matrix: [[482, -137, -89], [-71, 385, -58], [-9, -186, 451]] },
    Light { temperature: 6980, white: (478, 659), matrix: [[488, -144, -88], [-67, 382, -59], [-10, -177, 443]] },
    Light { temperature: 7810, white: (426, 692), matrix: [[496, -154, -86], [-60, 376, -60], [-10, -171, 437]] },
];
