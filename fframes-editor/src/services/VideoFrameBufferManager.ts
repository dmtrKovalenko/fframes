import { VideoFrameDecoder } from "./VideoFrameDecoder";

export interface VideoSource {
  url: string;
  width: number;
  height: number;
}

interface Clip {
  buffer: Map<number, string>;
  requested: number;
  held?: number;
  loading: boolean;
}

interface VideoState {
  source: VideoSource;
  decoder: VideoFrameDecoder;
  ready: Promise<void>;
  clips: Clip[];
}

const LOOKAHEAD_FRAMES = 8;
const MAX_BUFFERED = 48;

/** Playback may hold a previous image while the requested frame is decoding. */
export class VideoFrameBufferManager {
  private readonly videos = new Map<string, VideoState>();
  private readonly lifetime = new AbortController();

  constructor(
    private readonly fps: number,
    private readonly onFrameReady: () => void
  ) {}

  registerVideo(name: string, source: VideoSource) {
    if (typeof VideoDecoder === "undefined") return;
    const decoder = new VideoFrameDecoder();
    const ready = decoder
      .initialize(source.url, this.lifetime.signal)
      .catch(error => {
        if (this.videos.delete(name))
          console.error("Failed to open video " + name, error);
      });
    this.videos.set(name, { source, decoder, ready, clips: [] });
  }

  readonly requestFrame: Resolver = (name, pts, slot) => {
    const state = this.videos.get(name);
    if (!state) return null;
    const clip = (state.clips[slot] ??= {
      requested: pts,
      buffer: new Map(),
      loading: false,
    });
    clip.requested = pts;
    if (!clip.loading) void this.fill(state, clip, slot);

    if (clip.buffer.has(pts)) {
      clip.held = pts;
    } else {
      let closest = -1;
      for (const frame of clip.buffer.keys()) {
        if (frame <= pts && frame > closest) closest = frame;
      }
      if (closest >= 0) clip.held = closest;
    }
    const url = clip.held === undefined ? null : clip.buffer.get(clip.held);
    return url ? { ...state.source, url } : null;
  };

  private async fill(state: VideoState, clip: Clip, slot: number) {
    const { signal } = this.lifetime;
    clip.loading = true;
    try {
      await state.ready;
      while (!signal.aborted) {
        // Re-read the position after each await so a seek jumps the queue.
        let pts = clip.requested;
        while (clip.buffer.has(pts)) pts++;
        if (pts > clip.requested + LOOKAHEAD_FRAMES) return;
        const url = await state.decoder.decodeFrame(pts, this.fps, slot);
        if (!url) return;
        if (signal.aborted) {
          URL.revokeObjectURL(url);
          return;
        }
        clip.buffer.set(pts, url);
        if (clip.buffer.size > MAX_BUFFERED) this.evictFurthest(clip);
        if (pts === clip.requested) this.onFrameReady();
      }
    } catch (error) {
      if (!signal.aborted) console.warn("Frame decode failed", error);
    } finally {
      clip.loading = false;
    }
  }

  private evictFurthest(clip: Clip) {
    let furthest = clip.requested;
    for (const frame of clip.buffer.keys()) {
      if (
        frame !== clip.held &&
        Math.abs(frame - clip.requested) > Math.abs(furthest - clip.requested)
      )
        furthest = frame;
    }
    URL.revokeObjectURL(clip.buffer.get(furthest)!);
    clip.buffer.delete(furthest);
  }

  dispose() {
    this.lifetime.abort();
    for (const { clips, decoder } of this.videos.values()) {
      for (const clip of clips)
        for (const url of clip.buffer.values()) URL.revokeObjectURL(url);
      decoder.dispose();
    }
    this.videos.clear();
  }
}

type Resolver = (name: string, pts: number, slot: number) => VideoSource | null;

declare global {
  interface Window {
    __fframes_get_video_frame?: (
      name: string,
      pts: number,
      preview: boolean
    ) => VideoSource | null;
  }
}

/**
 * The WASM callback is synchronous. Number repeated uses of the same file
 * within each frame so independent positions never share a decode cursor.
 */
export function withVideoResolver<T>(resolve: Resolver, render: () => T): T {
  const previous = window.__fframes_get_video_frame;
  const counts = new Map<string, number>();
  window.__fframes_get_video_frame = (name, pts) => {
    const slot = counts.get(name) ?? 0;
    counts.set(name, slot + 1);
    return resolve(name, pts, slot);
  };
  try {
    return render();
  } finally {
    if (previous) window.__fframes_get_video_frame = previous;
    else delete window.__fframes_get_video_frame;
  }
}
