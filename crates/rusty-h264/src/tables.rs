//! Tabelle della ricostruzione, dalla Rec. ITU-T H.264 (06/2026).

/// Tabella 8-13 e Figura 8-8, zig-zag: posizione nella lista → posizione nel blocco in ordine di riga (`4 * i + j`, con
/// cij alla riga i e colonna j, come nelle equazioni di 8.5.12.2).
pub static ZIGZAG: [usize; 16] = {
    // c00 c01 c10 c20 c11 c02 c03 c12 c21 c30 c31 c22 c13 c23 c32 c33.
    let ij: [(usize, usize); 16] =
        [(0, 0), (0, 1), (1, 0), (2, 0), (1, 1), (0, 2), (0, 3), (1, 2), (2, 1), (3, 0), (3, 1), (2, 2), (1, 3), (2, 3), (3, 2), (3, 3)];
    let mut out = [0; 16];
    let mut k = 0;
    while k < 16 {
        out[k] = ij[k].0 * 4 + ij[k].1;
        k += 1;
    }
    out
};

/// Tabella 8-15: QPC per qPI da 30 a 51 (sotto 30 è uguale a qPI).
pub static QPC: [u8; 22] = [29, 30, 31, 32, 32, 33, 34, 34, 35, 35, 36, 36, 37, 37, 37, 38, 38, 38, 39, 39, 39, 39];

pub fn qpc(qpi: i32) -> i32 {
    let q = qpi.clamp(0, 51);
    if q < 30 { q } else { QPC[(q - 30) as usize] as i32 }
}

/// Equazione 8-315: v per qP % 6, colonne per le posizioni (pari, pari), (dispari, dispari), le altre.
pub static V: [[i32; 3]; 6] = [[10, 16, 13], [11, 18, 14], [13, 20, 16], [14, 23, 18], [16, 25, 20], [18, 29, 23]];

/// normAdjust4x4 (8-314) per ogni posizione in ordine di riga, per qP % 6.
pub static NORM: [[i32; 16]; 6] = {
    let mut out = [[0; 16]; 6];
    let mut m = 0;
    while m < 6 {
        let mut k = 0;
        while k < 16 {
            let (i, j) = (k % 4, k / 4);
            out[m][k] = if i % 2 == 0 && j % 2 == 0 {
                V[m][0]
            } else if i % 2 == 1 && j % 2 == 1 {
                V[m][1]
            } else {
                V[m][2]
            };
            k += 1;
        }
        m += 1;
    }
    out
};

/// Tabella 8-16: α' e β' per indexA e indexB da 0 a 51.
#[rustfmt::skip]
pub static ALPHA: [u8; 52] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 4, 5, 6, 7, 8, 9, 10, 12, 13,
    15, 17, 20, 22, 25, 28, 32, 36, 40, 45, 50, 56, 63, 71, 80, 90, 101, 113, 127, 144, 162, 182, 203, 226, 255, 255,
];
#[rustfmt::skip]
pub static BETA: [u8; 52] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4,
    6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13, 14, 14, 15, 15, 16, 16, 17, 17, 18, 18,
];

/// Tabella 8-17: tC0 per bS 1, 2, 3 e indexA da 0 a 51.
#[rustfmt::skip]
pub static TC0: [[u8; 52]; 3] = [
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1,
     1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 6, 6, 7, 8, 9, 10, 11, 13],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1,
     1, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 4, 4, 5, 5, 6, 7, 8, 8, 10, 11, 12, 13, 15, 17],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1,
     1, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 6, 6, 7, 8, 9, 10, 11, 13, 14, 16, 18, 20, 23, 25],
];

/// Posizione (x, y) in blocchi 4x4 del blocco luma4x4BlkIdx (6.4.3).
pub static BLK_XY: [(usize, usize); 16] = {
    let mut out = [(0, 0); 16];
    let mut k = 0;
    while k < 16 {
        out[k] = ((k / 4 % 2) * 2 + k % 2, (k / 8) * 2 + (k / 2) % 2);
        k += 1;
    }
    out
};

/// Tabella 8-14, zig-zag dei blocchi 8x8: posizione nella lista → posizione nel blocco in ordine di riga (`8 * i + j`).
#[rustfmt::skip]
pub static ZIGZAG8: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5,
    12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28,
    35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51,
    58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// Tabella 9-43 per i macroblocchi a quadri: ctxIdxInc di `significant_coeff_flag` e di `last_significant_coeff_flag` per
/// ogni posto della lista di un blocco 8x8, tranne l'ultimo che non si legge.
#[rustfmt::skip]
pub static SIG8: [u8; 63] = [
    0, 1, 2, 3, 4, 5, 5, 4, 4, 3, 3, 4, 4, 4, 5, 5,
    4, 4, 4, 4, 3, 3, 6, 7, 7, 7, 8, 9, 10, 9, 8, 7,
    7, 6, 11, 12, 13, 11, 6, 7, 8, 9, 14, 10, 9, 8, 6, 11,
    12, 13, 11, 6, 9, 14, 10, 9, 11, 12, 13, 11, 14, 10, 12,
];
#[rustfmt::skip]
pub static LAST8: [u8; 63] = [
    0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2,
    3, 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4, 4,
    5, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 8, 8, 8,
];

/// Equazione 8-318: v per qP % 6; le colonne le sceglie [`NORM8`].
pub static V8: [[i32; 6]; 6] =
    [[20, 18, 32, 19, 25, 24], [22, 19, 35, 21, 28, 26], [26, 23, 42, 24, 33, 31], [28, 25, 45, 26, 35, 33], [32, 28, 51, 30, 40, 38], [36, 32, 58, 34, 46, 43]];

/// normAdjust8x8 (8-317) per ogni posizione in ordine di riga, per qP % 6.
pub static NORM8: [[i32; 64]; 6] = {
    let mut out = [[0; 64]; 6];
    let mut m = 0;
    while m < 6 {
        let mut k = 0;
        while k < 64 {
            let (i, j) = (k / 8, k % 8);
            out[m][k] = V8[m][if i % 4 == 0 && j % 4 == 0 {
                0
            } else if i % 2 == 1 && j % 2 == 1 {
                1
            } else if i % 4 == 2 && j % 4 == 2 {
                2
            } else if i % 4 == 0 && j % 2 == 1 || i % 2 == 1 && j % 4 == 0 {
                3
            } else if i % 4 == 0 && j % 4 == 2 || i % 4 == 2 && j % 4 == 0 {
                4
            } else {
                5
            }];
            k += 1;
        }
        m += 1;
    }
    out
};
