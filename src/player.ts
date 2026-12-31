import { api } from "./api";

/** One audio element for the whole app. Audio is read from disk only when first played. */
class Player {
  private audio = new Audio();
  private url: string | null = null;
  private listeners = new Set<() => void>();
  private frame = 0;
  meetingId: string | null = null;

  constructor() {
    for (const ev of ["play", "pause", "seeked", "ended"]) {
      this.audio.addEventListener(ev, this.changed);
    }
  }

  get playing() {
    return !this.audio.paused;
  }

  get timeMs() {
    return this.audio.currentTime * 1000;
  }

  subscribe = (fn: () => void) => {
    this.listeners.add(fn);
    return () => {
      this.listeners.delete(fn);
    };
  };

  private changed = () => {
    this.listeners.forEach((fn) => fn());
    cancelAnimationFrame(this.frame);
    if (this.playing) this.frame = requestAnimationFrame(this.changed);
  };

  /** Forget the previous meeting. Safe to call again for the same one. */
  select(meetingId: string | null) {
    if (meetingId === this.meetingId) return;
    this.audio.pause();
    this.audio.removeAttribute("src");
    this.audio.load();
    if (this.url) URL.revokeObjectURL(this.url);
    this.url = null;
    this.meetingId = meetingId;
    this.changed();
  }

  private async load() {
    const id = this.meetingId;
    if (!id || this.url) return;
    const bytes = await api.readAudio(id);
    if (id !== this.meetingId || this.url) return;
    this.url = URL.createObjectURL(new Blob([bytes], { type: "audio/wav" }));
    this.audio.src = this.url;
  }

  async playFrom(ms: number) {
    const id = this.meetingId;
    await this.load();
    if (id !== this.meetingId) return;
    this.audio.currentTime = ms / 1000;
    await this.audio.play();
  }

  async toggle() {
    if (this.playing) this.audio.pause();
    else await this.playFrom(this.audio.ended ? 0 : this.timeMs);
  }

  pause() {
    this.audio.pause();
  }
}

export const player = new Player();
