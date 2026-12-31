use notula_store::NewTranscriptSegment;

/// Sentences Whisper invents over music or silence. It learned them from video subtitles.
const PHANTOM_LINES: &[&str] = &[
    "terima kasih telah menonton",
    "terima kasih sudah menonton",
    "terima kasih telah menonton video ini",
    "terima kasih sudah menonton video ini",
    "sampai jumpa di video selanjutnya",
    "jangan lupa like, share, dan subscribe",
    "jangan lupa subscribe",
    "thanks for watching",
    "thank you for watching",
];

/// Remove sound tags, phantom subtitle lines, and runaway repetition loops.
pub fn clean_segments(segments: Vec<NewTranscriptSegment>) -> Vec<NewTranscriptSegment> {
    let mut out: Vec<NewTranscriptSegment> = Vec::with_capacity(segments.len());
    let mut repeats = 0;
    for seg in segments {
        let key = normalize(&seg.text);
        if key.is_empty() || is_sound_tag(&seg.text) || PHANTOM_LINES.contains(&key.as_str()) {
            continue;
        }
        // Saying "iya" twice is normal. A third identical line in a row is a decoder loop.
        if out.last().is_some_and(|p| normalize(&p.text) == key) {
            repeats += 1;
            if repeats >= 2 {
                continue;
            }
        } else {
            repeats = 0;
        }
        out.push(seg);
    }
    out
}

fn normalize(text: &str) -> String {
    text.trim()
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

/// `[Musik]`, `(tepuk tangan)`, `*suara ketikan*`
fn is_sound_tag(text: &str) -> bool {
    let t = text.trim();
    [('[', ']'), ('(', ')'), ('*', '*')].iter().any(|&(a, b)| {
        t.len() > 2 && t.starts_with(a) && t.ends_with(b) && t[1..t.len() - 1].find([a, b]).is_none()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use notula_store::Speaker;

    #[test]
    fn drops_inventions_and_keeps_real_speech() {
        let lines = [
            "Oke, kita mulai.",
            "[Musik]",
            "Iya.",
            "Iya.",
            "Iya.",
            "Iya.",
            "Terima kasih telah menonton!",
            "Terima kasih semuanya.",
            "(tertawa)",
            "Rilisnya (versi 2) hari Kamis.",
            "...",
        ];
        let segs = lines
            .iter()
            .map(|t| NewTranscriptSegment {
                start_ms: 0,
                end_ms: 1,
                speaker: Speaker::Unknown,
                text: t.to_string(),
            })
            .collect();
        let kept: Vec<String> = clean_segments(segs).into_iter().map(|s| s.text).collect();
        assert_eq!(
            kept,
            [
                "Oke, kita mulai.",
                "Iya.",
                "Iya.",
                "Terima kasih semuanya.",
                "Rilisnya (versi 2) hari Kamis."
            ]
        );
    }
}
