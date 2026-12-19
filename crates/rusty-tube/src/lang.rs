//! In che lingua è un titolo: per mettere davanti i video nella lingua del sistema. Le risposte di YouTube non la dicono.
//!
//! Cinese e russo si riconoscono dall'alfabeto (ideogrammi Han, cirillico). Italiano, inglese, tedesco, francese e
//! spagnolo dalle parole brevi più comuni: si contano solo quelle di una lingua sola (`la`, `que`, `con`… stanno in più
//! lingue e non contano). Limite misurato il 2026-12-19: YouTube traduce da sé alcuni titoli nella lingua chiesta (3 su
//! 17 in una ricerca), e quelli sembrano nella lingua del sistema anche quando il video non lo è.

/// Numerate come `Start::language`.
const WORDS: [(u32, &[&str]); 5] = [
    (0, &["il", "gli", "di", "della", "delle", "dei", "nel", "nella", "alla", "che", "per", "non", "sono", "più", "anche", "questo", "questa", "perché", "è", "cosa", "come", "tutto", "tutti", "ecco", "chi", "ho", "abbiamo"]),
    (1, &["the", "and", "of", "to", "is", "you", "for", "with", "this", "that", "how", "what", "why", "are", "your", "from", "my", "was", "about", "can", "will", "i", "we", "it's", "don't", "best", "vs"]),
    (2, &["der", "die", "das", "und", "ist", "nicht", "mit", "ein", "eine", "für", "auf", "ich", "wie", "was", "warum", "sich", "den", "dem", "von", "zu", "im", "auch", "es", "wir", "so", "wird"]),
    (3, &["les", "des", "du", "et", "est", "pour", "dans", "qui", "pas", "avec", "sur", "ce", "comment", "pourquoi", "sont", "au", "aux", "je", "nous", "vous", "c'est", "très", "tout", "mon"]),
    (4, &["el", "los", "las", "y", "es", "por", "para", "qué", "cómo", "se", "al", "más", "este", "esta", "como", "pero", "muy", "todo", "son", "mi", "yo", "hay", "cuando"]),
];

/// La lingua più probabile, se il testo ne dà segni.
pub fn guess(text: &str) -> Option<u32> {
    let (mut han, mut cyrillic, mut letters) = (0, 0, 0);
    for c in text.chars() {
        match c {
            '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' => han += 1,
            '\u{0400}'..='\u{04FF}' => cyrillic += 1,
            c if c.is_alphabetic() => letters += 1,
            _ => {}
        }
    }
    let total = han + cyrillic + letters;
    if total == 0 {
        return None;
    }
    // Un terzo dei segni basta: i titoli mischiano spesso nomi latini ("Rust", "iPhone").
    if han * 3 >= total {
        return Some(5);
    }
    if cyrillic * 3 >= total {
        return Some(6);
    }
    let mut score = [0u32; 5];
    for word in text.split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '’') {
        let word = word.trim_matches(['\'', '’']);
        if word.is_empty() || word.len() > 10 {
            continue;
        }
        let lower: alloc::string::String = word.chars().flat_map(char::to_lowercase).map(|c| if c == '’' { '\'' } else { c }).collect();
        for (i, (_, words)) in WORDS.iter().enumerate() {
            if words.contains(&lower.as_str()) {
                score[i] += 1;
            }
        }
    }
    let best = (0..5).max_by_key(|&i| (score[i], core::cmp::Reverse(i)))?;
    let second = (0..5).filter(|&i| i != best).map(|i| score[i]).max().unwrap_or(0);
    (score[best] > second).then_some(WORDS[best].0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lingue() {
        let cases = [
            ("Come funziona il motore di una Ferrari? Ecco perché è così veloce", Some(0)),
            ("How to Learn Rust in 2027 (Step by Step)", Some(1)),
            ("Warum ist der Himmel blau? Die Erklärung", Some(2)),
            ("Pourquoi le ciel est bleu ? C'est très simple", Some(3)),
            ("¿Por qué el cielo es azul? La explicación más fácil", Some(4)),
            ("太空纪录片：宇宙的奥秘 Space", Some(5)),
            ("Как устроена Вселенная — документальный фильм", Some(6)),
            ("Rust Programming Full Course", None),
            ("", None),
            ("la una con", None),
        ];
        for (text, want) in cases {
            assert_eq!(guess(text), want, "{text}");
        }
    }
}
