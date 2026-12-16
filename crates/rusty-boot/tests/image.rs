use rusty_boot::*;

fn head(entry: u32, pieces: &[[u32; 4]]) -> [u8; BLOCK] {
    let mut b = [0; BLOCK];
    b[..8].copy_from_slice(&MAGIC);
    let mut put = |i: usize, v: u32| b[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
    put(2, VERSION);
    put(3, entry);
    put(4, pieces.len() as u32);
    for (i, p) in pieces.iter().enumerate() {
        for (k, &v) in p.iter().enumerate() {
            put(6 + 4 * i + k, v);
        }
    }
    seal(b)
}

fn seal(mut b: [u8; BLOCK]) -> [u8; BLOCK] {
    let mut s = Sum::default();
    s.add(&b[..20]);
    s.add(&b[24..]);
    b[20..24].copy_from_slice(&s.get().to_le_bytes());
    b
}

/// Le misure del sistema del 2026-12-16.
const REAL: [[u32; 4]; 4] = [[0x4800_0020, 1_454_892, 1, 512], [0x4948_0000, 11_420_416, 2, 1_455_616], [0x4FF4_0000, 97_180, 3, 12_876_288], [0x4FF7_D694, 1000, 4, 12_973_568]];

#[test]
fn legge_il_sistema_vero() {
    let i = Image::parse(&head(0x4FF4_0100, &REAL)).unwrap();
    assert_eq!((i.pieces().len(), i.size()), (4, 12_974_592));
    assert!(!i.pieces()[1].inside() && i.pieces()[2].inside());
}

#[test]
fn rifiuta_chi_va_dove_non_puo() {
    let bad = |entry, p: &[[u32; 4]]| assert!(Image::parse(&head(entry, p)).is_err(), "{p:x?}");
    let ram = 0x4FF4_0000;
    bad(ram, &[]);
    bad(ram + 100, &[[ram, 100, 0, 512]]); // si parte fuori dal pezzo
    bad(ram, &[[ram, 0, 0, 512]]);
    bad(ram, &[[ram, 4, 0, 1024]]); // un buco nel file
    bad(ram, &[[ram - 4, 512, 0, 512]]); // la cache L2
    bad(0x4FF9_FF00, &[[0x4FF9_FF00, 252, 0, 512]]); // l'ultimo blocco finirebbe su chi avvia
    bad(ram, &[[ram, u32::MAX - 3, 0, 512]]);
    bad(ram, &[[ram, 512, 0, 512], [ram + 256, 512, 0, 1024]]); // uno sull'altro
    bad(ram, &[[0x4870_0000, 0x20_0000, 0, 512], [ram, 512, 0, 512 + 0x20_0000]]); // sulla scrivania
    bad(ram, &[[0x4900_0000, 512, 0, 512], [ram, 512, 0, 1024]]);
    bad(ram, &[[0x4001_0000, 512, 0, 512], [ram, 512, 0, 1024]]); // la finestra della flash
}

#[test]
fn un_bit_rovinato_si_vede() {
    let good = head(0x4FF4_0100, &REAL);
    for bit in 0..BLOCK * 8 {
        let mut b = good;
        b[bit / 8] ^= 1 << (bit % 8);
        assert!(Image::parse(&b).is_err(), "bit {bit}");
    }
}

#[test]
fn qualunque_blocco_non_fa_danni() {
    let mut x = 1u32;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x
    };
    for _ in 0..200_000 {
        let mut b = head(0x4FF4_0100, &REAL);
        for _ in 0..next() % 4 {
            let i = 6 + next() as usize % 16;
            let v = if next() % 2 == 0 { next() } else { u32::MAX - next() % 1024 };
            b[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        if let Ok(i) = Image::parse(&seal(b)) {
            for p in i.pieces() {
                assert!((RAM.contains(&p.to) && p.end() <= RAM.end) || (PSRAM.contains(&p.to) && p.end() <= PSRAM.end));
            }
        }
    }
}
