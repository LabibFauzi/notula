//! Section names for exports, in the language the notes were written in.

use notula_store::Speaker;

pub struct Labels {
    pub date: &'static str,
    pub duration: &'static str,
    pub brief: &'static str,
    pub decisions: &'static str,
    pub tasks: &'static str,
    pub owner: &'static str,
    pub due: &'static str,
    pub moments: &'static str,
    pub transcript: &'static str,
    /// The user, other participants, unknown.
    speakers: [&'static str; 3],
}

impl Labels {
    /// English when the language has no translation here. Notes without a language are Indonesian.
    pub fn for_language(code: Option<&str>) -> &'static Labels {
        let code = code.unwrap_or("id");
        let pick = |c: &str| TABLE.iter().find(|(k, _)| *k == c).map(|(_, l)| l);
        pick(code).or_else(|| pick("en")).expect("English is in the table")
    }

    pub fn speaker(&self, speaker: &Speaker) -> &'static str {
        match speaker {
            Speaker::You => self.speakers[0],
            Speaker::Other => self.speakers[1],
            Speaker::Unknown => self.speakers[2],
        }
    }
}

const fn labels(t: [&'static str; 9], speakers: [&'static str; 3]) -> Labels {
    Labels {
        date: t[0],
        duration: t[1],
        brief: t[2],
        decisions: t[3],
        tasks: t[4],
        owner: t[5],
        due: t[6],
        moments: t[7],
        transcript: t[8],
        speakers,
    }
}

#[rustfmt::skip]
const TABLE: &[(&str, Labels)] = &[
    ("id", labels(["Tanggal", "Durasi", "Ringkasan Singkat", "Keputusan Utama", "Action Items", "PIC", "Tenggat", "Momen yang Ditandai", "Transkrip"], ["Anda", "Peserta Lain", "Pembicara"])),
    ("en", labels(["Date", "Duration", "Summary", "Key Decisions", "Action Items", "Owner", "Due", "Bookmarked Moments", "Transcript"], ["You", "Other Participants", "Speaker"])),
    ("es", labels(["Fecha", "Duración", "Resumen", "Decisiones principales", "Tareas", "Responsable", "Fecha límite", "Momentos destacados", "Transcripción"], ["Tú", "Otros participantes", "Hablante"])),
    ("ms", labels(["Tarikh", "Tempoh", "Ringkasan", "Keputusan Utama", "Tindakan Susulan", "Penanggungjawab", "Tarikh Akhir", "Detik Bertanda", "Transkrip"], ["Anda", "Peserta Lain", "Penutur"])),
    ("pt", labels(["Data", "Duração", "Resumo", "Principais decisões", "Tarefas", "Responsável", "Prazo", "Momentos marcados", "Transcrição"], ["Você", "Outros participantes", "Falante"])),
    ("fr", labels(["Date", "Durée", "Résumé", "Décisions principales", "Tâches", "Responsable", "Échéance", "Moments marqués", "Transcription"], ["Vous", "Autres participants", "Intervenant"])),
    ("de", labels(["Datum", "Dauer", "Zusammenfassung", "Wichtige Entscheidungen", "Aufgaben", "Zuständig", "Frist", "Markierte Momente", "Transkript"], ["Sie", "Andere Teilnehmende", "Sprecher"])),
    ("it", labels(["Data", "Durata", "Riepilogo", "Decisioni principali", "Attività", "Responsabile", "Scadenza", "Momenti contrassegnati", "Trascrizione"], ["Tu", "Altri partecipanti", "Interlocutore"])),
    ("nl", labels(["Datum", "Duur", "Samenvatting", "Belangrijkste besluiten", "Actiepunten", "Verantwoordelijke", "Deadline", "Gemarkeerde momenten", "Transcript"], ["Jij", "Andere deelnemers", "Spreker"])),
    ("ja", labels(["日付", "所要時間", "要約", "主な決定事項", "タスク", "担当者", "期限", "マークした場面", "文字起こし"], ["あなた", "他の参加者", "話者"])),
    ("ko", labels(["날짜", "소요 시간", "요약", "주요 결정 사항", "할 일", "담당자", "기한", "표시한 순간", "녹취록"], ["나", "다른 참석자", "화자"])),
    ("zh", labels(["日期", "时长", "摘要", "主要决定", "待办事项", "负责人", "截止日期", "标记的时刻", "文字记录"], ["您", "其他参会者", "发言人"])),
    ("ar", labels(["التاريخ", "المدة", "الملخص", "القرارات الرئيسية", "المهام", "المسؤول", "الموعد النهائي", "اللحظات المحددة", "النص"], ["أنت", "مشاركون آخرون", "متحدث"])),
];
