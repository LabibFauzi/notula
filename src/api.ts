import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import type {
  ActionItem,
  ApiEndpointConfig,
  AppSettings,
  Bookmark,
  BookmarkedMoment,
  LocalWhisperStatus,
  Meeting,
  MeetingDetail,
  NewActionItem,
  NewTranscriptSegment,
  ProcessOutcome,
  ProviderId,
  RecordingMode,
  RecordingStatusPayload,
  SearchResult,
  Speaker,
  SttReadiness,
  Waveform,
} from "./types";

export const isDesktop = "__TAURI_INTERNALS__" in window;

/** In a plain browser the same UI runs on sample data, so the design can be worked on alone. */
async function call<T>(
  cmd: string,
  args: Record<string, unknown> = {}
): Promise<T> {
  if (isDesktop) return invoke<T>(cmd, args);
  const demo = await import("./demo");
  return demo.handle(cmd, args) as T;
}

export async function on<T>(
  event: string,
  handler: (payload: T) => void
): Promise<UnlistenFn> {
  if (isDesktop) return listen<T>(event, (ev) => handler(ev.payload));
  const demo = await import("./demo");
  return demo.subscribe(event, handler as (p: unknown) => void);
}

export const api = {
  listMeetings: () => call<Meeting[]>("list_meetings"),
  getMeeting: (meetingId: string) =>
    call<MeetingDetail | null>("get_meeting_detail", { meetingId }),
  createBlankMeeting: (title: string | null, mode: RecordingMode) =>
    call<Meeting>("create_blank_meeting", { title, mode }),
  updateTitle: (meetingId: string, title: string) =>
    call<void>("update_meeting_title", { meetingId, title }),
  deleteMeeting: (meetingId: string) =>
    call<void>("delete_meeting", { meetingId }),
  search: (query: string) => call<SearchResult[]>("search_meetings", { query }),

  listRecoverable: () => call<Meeting[]>("check_recoverable_meetings"),
  recover: (meetingId: string) => call<Meeting>("recover_meeting", { meetingId }),

  startRecording: (mode: RecordingMode) =>
    call<Meeting>("start_recording", { title: null, mode }),
  stopRecording: () => call<Meeting>("stop_recording"),
  recordingStatus: () => call<RecordingStatusPayload>("get_recording_status"),
  addBookmark: (label: string) => call<Bookmark>("add_bookmark_now", { label }),
  toggleFloatingBar: (showFloating: boolean) =>
    call<void>("toggle_floating_bar", { showFloating }),

  process: (meetingId: string) =>
    call<ProcessOutcome>("process_recording_now", { meetingId }),
  summarize: (meetingId: string) =>
    call<MeetingDetail>("summarize_meeting", { meetingId }),
  cancelProcessing: () => call<void>("cancel_processing"),
  checkStt: () => call<SttReadiness>("check_stt"),

  saveTranscript: (meetingId: string, segments: NewTranscriptSegment[]) =>
    call<void>("save_manual_transcript", { meetingId, segments }),
  updateSegment: (segmentId: number, speaker: Speaker, text: string) =>
    call<void>("update_segment", { segmentId, speaker, text }),
  updateSummary: (
    meetingId: string,
    brief: string,
    decisions: string[],
    moments: BookmarkedMoment[]
  ) =>
    call<void>("update_summary_content", {
      meetingId,
      brief,
      decisions,
      moments,
    }),

  addAction: (meetingId: string, item: NewActionItem) =>
    call<ActionItem>("add_action_item", { meetingId, item }),
  updateAction: (item: ActionItem) =>
    call<void>("update_action_item", {
      actionId: item.id,
      task: item.task,
      pic: item.pic,
      dueDate: item.due_date,
    }),
  toggleAction: (actionId: number, completed: boolean) =>
    call<void>("toggle_action_item", { actionId, completed }),
  deleteAction: (actionId: number) =>
    call<void>("delete_action_item", { actionId }),

  waveform: (meetingId: string, buckets: number) =>
    call<Waveform | null>("get_waveform", { meetingId, buckets }),
  readAudio: (meetingId: string) =>
    call<ArrayBuffer>("read_audio", { meetingId }),
  importChunk: (meetingId: string, pcm: Uint8Array) => {
    if (!isDesktop) return Promise.resolve();
    return invoke<void>("import_audio_chunk", pcm, {
      headers: { "meeting-id": meetingId },
    });
  },
  finishImport: (meetingId: string) =>
    call<Meeting>("finish_audio_import", { meetingId }),

  getSettings: () => call<AppSettings>("get_settings"),
  saveSettings: (settings: AppSettings) =>
    call<void>("save_settings", { settings }),
  setEndpointKey: (endpointId: string, apiKey: string) =>
    call<void>("set_endpoint_api_key", { endpointId, apiKey }),
  deleteEndpointKey: (endpointId: string) =>
    call<void>("delete_endpoint_api_key", { endpointId }),
  endpointKeys: () => call<Record<string, boolean>>("get_api_key_statuses"),
  setSttKey: (apiKey: string) => call<void>("set_stt_api_key", { apiKey }),
  hasSttKey: () => call<boolean>("has_stt_api_key"),
  testEndpoint: (endpoint: ApiEndpointConfig) =>
    call<string>("test_endpoint_connection", { endpoint }),

  localWhisper: () => call<LocalWhisperStatus>("get_local_whisper"),
  downloadModel: (file: string) =>
    call<string>("download_whisper_model", { file }),
  cancelDownload: () => call<void>("cancel_model_download"),
  deleteModel: (file: string) => call<void>("delete_whisper_model", { file }),

  openKeyPage: (providerId: ProviderId) => call<void>("open_key_page", { providerId }),
  connectProvider: (providerId: ProviderId, apiKey: string) =>
    call<AppSettings>("connect_provider", { providerId, apiKey }),

  whatsappText: (meetingId: string) =>
    call<string>("get_export_whatsapp", { meetingId }),
  promptText: (meetingId: string) =>
    call<string>("get_emergency_prompt", { meetingId }),
  exportFile: (meetingId: string, format: "md" | "docx", destPath: string) =>
    call<void>("export_meeting_file", { meetingId, format, destPath }),

  copy: async (text: string) => {
    if (isDesktop) await writeText(text);
    else await navigator.clipboard.writeText(text);
  },
  pickFile: async (title: string, extensions: string[]) => {
    if (!isDesktop) return null;
    const picked = await open({
      title,
      multiple: false,
      filters: [{ name: title, extensions }],
    });
    return typeof picked === "string" ? picked : null;
  },
  pickSavePath: async (name: string, ext: "md" | "docx") => {
    if (!isDesktop) return null;
    return save({
      defaultPath: `${name}.${ext}`,
      filters: [{ name: ext === "md" ? "Markdown" : "Word", extensions: [ext] }],
    });
  },
};

/** Rust errors arrive as plain strings, JavaScript ones as Error objects. */
export function errorText(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}
