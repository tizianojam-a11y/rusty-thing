//! Il decodificatore contro ffmpeg, su un suono sintetico fatto apposta (`data/prova.aac`: glissando, colpi e rumore
//! rosa, stereo a 48 kbit/s con intensità e PNS accesi). Per ogni blocco e canale, le impronte del risultato di ffmpeg:
//! ogni campione può differire al più di 1 per l'arrotondamento, quindi le somme stanno entro margini stretti.
//!
//! Rifatto con: `ffmpeg -f lavfi -i "aevalsrc=…" -f lavfi -i "anoisesrc=d=2:c=pink:r=44100:a=0.15" … -c:a aac
//! -aac_is 1 -aac_pns 1 -b:a 48k -f adts prova.aac` (il comando intero è nel log del 21/12).

#[test]
fn uguale_a_ffmpeg() {
    let data = include_bytes!("data/prova.aac");
    let want: Vec<[i64; 3]> = include_str!("data/prova.impronte")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| {
            let v: Vec<i64> = l.split(' ').map(|x| x.parse().unwrap()).collect();
            [v[0], v[1], v[2]]
        })
        .collect();
    let mut dec = None;
    let mut out = vec![0i16; 2048];
    let (mut at, mut block) = (0, 0);
    while let Some((config, head, len)) = rusty_aac::adts(&data[at..]) {
        let d = dec.get_or_insert_with(|| rusty_aac::Decoder::new(&config).unwrap());
        assert_eq!((d.rate(), d.channels()), (44100, 2));
        d.decode(&data[at + head..at + len], &mut out).unwrap();
        for c in 0..2 {
            let v: Vec<i64> = out.iter().skip(c).step_by(2).map(|&x| x as i64).collect();
            let got = [v.iter().sum::<i64>(), v.iter().map(|x| x.abs()).sum(), v.iter().map(|x| x * x).sum()];
            let w = want[block * 2 + c];
            assert!((got[0] - w[0]).abs() <= 1024 && (got[1] - w[1]).abs() <= 1024, "blocco {block} canale {c}: {got:?} contro {w:?}");
            assert!((got[2] - w[2]).abs() <= 2 * w[1] + 1024, "blocco {block} canale {c}: {got:?} contro {w:?}");
        }
        at += len;
        block += 1;
    }
    assert_eq!(block * 2, want.len());
    let t = dec.unwrap().tools;
    // Il suono fa davvero lavorare gli strumenti.
    assert!(t.short_blocks > 0 && t.tns_filters > 0 && t.noise_bands > 0 && t.intensity_bands > 0 && t.ms_bands > 0, "{t:?}");
}
