export type RecordingMode = "online" | "in_person";

export type MeetingStatus =
  | "recording"
  | "recorded"
  | "transcribing"
  | "transcribed"
  | "summarizing"
  | "completed"
  | "failed";

export type Speaker = "you" | "other" | "unknown";

export interface Meeting {
  id: string;
  title: string;
  mode: RecordingMode;
  status: MeetingStatus;
  duration_ms: number;
  audio_path: string | null;
  mic_wav_path: string | null;
  loopback_wav_path: string | null;
  created_at: string;
  updated_at: string;
}

export interface TranscriptSegment {
  id: number;
  meeting_id: string;
  start_ms: number;
  end_ms: number;
  speaker: Speaker;
  text: string;
}

export interface NewTranscriptSegment {
  start_ms: number;
  end_ms: number;
  speaker: Speaker;
  text: string;
}

export interface Bookmark {
  id: number;
  meeting_id: string;
  timestamp_ms: number;
  label: string | null;
  created_at: string;
}

export interface BookmarkedMoment {
  timestamp_ms: number;
  quote: string;
  note: string;
}

export interface MeetingSummary {
  meeting_id: string;
  brief: string;
  decisions: string[];
  moments: BookmarkedMoment[];
  provider_used: string;
  updated_at: string;
}

export interface ActionItem {
  id: number;
  meeting_id: string;
  task: string;
  pic: string | null;
  due_date: string | null;
  completed: boolean;
  sort_order: number;
}

export interface NewActionItem {
  task: string;
  pic: string | null;
  due_date: string | null;
  completed: boolean;
}

export interface MeetingDetail {
  meeting: Meeting;
  summary: MeetingSummary | null;
  action_items: ActionItem[];
  segments: TranscriptSegment[];
  bookmarks: Bookmark[];
}

export interface SearchResult {
  meeting_id: string;
  title: string;
  created_at: string;
  duration_ms: number;
  snippet: string;
}

export type ApiFormat = "gemini" | "openai_compatible";

export interface ApiEndpointConfig {
  id: string;
  name: string;
  format: ApiFormat;
  base_url: string;
  model: string;
  enabled: boolean;
}

export type SttMode = "whisper_api" | "whisper_local" | "direct_multimodal";

export interface SttConfig {
  mode: SttMode;
  api_base_url: string;
  api_model: string;
  language: string;
  local_model_path: string | null;
  local_cli_path: string | null;
  vocabulary: string;
  /** Endpoint whose saved key is also used for transcription. */
  key_id: string | null;
}

export interface AppSettings {
  endpoints: ApiEndpointConfig[];
  stt: SttConfig;
  auto_delete_wav: boolean;
  auto_process: boolean;
  theme: string;
  /** Two-letter code, or "same" for the language of the meeting. */
  notes_language: string;
}

export interface AudioLevels {
  mic_rms: number;
  loopback_rms: number;
  elapsed_ms: number;
  dropped_frames: number;
}

export interface RecordingStatusPayload {
  is_recording: boolean;
  meeting_id: string | null;
  mode: RecordingMode | null;
  levels: AudioLevels | null;
}

export interface PipelineStatusEvent {
  meeting_id: string;
  stage: string;
  progress: number | null;
  message: string;
}

export interface AudioDeviceInfo {
  default_mic: string | null;
  default_loopback: string | null;
}

export function formatDuration(ms: number): string {
  const totalSec = Math.floor(ms / 1000);
  const h = Math.floor(totalSec / 3600);
  const m = Math.floor((totalSec % 3600) / 60);
  const s = totalSec % 60;
  const pad = (n: number) => String(n).padStart(2, "0");
  return h > 0 ? `${pad(h)}:${pad(m)}:${pad(s)}` : `${pad(m)}:${pad(s)}`;
}

export interface ProcessOutcome {
  detail: MeetingDetail;
  warning: string | null;
}

export interface Waveform {
  mic: number[];
  loopback: number[] | null;
}

export interface SttReadiness {
  ready: boolean;
  message: string | null;
}

export type ProviderId = "google" | "groq";

export interface WhisperModel {
  file: string;
  label: string;
  note: string;
  recommended: boolean;
  /** Size of the whole install, including the transcription program when it is missing. */
  bytes: number;
  path: string | null;
  active: boolean;
  removable: boolean;
}

export interface LocalWhisperStatus {
  ready: boolean;
  cli_found: boolean;
  active_model: string | null;
  models: WhisperModel[];
}

export interface ModelDownloadEvent {
  file: string;
  received: number;
  total: number;
}

/** "7 menit", "1 jam 12 menit" */
export function formatLength(ms: number): string {
  const min = Math.round(ms / 60_000);
  if (min < 1) return `${Math.round(ms / 1000)} detik`;
  if (min < 60) return `${min} menit`;
  const rest = min % 60;
  return rest ? `${Math.floor(min / 60)} jam ${rest} menit` : `${min / 60} jam`;
}

const dayFormat = new Intl.DateTimeFormat("id-ID", {
  weekday: "long",
  day: "numeric",
  month: "long",
});
const monthFormat = new Intl.DateTimeFormat("id-ID", {
  month: "long",
  year: "numeric",
});
const timeFormat = new Intl.DateTimeFormat("id-ID", {
  hour: "2-digit",
  minute: "2-digit",
});

export function formatDay(iso: string): string {
  return dayFormat.format(new Date(iso));
}

export function formatTime(iso: string): string {
  return timeFormat.format(new Date(iso));
}

/** Heading a meeting belongs under in the sidebar. */
export function dayGroup(iso: string, now = new Date()): string {
  const start = (d: Date) =>
    new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const date = new Date(iso);
  const days = Math.round((start(now) - start(date)) / 86_400_000);
  if (days <= 0) return "Hari ini";
  if (days === 1) return "Kemarin";
  if (days < 7) return "Minggu ini";
  return monthFormat.format(date);
}

export function speakerLabel(speaker: Speaker): string {
  if (speaker === "you") return "Anda";
  return speaker === "other" ? "Peserta" : "Pembicara";
}
