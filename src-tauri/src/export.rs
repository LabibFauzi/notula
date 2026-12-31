use crate::labels::Labels;
use anyhow::Result;
use notula_llm::format_timestamp;
use notula_store::MeetingDetail;
use std::io::{Cursor, Write};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

fn labels(detail: &MeetingDetail) -> &'static Labels {
    Labels::for_language(detail.summary.as_ref().and_then(|s| s.language.as_deref()))
}

/// Format meeting notes cleanly for WhatsApp / Slack (`*bold*`, bullet points, checklists).
pub fn format_whatsapp(detail: &MeetingDetail) -> String {
    let l = labels(detail);
    let mut out = String::new();
    out.push_str(&format!("*{}*\n", detail.meeting.title));
    out.push_str(&format!(
        "{}: {}\n\n",
        l.duration,
        format_timestamp(detail.meeting.duration_ms)
    ));

    if let Some(ref summary) = detail.summary {
        if !summary.brief.trim().is_empty() {
            out.push_str(&format!("*{}*\n", l.brief));
            out.push_str(summary.brief.trim());
            out.push_str("\n\n");
        }
        if !summary.decisions.is_empty() {
            out.push_str(&format!("*{}*\n", l.decisions));
            for d in &summary.decisions {
                out.push_str(&format!("• {}\n", d));
            }
            out.push('\n');
        }
    }

    if !detail.action_items.is_empty() {
        out.push_str(&format!("*{}*\n", l.tasks));
        for item in &detail.action_items {
            let check = if item.completed { "[x]" } else { "[ ]" };
            let mut meta = Vec::new();
            if let Some(ref pic) = item.pic {
                if !pic.trim().is_empty() {
                    meta.push(format!("{}: {}", l.owner, pic));
                }
            }
            if let Some(ref due) = item.due_date {
                if !due.trim().is_empty() {
                    meta.push(format!("{}: {}", l.due, due));
                }
            }
            if meta.is_empty() {
                out.push_str(&format!("{} {}\n", check, item.task));
            } else {
                out.push_str(&format!("{} {} ({})\n", check, item.task, meta.join(" | ")));
            }
        }
        out.push('\n');
    }

    if let Some(ref summary) = detail.summary {
        if !summary.moments.is_empty() {
            out.push_str(&format!("*{}*\n", l.moments));
            for m in &summary.moments {
                out.push_str(&format!(
                    "• [{}] \"{}\" — {}\n",
                    format_timestamp(m.timestamp_ms),
                    m.quote,
                    m.note
                ));
            }
        }
    }

    out.trim().to_string()
}

/// Format meeting notes as Obsidian / Notion compatible Markdown (`.md`).
pub fn format_markdown(detail: &MeetingDetail) -> String {
    let l = labels(detail);
    let mut out = String::new();
    out.push_str("---\n");
    out.push_str(&format!("title: \"{}\"\n", detail.meeting.title.replace('"', "\\\"")));
    out.push_str(&format!("date: {}\n", detail.meeting.created_at));
    out.push_str(&format!("duration: {}\n", format_timestamp(detail.meeting.duration_ms)));
    out.push_str("source: Notula\n");
    out.push_str("---\n\n");

    out.push_str(&format!("# {}\n\n", detail.meeting.title));

    if let Some(ref summary) = detail.summary {
        out.push_str(&format!("## {}\n\n", l.brief));
        out.push_str(summary.brief.trim());
        out.push_str("\n\n");

        if !summary.decisions.is_empty() {
            out.push_str(&format!("## {}\n\n", l.decisions));
            for d in &summary.decisions {
                out.push_str(&format!("- {}\n", d));
            }
            out.push('\n');
        }
    }

    if !detail.action_items.is_empty() {
        out.push_str(&format!("## {}\n\n", l.tasks));
        for item in &detail.action_items {
            let box_str = if item.completed { "[x]" } else { "[ ]" };
            let mut suffix = String::new();
            if let Some(ref pic) = item.pic {
                if !pic.trim().is_empty() {
                    suffix.push_str(&format!(" — **{}:** {}", l.owner, pic));
                }
            }
            if let Some(ref due) = item.due_date {
                if !due.trim().is_empty() {
                    suffix.push_str(&format!(" *({}: {})*", l.due, due));
                }
            }
            out.push_str(&format!("- {} {}{}\n", box_str, item.task, suffix));
        }
        out.push('\n');
    }

    if let Some(ref summary) = detail.summary {
        if !summary.moments.is_empty() {
            out.push_str(&format!("## {}\n\n", l.moments));
            for m in &summary.moments {
                out.push_str(&format!(
                    "- **[{}]** \"{}\" — {}\n",
                    format_timestamp(m.timestamp_ms),
                    m.quote,
                    m.note
                ));
            }
            out.push('\n');
        }
    }

    if !detail.segments.is_empty() {
        out.push_str(&format!("## {}\n\n", l.transcript));
        for seg in &detail.segments {
            out.push_str(&format!(
                "- `[{}]` **{}:** {}\n",
                format_timestamp(seg.start_ms),
                l.speaker(&seg.speaker),
                seg.text
            ));
        }
    }

    out
}

/// Generate a valid Office Open XML `.docx` file in memory (opens directly in Word / Google Docs).
pub fn export_docx_bytes(detail: &MeetingDetail) -> Result<Vec<u8>> {
    let l = labels(detail);
    let mut paragraphs = Vec::new();
    paragraphs.push(docx_heading(&detail.meeting.title, "Heading1"));
    paragraphs.push(docx_paragraph(&format!(
        "{}: {}  |  {}: {}",
        l.date,
        &detail.meeting.created_at[..detail.meeting.created_at.len().min(10)],
        l.duration,
        format_timestamp(detail.meeting.duration_ms)
    )));

    if let Some(ref summary) = detail.summary {
        paragraphs.push(docx_heading(l.brief, "Heading2"));
        paragraphs.push(docx_paragraph(&summary.brief));

        if !summary.decisions.is_empty() {
            paragraphs.push(docx_heading(l.decisions, "Heading2"));
            for d in &summary.decisions {
                paragraphs.push(docx_paragraph(&format!("• {}", d)));
            }
        }
    }

    if !detail.action_items.is_empty() {
        paragraphs.push(docx_heading(l.tasks, "Heading2"));
        for item in &detail.action_items {
            let mark = if item.completed { "☑" } else { "☐" };
            let pic = item.pic.as_deref().unwrap_or("-");
            let due = item.due_date.as_deref().unwrap_or("-");
            paragraphs.push(docx_paragraph(&format!(
                "{} {} ({}: {}, {}: {})",
                mark, item.task, l.owner, pic, l.due, due
            )));
        }
    }

    if let Some(ref summary) = detail.summary {
        if !summary.moments.is_empty() {
            paragraphs.push(docx_heading(l.moments, "Heading2"));
            for m in &summary.moments {
                paragraphs.push(docx_paragraph(&format!(
                    "[{}] \"{}\" — {}",
                    format_timestamp(m.timestamp_ms),
                    m.quote,
                    m.note
                )));
            }
        }
    }

    let document_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    {}
    <w:sectPr/>
  </w:body>
</w:document>"#,
        paragraphs.join("\n")
    );

    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#;

    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#;

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

        zip.start_file("[Content_Types].xml", opts)?;
        zip.write_all(content_types.as_bytes())?;

        zip.start_file("_rels/.rels", opts)?;
        zip.write_all(rels.as_bytes())?;

        zip.start_file("word/document.xml", opts)?;
        zip.write_all(document_xml.as_bytes())?;

        zip.finish()?;
    }

    Ok(cursor.into_inner())
}

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn docx_heading(text: &str, style: &str) -> String {
    format!(
        r#"<w:p><w:pPr><w:pStyle w:val="{}"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>{}</w:t></w:r></w:p>"#,
        style,
        xml_escape(text)
    )
}

fn docx_paragraph(text: &str) -> String {
    format!(
        r#"<w:p><w:r><w:t xml:space="preserve">{}</w:t></w:r></w:p>"#,
        xml_escape(text)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use notula_store::*;

    #[test]
    fn test_exports_whatsapp_markdown_and_docx() {
        let mut detail = MeetingDetail {
            meeting: Meeting {
                id: "m1".into(),
                title: "Review Produk Mingguan".into(),
                mode: RecordingMode::Online,
                status: MeetingStatus::Completed,
                duration_ms: 185_000,
                audio_path: None,
                mic_wav_path: None,
                loopback_wav_path: None,
                created_at: "2026-12-05T10:00:00Z".into(),
                updated_at: "2026-12-05T10:05:00Z".into(),
            },
            summary: Some(MeetingSummary {
                meeting_id: "m1".into(),
                brief: "Menyepakati jadwal rilis v1.0.".into(),
                decisions: vec!["Gunakan SQLite FTS5".into()],
                moments: vec![],
                provider_used: "Ollama Lokal".into(),
                updated_at: "2026-12-05T10:05:00Z".into(),
                language: None,
            }),
            action_items: vec![ActionItem {
                id: 1,
                meeting_id: "m1".into(),
                task: "Uji coba audio loopback".into(),
                pic: Some("Raka".into()),
                due_date: Some("Senin".into()),
                completed: false,
                sort_order: 0,
            }],
            segments: vec![],
            bookmarks: vec![],
        };

        let wa = format_whatsapp(&detail);
        assert!(wa.contains("*Review Produk Mingguan*"));
        assert!(wa.contains("[ ] Uji coba audio loopback"));

        let md = format_markdown(&detail);
        assert!(md.contains("# Review Produk Mingguan"));

        let docx = export_docx_bytes(&detail).unwrap();
        assert!(docx.len() > 200);
        // ZIP magic bytes "PK"
        assert_eq!(&docx[0..2], b"PK");
        assert!(wa.contains("*Keputusan Utama*") && wa.contains("Tenggat: Senin"));

        // Headings follow the language of the notes, with English as the last resort.
        detail.summary.as_mut().unwrap().language = Some("es".into());
        let es = format_whatsapp(&detail);
        assert!(es.contains("*Decisiones principales*") && es.contains("Responsable: Raka"));
        assert!(!es.contains("Tenggat") && !format_markdown(&detail).contains("Ringkasan"));
        detail.summary.as_mut().unwrap().language = Some("fi".into());
        assert!(format_whatsapp(&detail).contains("*Key Decisions*"));
    }
}
