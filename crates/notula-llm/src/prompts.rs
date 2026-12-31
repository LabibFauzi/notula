use crate::languages::writing_rule;
use notula_store::{Bookmark, TranscriptSegment};

/// Format milliseconds as `MM:SS` or `HH:MM:SS`.
pub fn format_timestamp(ms: u64) -> String {
    let total_secs = ms / 1000;
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    let s = total_secs % 60;
    if h > 0 {
        format!("{:02}:{:02}:{:02}", h, m, s)
    } else {
        format!("{:02}:{:02}", m, s)
    }
}

pub fn format_transcript_lines(segments: &[TranscriptSegment]) -> Vec<String> {
    segments
        .iter()
        .map(|seg| {
            format!(
                "[{}] {}: {}",
                format_timestamp(seg.start_ms),
                seg.speaker.label_id(),
                seg.text.trim()
            )
        })
        .collect()
}

pub fn format_bookmarks_block(bookmarks: &[Bookmark]) -> String {
    if bookmarks.is_empty() {
        return "Tidak ada momen yang ditandai secara manual.".to_string();
    }
    bookmarks
        .iter()
        .map(|b| {
            let label = b
                .label
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("Momen penting");
            format!("- [{}] {}", format_timestamp(b.timestamp_ms), label)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn system_prompt_structured(notes_language: &str) -> String {
    r#"Anda adalah notulis rapat profesional.
Tugas Anda adalah menyusun notulensi yang ringkas, objektif, dan langsung bisa ditindaklanjuti dari transkrip rapat (yang bisa berbahasa apa saja atau mencampur beberapa bahasa).

ATURAN KETAT:
1. Jawab HANYA dalam JSON valid tanpa teks tambahan di luar JSON.
2. @RULE@ Gunakan bahasa yang jernih, natural, dan lugas (hindari bahasa klise atau berlebihan). Hanya "quote" yang tetap dalam bahasa aslinya.
3. Prioritaskan konteks di sekitar timestamp "Momen yang Ditandai" jika tersedia.
4. Tulis hanya yang benar-benar dibicarakan. Isi null atau daftar kosong jika tidak disebut, jangan menebak nama atau tenggat.
5. Perbaiki salah dengar yang jelas dari konteks, tanpa mengubah makna.
6. Skema JSON wajib (nama kolom jangan diterjemahkan):
{
  "language": "Kode dua huruf bahasa notulensi ini, misalnya id, en, atau es",
  "title": "Judul rapat 3-7 kata sesuai isinya",
  "brief": "Ringkasan singkat 2-4 kalimat padat mengenai inti rapat.",
  "decisions": ["Keputusan utama 1", "Keputusan utama 2"],
  "action_items": [
    {
      "task": "Deskripsi tugas spesifik",
      "pic": "Nama penanggung jawab atau null",
      "due_date": "Tenggat waktu jika disebut atau null"
    }
  ],
  "moments": [
    {
      "timestamp_ms": 120000,
      "quote": "Kutipan singkat penting di sekitar bookmark",
      "note": "Alasan momen ini penting"
    }
  ]
}"#
    .replace("@RULE@", &writing_rule(notes_language))
}

pub fn map_chunk_prompt(
    chunk_index: usize,
    total_chunks: usize,
    chunk_text: &str,
    notes_language: &str,
) -> String {
    format!(
        r#"Ini adalah bagian {}/{} dari transkrip rapat panjang.
Rangkum bagian ini secara faktual. {} Isi poin:
1. Topik utama yang dibahas
2. Keputusan sementara (jika ada)
3. Action items (tugas, PIC, tenggat jika disebut)
4. Kutipan penting beserta timestamp-nya

Transkrip Bagian {}/{}:
{}"#,
        chunk_index + 1,
        total_chunks,
        writing_rule(notes_language),
        chunk_index + 1,
        total_chunks,
        chunk_text
    )
}

pub fn reduce_prompt(title: &str, chunk_summaries: &[String], bookmarks: &[Bookmark]) -> String {
    let combined = chunk_summaries
        .iter()
        .enumerate()
        .map(|(i, s)| format!("### Bagian {}\n{}", i + 1, s))
        .collect::<Vec<_>>()
        .join("\n\n");

    format!(
        r#"Judul Rapat: {}

Momen yang Ditandai Pengguna (Prioritas Tinggi):
{}

Gabungkan seluruh rangkuman parsial berikut menjadi satu notulensi akhir yang koheren sesuai skema JSON yang diminta:

{}"#,
        title,
        format_bookmarks_block(bookmarks),
        combined
    )
}

pub fn single_pass_prompt(
    title: &str,
    segments: &[TranscriptSegment],
    bookmarks: &[Bookmark],
) -> String {
    let transcript = format_transcript_lines(segments).join("\n");
    format!(
        r#"Judul Rapat: {}

Momen yang Ditandai Pengguna (Prioritas Tinggi):
{}

Transkrip Rapat:
{}"#,
        title,
        format_bookmarks_block(bookmarks),
        transcript
    )
}

/// Emergency fallback: 1-click copyable prompt + full transcript for pasting into free web chats
/// when all APIs hit rate limits and Ollama is not running.
pub fn build_emergency_copy_prompt(
    title: &str,
    segments: &[TranscriptSegment],
    bookmarks: &[Bookmark],
    notes_language: &str,
) -> String {
    let transcript = format_transcript_lines(segments).join("\n");
    format!(
        r#"Tolong susun notulensi rapat berikut dengan ringkas dan profesional. {} Terjemahkan juga judul bagiannya. Formatnya:
1. **Ringkasan Singkat** (2-4 kalimat padat)
2. **Keputusan Utama** (bullet point)
3. **Action Items / Tindak Lanjut** (checklist dengan Tugas, PIC, dan Tenggat)
4. **Momen yang Ditandai** (kutipan & penjelasan di sekitar timestamp bookmark)

Judul Rapat: {}

Momen yang Ditandai:
{}

Transkrip:
{}"#,
        writing_rule(notes_language),
        title,
        format_bookmarks_block(bookmarks),
        transcript
    )
}

/// Split formatted transcript lines into chunks under `max_chars` without breaking mid-line.
pub fn chunk_transcript_lines(lines: &[String], max_chars: usize) -> Vec<String> {
    if lines.is_empty() {
        return Vec::new();
    }
    let mut chunks = Vec::new();
    let mut current = String::new();

    for line in lines {
        if !current.is_empty() && current.len() + line.len() + 1 > max_chars {
            chunks.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push('\n');
        }
        current.push_str(line);
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_chunking_splits_long_transcripts() {
        let lines: Vec<String> = (0..100)
            .map(|i| format!("[00:{:02}] Anda: Ini adalah kalimat rapat nomor {}.", i % 60, i))
            .collect();
        let chunks = chunk_transcript_lines(&lines, 600);
        assert!(chunks.len() > 3);
        for c in &chunks {
            assert!(c.len() <= 600);
        }
    }
}
