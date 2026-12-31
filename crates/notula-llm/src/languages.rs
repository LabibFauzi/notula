//! Languages people can pick, by the two-letter codes Whisper uses.

/// Notes setting: write in whatever language the meeting was held in.
pub const SAME_AS_MEETING: &str = "same";

struct Language {
    code: &'static str,
    /// How the prompt names it.
    name: &'static str,
    /// The regional code Google's transcription expects.
    google: &'static str,
}

const fn lang(code: &'static str, name: &'static str, google: &'static str) -> Language {
    Language { code, name, google }
}

const LANGUAGES: &[Language] = &[
    lang("id", "Bahasa Indonesia", "id-ID"),
    lang("en", "Bahasa Inggris (English)", "en-US"),
    lang("ar", "Bahasa Arab (العربية)", "ar-EG"),
    lang("nl", "Bahasa Belanda (Nederlands)", "nl-NL"),
    lang("tl", "Bahasa Filipino", "fil-PH"),
    lang("hi", "Bahasa Hindi (हिन्दी)", "hi-IN"),
    lang("it", "Bahasa Italia (Italiano)", "it-IT"),
    lang("ja", "Bahasa Jepang (日本語)", "ja-JP"),
    lang("de", "Bahasa Jerman (Deutsch)", "de-DE"),
    lang("ko", "Bahasa Korea (한국어)", "ko-KR"),
    lang("zh", "Bahasa Mandarin (简体中文)", "cmn-Hans-CN"),
    lang("ms", "Bahasa Melayu", "ms-MY"),
    lang("pt", "Bahasa Portugis (Português)", "pt-BR"),
    lang("fr", "Bahasa Prancis (Français)", "fr-FR"),
    lang("ru", "Bahasa Rusia (Русский)", "ru-RU"),
    lang("es", "Bahasa Spanyol (Español)", "es-419"),
    lang("th", "Bahasa Thai (ไทย)", "th-TH"),
    lang("tr", "Bahasa Turki (Türkçe)", "tr-TR"),
    lang("vi", "Bahasa Vietnam (Tiếng Việt)", "vi-VN"),
];

fn find(code: &str) -> Option<&'static Language> {
    LANGUAGES.iter().find(|l| l.code == code.trim())
}

/// `None` lets Google detect the language, which also handles mixed speech.
pub fn google_code(code: &str) -> Option<&'static str> {
    find(code).map(|l| l.google)
}

/// The sentence that tells the AI which language to write in.
pub fn writing_rule(notes_language: &str) -> String {
    if notes_language == SAME_AS_MEETING {
        return "Tulis semuanya dalam bahasa yang paling banyak dipakai pembicara di transkrip. \
                Petunjuk ini dan label pembicara memakai Bahasa Indonesia, tetapi itu bukan bahasa rapatnya."
            .to_string();
    }
    let name = find(notes_language).map_or(LANGUAGES[0].name, |l| l.name);
    format!("Tulis semuanya dalam {name}, apa pun bahasa yang dipakai di transkrip.")
}

/// The language the notes ended up in, so exports can use matching headings.
pub fn resolve_notes_language(setting: &str, reported: Option<&str>, meeting: &str) -> String {
    if setting != SAME_AS_MEETING {
        return find(setting).map_or("id", |l| l.code).to_string();
    }
    // The AI may answer "es", "ES" or "es-MX".
    let reported = reported
        .map(|r| r.trim().to_lowercase())
        .and_then(|r| r.split(['-', '_']).next().map(str::to_string))
        .filter(|r| r.len() == 2 && r.chars().all(|c| c.is_ascii_lowercase()));
    reported
        .or_else(|| find(meeting).map(|l| l.code.to_string()))
        .unwrap_or_else(|| "id".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_language_follows_the_setting_then_the_meeting() {
        assert_eq!(resolve_notes_language("es", Some("id"), "id"), "es");
        assert_eq!(resolve_notes_language("same", Some("ES-mx"), "auto"), "es");
        assert_eq!(resolve_notes_language("same", Some("Spanyol"), "ja"), "ja");
        assert_eq!(resolve_notes_language("same", None, "auto"), "id");
        assert_eq!(resolve_notes_language("", None, "en"), "id");
    }

    #[test]
    fn writing_rule_names_the_language() {
        assert!(writing_rule("es").contains("Español"));
        assert!(writing_rule("id").contains("Bahasa Indonesia"));
        assert!(writing_rule("same").contains("paling banyak dipakai"));
        assert_eq!(google_code("tl"), Some("fil-PH"));
        assert_eq!(google_code("auto"), None);
    }
}
