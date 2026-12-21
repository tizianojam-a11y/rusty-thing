//! Due file fatti con ffmpeg da immagini e suoni di prova (`testsrc` e `sine`), con la stessa forma dei flussi DASH:
//! testa, `sidx`, due pezzi. I numeri attesi vengono da `ffprobe -show_packets` sugli stessi file.

use super::*;
use alloc::vec;

const VIDEO: &[u8] = include_bytes!("../tests/data/prova-video.mp4");
const SOUND: &[u8] = include_bytes!("../tests/data/prova-suono.mp4");

fn pieces(file: &[u8]) -> (Track, Index) {
    let (head, sidx) = layout(file).unwrap();
    let (at, len) = sidx.unwrap();
    assert!(head <= at);
    (track(&file[..head]).unwrap(), index(&file[at..at + len], at as u64).unwrap())
}

#[test]
fn testa_del_video() {
    let (t, _) = pieces(VIDEO);
    assert_eq!(t.timescale, 12_800);
    let Codec::Avc { width, height, profile, nal_length, sps, pps, .. } = &t.codec else { panic!("{:?}", t.codec) };
    assert_eq!((*width, *height, *profile, *nal_length), (64, 48, 77, 4));
    assert_eq!((sps.len(), pps.len()), (1, 1));
    // La prima NAL di un SPS dice che è un SPS (7), di un PPS che è un PPS (8).
    assert_eq!((sps[0][0] & 0x1F, pps[0][0] & 0x1F), (7, 8));
}

#[test]
fn testa_del_suono() {
    let (t, _) = pieces(SOUND);
    // AAC-LC (2), 48 kHz (indice 3), un canale: 00010 0011 0001 000; poi ffmpeg aggiunge il segno 0x2B7 che dice "senza
    // SBR" (56 E5 00).
    assert_eq!(t.codec, Codec::Aac { config: vec![0x11, 0x88, 0x56, 0xE5, 0x00], channels: 1, rate: 48_000 });
    assert_eq!(t.timescale, 48_000);
}

#[test]
fn indice_e_campioni_del_video() {
    let (t, ix) = pieces(VIDEO);
    assert_eq!(ix.pieces.len(), 2);
    let mut all = Vec::new();
    let mut end = 0;
    for p in &ix.pieces {
        let bytes = &VIDEO[p.at as usize..p.at as usize + p.len as usize];
        assert_eq!(&bytes[4..8], b"moof");
        let s = samples(bytes, &t).unwrap();
        // I campioni stanno uno dopo l'altro dentro `mdat`.
        for w in s.windows(2) {
            assert_eq!(w[0].at + w[0].len as usize, w[1].at);
        }
        for x in &s {
            // Ogni campione sono NAL con la lunghezza davanti, che arrivano giuste alla fine.
            let body = &bytes[x.at..x.at + x.len as usize];
            assert_eq!(nals(body, 4).map(|n| n.len() + 4).sum::<usize>(), body.len());
        }
        end = p.at + p.len as u64;
        all.extend(s);
    }
    assert_eq!(end as usize + 86, VIDEO.len(), "dopo i pezzi resta solo `mfra`");
    let sizes: Vec<u32> = all.iter().map(|s| s.len).collect();
    assert_eq!(sizes, [1220, 35, 12, 12, 23, 591, 41, 12, 12, 20]);
    let keys: Vec<usize> = (0..all.len()).filter(|&i| all[i].key).collect();
    assert_eq!(keys, [0, 5]);
    // Tempi di decodifica di 512 in 512, e quadri mostrati nell'ordine di ffprobe (pts).
    assert!(all.iter().enumerate().all(|(i, s)| s.time == 512 * i as u64 && s.duration == 512));
    let shown: Vec<i64> = all.iter().map(|s| s.shown() - all[0].shown()).collect();
    assert_eq!(shown, [0, 1536, 512, 1024, 2048, 2560, 4096, 3072, 3584, 4608]);
    assert_eq!(ix.at_second(0.0), Some(0));
    assert_eq!(ix.at_second(100.0), Some(1));
}

#[test]
fn campioni_del_suono() {
    let (t, ix) = pieces(SOUND);
    let mut sizes = Vec::new();
    let mut last = None;
    for p in &ix.pieces {
        let bytes = &SOUND[p.at as usize..p.at as usize + p.len as usize];
        for s in samples(bytes, &t).unwrap() {
            assert!(s.key);
            sizes.push(s.len);
            last = Some(s);
        }
    }
    assert_eq!(sizes, [190, 235, 152, 213, 183, 188, 190, 175, 192, 173, 187, 168, 161, 155, 145, 145, 149, 156, 171, 165]);
    let last = last.unwrap();
    assert_eq!((last.time, last.duration), (19 * 1024, 768));
}

#[test]
fn tagliato() {
    let (t, ix) = pieces(VIDEO);
    let p = ix.pieces[0];
    let bytes = &VIDEO[p.at as usize..p.at as usize + p.len as usize - 1];
    assert_eq!(samples(bytes, &t), Err(Error::Short));
    assert_eq!(layout(&VIDEO[..100]), None);
    assert_eq!(track(&VIDEO[..400]), Err(Error::Short));
}

/// Un file normale: `testsrc` 64x48 e `sine`, H.264 High con quadri B e una chiave ogni 25, AAC a 44,1 kHz, `moov` in coda.
/// Accanto, ciò che ne dice `ffprobe -show_packets`: traccia, tempo di visione e di decodifica, durata, misura, posto, chiave.
const FILE: &[u8] = include_bytes!("../tests/data/prova-file.mp4");
const PACKETS: &str = include_str!("../tests/data/prova-file.csv");

fn movie() -> file::Movie {
    let mut at = 0u64;
    loop {
        let h = file::header(&FILE[at as usize..]).unwrap();
        let end = h.len.map_or(FILE.len() as u64, |l| at + l);
        if &h.kind == b"moov" {
            return file::Movie::new(FILE[(at + h.head) as usize..end as usize].to_vec()).unwrap();
        }
        at = end;
    }
}

/// I pacchetti di una traccia: tempi (dall'inizio del film), durata, misura, posto, chiave.
fn packets(stream: &str) -> Vec<(i64, i64, u32, u32, u64, bool)> {
    PACKETS
        .lines()
        .map(|l| l.split(',').collect::<Vec<_>>())
        .filter(|f| f[0] == stream)
        .map(|f| (f[1].parse().unwrap(), f[2].parse().unwrap(), f[3].parse().unwrap(), f[4].parse().unwrap(), f[5].parse().unwrap(), f[6].starts_with('K')))
        .collect()
}

#[test]
fn file_normale() {
    let m = movie();
    assert!(!m.fragmented);
    for (reel, stream, count) in [(m.video.unwrap(), "0", 75), (m.sound.unwrap(), "1", 131)] {
        let want = packets(stream);
        assert!(want.len() >= count);
        assert_eq!(reel.count as usize, want.len());
        let mut c = reel.cursor(0);
        let all: Vec<_> = core::iter::from_fn(|| reel.next(&mut c)).collect();
        let got: Vec<_> = all.iter().map(|(at, s)| (s.shown() - reel.zero, s.time as i64 - reel.zero, s.duration, s.len, *at, s.key)).collect();
        assert_eq!(got, want, "traccia {stream}");
        assert!((2_990_000..3_050_000).contains(&reel.duration_us), "{}", reel.duration_us);
        // Da qualunque punto si riparta, i campioni sono gli stessi.
        for i in 0..=reel.count {
            let mut c = reel.cursor(i);
            let rest: Vec<_> = core::iter::from_fn(|| reel.next(&mut c)).collect();
            assert_eq!(rest, all[i as usize..], "dal campione {i}");
        }
    }
}

#[test]
fn salti_nel_file() {
    let m = movie();
    let (video, sound) = (m.video.unwrap(), m.sound.unwrap());
    // Una chiave al secondo: si va alla più vicina.
    for (us, want) in [(0, 0), (400_000, 0), (700_000, 1_000_000), (1_499_000, 1_000_000), (1_600_000, 2_000_000), (9_000_000, 2_000_000)] {
        let (c, at) = video.seek(us);
        assert_eq!((at, c.index), (want, want as u32 / 40_000), "a {us}");
    }
    // Un blocco AAC a 44,1 kHz dura 23,2 ms; il primo comincia prima del film.
    assert_eq!(sound.at(0).1, 0);
    assert_eq!(sound.us(0), -23_219);
    let (c, at) = sound.at(1_000_000);
    assert!(at <= 1_000_000 && at > 1_000_000 - 23_300, "{at}");
    assert_eq!(sound.us(c.index as i64 * 1024), at);
}

/// Un `moov` tagliato o con i numeri rovinati può dare errore o campioni sbagliati, ma non fermarsi mai.
#[test]
fn file_rovinato() {
    let at = FILE.windows(4).position(|w| w == b"moov").unwrap() + 4;
    let moov = &FILE[at..];
    let mut seed = 7u32;
    for round in 0..4000 {
        let mut bad = moov.to_vec();
        for _ in 0..1 + round % 4 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let i = seed as usize % bad.len();
            bad[i] = (seed >> 24) as u8;
        }
        if round % 5 == 0 {
            bad.truncate(seed as usize % moov.len());
        }
        let Ok(m) = file::Movie::new(bad) else { continue };
        for r in [m.video, m.sound].into_iter().flatten() {
            for us in [0, 1_000_000, u64::MAX / 4] {
                let (mut c, _) = r.seek(us);
                (0..200).for_each(|_| _ = r.next(&mut c));
                let (mut c, _) = r.at(us);
                (0..200).for_each(|_| _ = r.next(&mut c));
            }
        }
    }
}
