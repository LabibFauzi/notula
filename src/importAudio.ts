import { api } from "./api";
import type { Meeting } from "./types";

const RATE = 16_000;
const CHUNK_SAMPLES = 2 * 1024 * 1024;

/**
 * Bring in a recording made elsewhere, such as a phone. The webview's own decoder handles
 * MP3, M4A, OGG, WAV and WebM, so no converter has to be installed.
 */
export async function importAudio(file: File): Promise<Meeting> {
  let decoded: AudioBuffer;
  try {
    const ctx = new OfflineAudioContext(1, 1, RATE);
    decoded = await ctx.decodeAudioData(await file.arrayBuffer());
  } catch {
    throw new Error(
      `${file.name} tidak bisa dibaca. Pakai MP3, M4A, WAV, OGG, atau WebM.`
    );
  }

  const channels = Array.from({ length: decoded.numberOfChannels }, (_, i) =>
    decoded.getChannelData(i)
  );
  const title = file.name.replace(/\.[^.]+$/, "");
  const meeting = await api.createBlankMeeting(title, "in_person");
  try {
    for (let start = 0; start < decoded.length; start += CHUNK_SAMPLES) {
      const pcm = new Int16Array(Math.min(CHUNK_SAMPLES, decoded.length - start));
      for (let i = 0; i < pcm.length; i++) {
        let sum = 0;
        for (const ch of channels) sum += ch[start + i];
        const mono = sum / channels.length;
        pcm[i] = Math.max(-1, Math.min(1, mono)) * 32_767;
      }
      await api.importChunk(meeting.id, new Uint8Array(pcm.buffer));
    }
    return await api.finishImport(meeting.id);
  } catch (err) {
    await api.deleteMeeting(meeting.id).catch(() => {});
    throw err;
  }
}
