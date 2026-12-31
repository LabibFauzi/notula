use crate::models::*;
use anyhow::{Context, Result};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;
use uuid::Uuid;

pub struct Store {
    conn: Mutex<Connection>,
}

impl Store {
    pub fn open<P: AsRef<Path>>(db_path: P) -> Result<Self> {
        if let Some(parent) = db_path.as_ref().parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("Failed to create db directory {:?}", parent))?;
        }
        let conn = Connection::open(db_path).context("Failed to open SQLite database")?;
        Self::init_connection(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory().context("Failed to open in-memory SQLite")?;
        Self::init_connection(conn)
    }

    fn init_connection(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;
            PRAGMA synchronous = NORMAL;

            CREATE TABLE IF NOT EXISTS meetings (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                mode TEXT NOT NULL,
                status TEXT NOT NULL,
                duration_ms INTEGER NOT NULL DEFAULT 0,
                audio_path TEXT,
                mic_wav_path TEXT,
                loopback_wav_path TEXT,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS transcript_segments (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
                start_ms INTEGER NOT NULL,
                end_ms INTEGER NOT NULL,
                speaker TEXT NOT NULL,
                text TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_segments_meeting ON transcript_segments(meeting_id, start_ms);

            CREATE TABLE IF NOT EXISTS bookmarks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
                timestamp_ms INTEGER NOT NULL,
                label TEXT,
                created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_bookmarks_meeting ON bookmarks(meeting_id, timestamp_ms);

            CREATE TABLE IF NOT EXISTS summaries (
                meeting_id TEXT PRIMARY KEY REFERENCES meetings(id) ON DELETE CASCADE,
                brief TEXT NOT NULL,
                decisions_json TEXT NOT NULL,
                moments_json TEXT NOT NULL,
                provider_used TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS action_items (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
                task TEXT NOT NULL,
                pic TEXT,
                due_date TEXT,
                completed INTEGER NOT NULL DEFAULT 0,
                sort_order INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_actions_meeting ON action_items(meeting_id, sort_order);

            CREATE TABLE IF NOT EXISTS app_settings (
                key TEXT PRIMARY KEY,
                value_json TEXT NOT NULL
            );

            CREATE VIRTUAL TABLE IF NOT EXISTS meetings_fts USING fts5(
                meeting_id UNINDEXED,
                title,
                summary_text,
                transcript_text,
                tokenize = 'unicode61'
            );
            "#,
        )
        .context("Failed to initialize database schema")?;
        Self::add_manual_flag(&conn)?;
        Self::add_summary_language(&conn)?;

        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn add_summary_language(conn: &Connection) -> Result<()> {
        let exists: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('summaries') WHERE name = 'language'",
            [],
            |row| row.get(0),
        )?;
        if exists == 0 {
            conn.execute("ALTER TABLE summaries ADD COLUMN language TEXT", [])?;
        }
        Ok(())
    }

    /// Databases from v0.1.0 do not record who wrote an action item. Existing rows count as
    /// written by the AI, which is how they were treated before.
    fn add_manual_flag(conn: &Connection) -> Result<()> {
        let exists: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('action_items') WHERE name = 'manual'",
            [],
            |row| row.get(0),
        )?;
        if exists == 0 {
            conn.execute(
                "ALTER TABLE action_items ADD COLUMN manual INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }
        Ok(())
    }

    pub fn create_meeting(
        &self,
        title: Option<&str>,
        mode: RecordingMode,
        status: MeetingStatus,
    ) -> Result<Meeting> {
        let now = Utc::now().to_rfc3339();
        let id = Uuid::new_v4().to_string();
        let default_title = format!(
            "Rapat {}",
            chrono::Local::now().format("%d %b %Y, %H:%M")
        );
        let final_title = title
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&default_title)
            .to_string();

        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO meetings (id, title, mode, status, duration_ms, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 0, ?5, ?5)",
            params![id, final_title, mode.as_str(), status.as_str(), now],
        )?;
        Self::rebuild_fts_for_meeting_locked(&conn, &id)?;

        Ok(Meeting {
            id,
            title: final_title,
            mode,
            status,
            duration_ms: 0,
            audio_path: None,
            mic_wav_path: None,
            loopback_wav_path: None,
            created_at: now.clone(),
            updated_at: now,
        })
    }

    pub fn list_meetings(&self) -> Result<Vec<Meeting>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, title, mode, status, duration_ms, audio_path, mic_wav_path, loopback_wav_path, created_at, updated_at
             FROM meetings
             ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], row_to_meeting)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_meeting(&self, meeting_id: &str) -> Result<Option<Meeting>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, title, mode, status, duration_ms, audio_path, mic_wav_path, loopback_wav_path, created_at, updated_at
             FROM meetings WHERE id = ?1",
            params![meeting_id],
            row_to_meeting,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn get_meeting_detail(&self, meeting_id: &str) -> Result<Option<MeetingDetail>> {
        let conn = self.conn.lock().unwrap();
        let Some(meeting) = conn
            .query_row(
                "SELECT id, title, mode, status, duration_ms, audio_path, mic_wav_path, loopback_wav_path, created_at, updated_at
                 FROM meetings WHERE id = ?1",
                params![meeting_id],
                row_to_meeting,
            )
            .optional()?
        else {
            return Ok(None);
        };

        let summary = conn
            .query_row(
                "SELECT meeting_id, brief, decisions_json, moments_json, provider_used, updated_at, language
                 FROM summaries WHERE meeting_id = ?1",
                params![meeting_id],
                |row| {
                    let decisions_json: String = row.get(2)?;
                    let moments_json: String = row.get(3)?;
                    Ok(MeetingSummary {
                        meeting_id: row.get(0)?,
                        brief: row.get(1)?,
                        decisions: serde_json::from_str(&decisions_json).unwrap_or_default(),
                        moments: serde_json::from_str(&moments_json).unwrap_or_default(),
                        provider_used: row.get(4)?,
                        updated_at: row.get(5)?,
                        language: row.get(6)?,
                    })
                },
            )
            .optional()?;

        let mut action_stmt = conn.prepare(
            "SELECT id, meeting_id, task, pic, due_date, completed, sort_order
             FROM action_items WHERE meeting_id = ?1 ORDER BY sort_order ASC, id ASC",
        )?;
        let action_items = action_stmt
            .query_map(params![meeting_id], |row| {
                Ok(ActionItem {
                    id: row.get(0)?,
                    meeting_id: row.get(1)?,
                    task: row.get(2)?,
                    pic: row.get(3)?,
                    due_date: row.get(4)?,
                    completed: row.get::<_, i64>(5)? != 0,
                    sort_order: row.get(6)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let mut seg_stmt = conn.prepare(
            "SELECT id, meeting_id, start_ms, end_ms, speaker, text
             FROM transcript_segments WHERE meeting_id = ?1 ORDER BY start_ms ASC, id ASC",
        )?;
        let segments = seg_stmt
            .query_map(params![meeting_id], |row| {
                let speaker_str: String = row.get(4)?;
                Ok(TranscriptSegment {
                    id: row.get(0)?,
                    meeting_id: row.get(1)?,
                    start_ms: row.get::<_, i64>(2)? as u64,
                    end_ms: row.get::<_, i64>(3)? as u64,
                    speaker: Speaker::from_str(&speaker_str),
                    text: row.get(5)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let mut bm_stmt = conn.prepare(
            "SELECT id, meeting_id, timestamp_ms, label, created_at
             FROM bookmarks WHERE meeting_id = ?1 ORDER BY timestamp_ms ASC, id ASC",
        )?;
        let bookmarks = bm_stmt
            .query_map(params![meeting_id], |row| {
                Ok(Bookmark {
                    id: row.get(0)?,
                    meeting_id: row.get(1)?,
                    timestamp_ms: row.get::<_, i64>(2)? as u64,
                    label: row.get(3)?,
                    created_at: row.get(4)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        Ok(Some(MeetingDetail {
            meeting,
            summary,
            action_items,
            segments,
            bookmarks,
        }))
    }

    pub fn update_meeting_title(&self, meeting_id: &str, title: &str) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE meetings SET title = ?1, updated_at = ?2 WHERE id = ?3",
            params![title.trim(), now, meeting_id],
        )?;
        Self::rebuild_fts_for_meeting_locked(&conn, meeting_id)?;
        Ok(())
    }

    pub fn update_meeting_status(
        &self,
        meeting_id: &str,
        status: MeetingStatus,
        duration_ms: Option<u64>,
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().unwrap();
        if let Some(dur) = duration_ms {
            conn.execute(
                "UPDATE meetings SET status = ?1, duration_ms = ?2, updated_at = ?3 WHERE id = ?4",
                params![status.as_str(), dur as i64, now, meeting_id],
            )?;
        } else {
            conn.execute(
                "UPDATE meetings SET status = ?1, updated_at = ?2 WHERE id = ?3",
                params![status.as_str(), now, meeting_id],
            )?;
        }
        Ok(())
    }

    pub fn update_meeting_audio_paths(
        &self,
        meeting_id: &str,
        audio_path: Option<&str>,
        mic_wav_path: Option<&str>,
        loopback_wav_path: Option<&str>,
        duration_ms: u64,
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE meetings
             SET audio_path = ?1, mic_wav_path = ?2, loopback_wav_path = ?3, duration_ms = ?4, updated_at = ?5
             WHERE id = ?6",
            params![
                audio_path,
                mic_wav_path,
                loopback_wav_path,
                duration_ms as i64,
                now,
                meeting_id
            ],
        )?;
        Ok(())
    }

    pub fn clear_meeting_audio_paths(&self, meeting_id: &str) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE meetings SET audio_path = NULL, mic_wav_path = NULL, loopback_wav_path = NULL, updated_at = ?1 WHERE id = ?2",
            params![now, meeting_id],
        )?;
        Ok(())
    }

    pub fn delete_meeting(&self, meeting_id: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM meetings_fts WHERE meeting_id = ?1", params![meeting_id])?;
        conn.execute("DELETE FROM meetings WHERE id = ?1", params![meeting_id])?;
        Ok(())
    }

    /// Find meetings that were left in `recording` status due to an unexpected crash/power loss.
    pub fn find_recoverable_meetings(&self) -> Result<Vec<Meeting>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, title, mode, status, duration_ms, audio_path, mic_wav_path, loopback_wav_path, created_at, updated_at
             FROM meetings WHERE status = 'recording' ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], row_to_meeting)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Replace all transcript segments for a meeting safely inside a transaction BEFORE calling LLM.
    pub fn save_transcript(
        &self,
        meeting_id: &str,
        segments: &[NewTranscriptSegment],
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM transcript_segments WHERE meeting_id = ?1",
            params![meeting_id],
        )?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO transcript_segments (meeting_id, start_ms, end_ms, speaker, text)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for seg in segments {
                stmt.execute(params![
                    meeting_id,
                    seg.start_ms as i64,
                    seg.end_ms as i64,
                    seg.speaker.as_str(),
                    seg.text.trim(),
                ])?;
            }
        }
        tx.execute(
            "UPDATE meetings SET status = 'transcribed', updated_at = ?1 WHERE id = ?2",
            params![now, meeting_id],
        )?;
        tx.commit()?;
        Self::rebuild_fts_for_meeting_locked(&conn, meeting_id)?;
        Ok(())
    }

    pub fn add_bookmark(
        &self,
        meeting_id: &str,
        timestamp_ms: u64,
        label: Option<&str>,
    ) -> Result<Bookmark> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO bookmarks (meeting_id, timestamp_ms, label, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![meeting_id, timestamp_ms as i64, label, now],
        )?;
        let id = conn.last_insert_rowid();
        Ok(Bookmark {
            id,
            meeting_id: meeting_id.to_string(),
            timestamp_ms,
            label: label.map(ToOwned::to_owned),
            created_at: now,
        })
    }

    /// Store generated notes. Action items the user added or edited are kept, and tasks already
    /// ticked off stay ticked, so writing the notes again never throws away their work.
    pub fn save_summary(
        &self,
        meeting_id: &str,
        brief: &str,
        decisions: &[String],
        moments: &[BookmarkedMoment],
        action_items: &[NewActionItem],
        provider_used: &str,
        language: Option<&str>,
    ) -> Result<MeetingSummary> {
        let now = Utc::now().to_rfc3339();
        let decisions_json = serde_json::to_string(decisions)?;
        let moments_json = serde_json::to_string(moments)?;

        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO summaries (meeting_id, brief, decisions_json, moments_json, provider_used, updated_at, language)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(meeting_id) DO UPDATE SET
                brief = excluded.brief,
                decisions_json = excluded.decisions_json,
                moments_json = excluded.moments_json,
                provider_used = excluded.provider_used,
                updated_at = excluded.updated_at,
                language = excluded.language",
            params![meeting_id, brief, decisions_json, moments_json, provider_used, now, language],
        )?;

        let task_keys = |sql: &str| -> Result<HashSet<String>> {
            let mut stmt = tx.prepare(sql)?;
            let rows = stmt.query_map(params![meeting_id], |row| row.get::<_, String>(0))?;
            rows.map(|r| Ok(r?.trim().to_lowercase())).collect()
        };
        let done =
            task_keys("SELECT task FROM action_items WHERE meeting_id = ?1 AND completed = 1")?;
        let kept = task_keys("SELECT task FROM action_items WHERE meeting_id = ?1 AND manual = 1")?;
        tx.execute(
            "DELETE FROM action_items WHERE meeting_id = ?1 AND manual = 0",
            params![meeting_id],
        )?;
        tx.execute(
            "UPDATE action_items SET sort_order = sort_order + 1000 WHERE meeting_id = ?1 AND sort_order < 1000",
            params![meeting_id],
        )?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO action_items (meeting_id, task, pic, due_date, completed, sort_order)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for (idx, item) in action_items.iter().enumerate() {
                let key = item.task.trim().to_lowercase();
                if kept.contains(&key) {
                    continue;
                }
                stmt.execute(params![
                    meeting_id,
                    item.task.trim(),
                    item.pic.as_deref(),
                    item.due_date.as_deref(),
                    item.completed || done.contains(&key),
                    idx as i32,
                ])?;
            }
        }

        tx.execute(
            "UPDATE meetings SET status = 'completed', updated_at = ?1 WHERE id = ?2",
            params![now, meeting_id],
        )?;
        tx.commit()?;
        Self::rebuild_fts_for_meeting_locked(&conn, meeting_id)?;

        Ok(MeetingSummary {
            meeting_id: meeting_id.to_string(),
            brief: brief.to_string(),
            decisions: decisions.to_vec(),
            moments: moments.to_vec(),
            provider_used: provider_used.to_string(),
            updated_at: now,
            language: language.map(str::to_string),
        })
    }

    pub fn update_summary_content(
        &self,
        meeting_id: &str,
        brief: &str,
        decisions: &[String],
        moments: &[BookmarkedMoment],
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let decisions_json = serde_json::to_string(decisions)?;
        let moments_json = serde_json::to_string(moments)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO summaries (meeting_id, brief, decisions_json, moments_json, provider_used, updated_at)
             VALUES (?1, ?2, ?3, ?4, 'manual', ?5)
             ON CONFLICT(meeting_id) DO UPDATE SET
                brief = excluded.brief,
                decisions_json = excluded.decisions_json,
                moments_json = excluded.moments_json,
                updated_at = excluded.updated_at",
            params![meeting_id, brief, decisions_json, moments_json, now],
        )?;
        Self::rebuild_fts_for_meeting_locked(&conn, meeting_id)?;
        Ok(())
    }

    pub fn add_action_item(&self, meeting_id: &str, item: &NewActionItem) -> Result<ActionItem> {
        let conn = self.conn.lock().unwrap();
        let max_order: i32 = conn
            .query_row(
                "SELECT COALESCE(MAX(sort_order), -1) FROM action_items WHERE meeting_id = ?1",
                params![meeting_id],
                |row| row.get(0),
            )
            .unwrap_or(-1);
        let sort_order = max_order + 1;
        conn.execute(
            "INSERT INTO action_items (meeting_id, task, pic, due_date, completed, sort_order, manual)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1)",
            params![
                meeting_id,
                item.task.trim(),
                item.pic.as_deref(),
                item.due_date.as_deref(),
                if item.completed { 1 } else { 0 },
                sort_order
            ],
        )?;
        let id = conn.last_insert_rowid();
        Ok(ActionItem {
            id,
            meeting_id: meeting_id.to_string(),
            task: item.task.trim().to_string(),
            pic: item.pic.clone(),
            due_date: item.due_date.clone(),
            completed: item.completed,
            sort_order,
        })
    }

    pub fn update_action_item(
        &self,
        action_id: i64,
        task: &str,
        pic: Option<&str>,
        due_date: Option<&str>,
    ) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE action_items SET task = ?1, pic = ?2, due_date = ?3, manual = 1 WHERE id = ?4",
            params![task.trim(), pic, due_date, action_id],
        )?;
        Ok(())
    }

    /// Correct one transcript line.
    pub fn update_segment(&self, segment_id: i64, speaker: Speaker, text: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE transcript_segments SET speaker = ?1, text = ?2 WHERE id = ?3",
            params![speaker.as_str(), text.trim(), segment_id],
        )?;
        let meeting_id: Option<String> = conn
            .query_row(
                "SELECT meeting_id FROM transcript_segments WHERE id = ?1",
                params![segment_id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(id) = meeting_id {
            Self::rebuild_fts_for_meeting_locked(&conn, &id)?;
        }
        Ok(())
    }

    pub fn toggle_action_item(&self, action_id: i64, completed: bool) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE action_items SET completed = ?1 WHERE id = ?2",
            params![if completed { 1 } else { 0 }, action_id],
        )?;
        Ok(())
    }

    pub fn delete_action_item(&self, action_id: i64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM action_items WHERE id = ?1", params![action_id])?;
        Ok(())
    }

    /// Instant full-text search across meeting titles, summaries, decisions, and transcripts using SQLite FTS5.
    pub fn search_meetings(&self, query: &str, limit: usize) -> Result<Vec<SearchResult>> {
        let cleaned = sanitize_fts_query(query);
        if cleaned.is_empty() {
            return Ok(Vec::new());
        }
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT m.id, m.title, m.created_at, m.duration_ms,
                    snippet(meetings_fts, -1, '', '', '...', 18) AS snip
             FROM meetings_fts
             JOIN meetings m ON m.id = meetings_fts.meeting_id
             WHERE meetings_fts MATCH ?1
             ORDER BY bm25(meetings_fts)
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![cleaned, limit as i64], |row| {
            Ok(SearchResult {
                meeting_id: row.get(0)?,
                title: row.get(1)?,
                created_at: row.get(2)?,
                duration_ms: row.get::<_, i64>(3)? as u64,
                snippet: row.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_settings(&self) -> Result<AppSettings> {
        let conn = self.conn.lock().unwrap();
        let json_opt: Option<String> = conn
            .query_row(
                "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        match json_opt {
            Some(j) => Ok(serde_json::from_str(&j).unwrap_or_default()),
            None => Ok(AppSettings::default()),
        }
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<()> {
        let json = serde_json::to_string(settings)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO app_settings (key, value_json) VALUES ('app_settings', ?1)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
            params![json],
        )?;
        Ok(())
    }

    fn rebuild_fts_for_meeting_locked(conn: &Connection, meeting_id: &str) -> Result<()> {
        conn.execute(
            "DELETE FROM meetings_fts WHERE meeting_id = ?1",
            params![meeting_id],
        )?;

        let title: Option<String> = conn
            .query_row(
                "SELECT title FROM meetings WHERE id = ?1",
                params![meeting_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(title) = title else {
            return Ok(());
        };

        let summary_text: String = conn
            .query_row(
                "SELECT brief || ' ' || decisions_json FROM summaries WHERE meeting_id = ?1",
                params![meeting_id],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or_default();

        let mut seg_stmt = conn.prepare(
            "SELECT text FROM transcript_segments WHERE meeting_id = ?1 ORDER BY start_ms ASC",
        )?;
        let texts: Vec<String> = seg_stmt
            .query_map(params![meeting_id], |row| row.get(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let transcript_text = texts.join(" ");

        conn.execute(
            "INSERT INTO meetings_fts (meeting_id, title, summary_text, transcript_text)
             VALUES (?1, ?2, ?3, ?4)",
            params![meeting_id, title, summary_text, transcript_text],
        )?;
        Ok(())
    }
}

fn row_to_meeting(row: &rusqlite::Row<'_>) -> rusqlite::Result<Meeting> {
    let mode_str: String = row.get(2)?;
    let status_str: String = row.get(3)?;
    Ok(Meeting {
        id: row.get(0)?,
        title: row.get(1)?,
        mode: RecordingMode::from_str(&mode_str),
        status: MeetingStatus::from_str(&status_str),
        duration_ms: row.get::<_, i64>(4)? as u64,
        audio_path: row.get(5)?,
        mic_wav_path: row.get(6)?,
        loopback_wav_path: row.get(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

fn sanitize_fts_query(raw: &str) -> String {
    let tokens: Vec<String> = raw
        .split_whitespace()
        .map(|w| {
            w.chars()
                .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
                .collect::<String>()
        })
        .filter(|w| !w.is_empty())
        .map(|w| format!("\"{}\"*", w))
        .collect();
    tokens.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_store_crud_and_fts5_search() {
        let store = Store::open_in_memory().unwrap();
        let m = store
            .create_meeting(
                Some("Sprint Planning Q3"),
                RecordingMode::Online,
                MeetingStatus::Recording,
            )
            .unwrap();

        // Crash recovery detection while status is recording
        let recoverable = store.find_recoverable_meetings().unwrap();
        assert_eq!(recoverable.len(), 1);
        assert_eq!(recoverable[0].id, m.id);

        // Save transcript safely before LLM
        store
            .save_transcript(
                &m.id,
                &[
                    NewTranscriptSegment {
                        start_ms: 0,
                        end_ms: 4200,
                        speaker: Speaker::You,
                        text: "Kita sepakat migrasi database ke SQLite FTS5 minggu depan.".into(),
                    },
                    NewTranscriptSegment {
                        start_ms: 4500,
                        end_ms: 9100,
                        speaker: Speaker::Other,
                        text: "Oke, saya siapkan benchmark performa pencarian.".into(),
                    },
                ],
            )
            .unwrap();

        // Add bookmark
        let bm = store
            .add_bookmark(&m.id, 4000, Some("Keputusan migrasi"))
            .unwrap();
        assert_eq!(bm.timestamp_ms, 4000);

        // Save summary & action items
        store
            .save_summary(
                &m.id,
                "Tim menyepakati migrasi ke SQLite FTS5 minggu depan.",
                &["Migrasi pencarian lokal ke SQLite FTS5".into()],
                &[BookmarkedMoment {
                    timestamp_ms: 4000,
                    quote: "Kita sepakat migrasi database ke SQLite FTS5 minggu depan.".into(),
                    note: "Keputusan migrasi".into(),
                }],
                &[NewActionItem {
                    task: "Siapkan benchmark pencarian".into(),
                    pic: Some("Budi".into()),
                    due_date: Some("Jumat".into()),
                    completed: false,
                }],
                "Ollama Lokal",
                Some("es"),
            )
            .unwrap();

        // Toggle action item
        let detail = store.get_meeting_detail(&m.id).unwrap().unwrap();
        assert_eq!(detail.action_items.len(), 1);
        store
            .toggle_action_item(detail.action_items[0].id, true)
            .unwrap();
        let detail_after = store.get_meeting_detail(&m.id).unwrap().unwrap();
        assert!(detail_after.action_items[0].completed);

        // Instant FTS5 search
        let hits = store.search_meetings("benchmark", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].meeting_id, m.id);
    }

    fn task(name: &str) -> NewActionItem {
        NewActionItem {
            task: name.into(),
            pic: None,
            due_date: None,
            completed: false,
        }
    }

    #[test]
    fn rewriting_notes_keeps_manual_and_finished_tasks() {
        let store = Store::open_in_memory().unwrap();
        let m = store
            .create_meeting(None, RecordingMode::Online, MeetingStatus::Recorded)
            .unwrap();
        let ai = [task("Kirim proposal"), task("Pesan ruangan")];
        store.save_summary(&m.id, "a", &[], &[], &ai, "x", None).unwrap();
        store.add_action_item(&m.id, &task("Telepon klien")).unwrap();
        let items = store.get_meeting_detail(&m.id).unwrap().unwrap().action_items;
        store.toggle_action_item(items[0].id, true).unwrap();

        let again = [task("Kirim Proposal"), task("Telepon klien"), task("Cek anggaran")];
        store.save_summary(&m.id, "b", &[], &[], &again, "x", None).unwrap();
        let items = store.get_meeting_detail(&m.id).unwrap().unwrap().action_items;
        let got: Vec<_> = items.iter().map(|i| (i.task.as_str(), i.completed)).collect();
        assert_eq!(
            got,
            [("Kirim Proposal", true), ("Cek anggaran", false), ("Telepon klien", false)]
        );
    }

    #[test]
    fn opens_a_database_from_the_previous_version() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE action_items (id INTEGER PRIMARY KEY AUTOINCREMENT, meeting_id TEXT NOT NULL,
             task TEXT NOT NULL, pic TEXT, due_date TEXT, completed INTEGER NOT NULL DEFAULT 0,
             sort_order INTEGER NOT NULL DEFAULT 0);",
        )
        .unwrap();
        let store = Store::init_connection(conn).unwrap();
        let m = store
            .create_meeting(None, RecordingMode::Online, MeetingStatus::Recorded)
            .unwrap();
        store.add_action_item(&m.id, &task("Tes")).unwrap();
    }

    #[test]
    fn corrected_transcript_lines_are_searchable() {
        let store = Store::open_in_memory().unwrap();
        let m = store
            .create_meeting(None, RecordingMode::Online, MeetingStatus::Recorded)
            .unwrap();
        let seg = NewTranscriptSegment {
            start_ms: 0,
            end_ms: 900,
            speaker: Speaker::Unknown,
            text: "Kita pakai pos gres".into(),
        };
        store.save_transcript(&m.id, &[seg]).unwrap();
        let id = store.get_meeting_detail(&m.id).unwrap().unwrap().segments[0].id;
        store.update_segment(id, Speaker::You, "Kita pakai Postgres").unwrap();
        assert_eq!(store.search_meetings("postgres", 5).unwrap().len(), 1);
        let seg = &store.get_meeting_detail(&m.id).unwrap().unwrap().segments[0];
        assert_eq!(seg.speaker, Speaker::You);
    }
}
