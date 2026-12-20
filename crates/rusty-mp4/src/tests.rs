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
