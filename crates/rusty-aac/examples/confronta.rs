//! Decodifica un file ADTS (`.aac`) in campioni a 16 bit alternati, per il confronto con ffmpeg sul PC.
//! `cargo run -p rusty-aac --example confronta -- in.aac out.pcm`

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let data = std::fs::read(&args[1]).expect("ingresso");
    let mut at = 0;
    let mut dec = None;
    let mut pcm = Vec::new();
    let mut out = vec![0i16; 2048];
    let (mut frames, mut start) = (0, std::time::Instant::now());
    while let Some((config, head, len)) = rusty_aac::adts(&data[at..]) {
        let d = dec.get_or_insert_with(|| {
            start = std::time::Instant::now();
            rusty_aac::Decoder::new(&config).expect("configurazione")
        });
        let Some(frame) = data.get(at + head..at + len) else { break };
        let before = d.tools;
        let n = match d.decode(frame, &mut out) {
            Ok(n) => n,
            Err(e) => {
                eprintln!("blocco {frames}: {e:?}");
                break;
            }
        };
        if let Ok(list) = std::env::var("CONFRONTA_BLOCCHI") {
            if list.split(',').any(|b| b.parse() == Ok(frames)) {
                let t = d.tools;
                eprintln!("blocco {frames}: corti {} tns {} impulsi {} rumore {} intensità {} ms {}", t.short_blocks - before.short_blocks, t.tns_filters - before.tns_filters, t.pulses - before.pulses, t.noise_bands - before.noise_bands, t.intensity_bands - before.intensity_bands, t.ms_bands - before.ms_bands);
            }
        }
        pcm.extend_from_slice(&out[..n * d.channels()]);
        at += len;
        frames += 1;
    }
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    eprintln!("{frames} blocchi in {ms:.1} ms ({:.1} µs a blocco)", ms * 1000.0 / frames.max(1) as f64);
    if let Some(d) = &dec {
        eprintln!("{:?}", d.tools);
    }
    let bytes: Vec<u8> = pcm.iter().flat_map(|v| v.to_le_bytes()).collect();
    std::fs::write(&args[2], bytes).expect("uscita");
}
