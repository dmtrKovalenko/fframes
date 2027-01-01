import { type PreviewFrame, VideoFrameDecoder } from "./VideoFrameDecoder";

export interface VideoSource {
  url: string;
  width: number;
  height: number;
}

interface Clip {
  buffer: Map<number, PreviewFrame>;
  requested: number;
  position: number;
  step: number;
  held?: number;
  loading: boolean;
}

interface VideoState {
  decoder: VideoFrameDecoder;
  lifetime: AbortController;
  ready: Promise<void>;
  clips: Clip[];
  visible: number;
}

const LOOKAHEAD_FRAMES = 8;
const MAX_BUFFERED = 48;

/** Playback may hold a previous image while the requested frame is decoding. */
export class VideoFrameBufferManager {
  private readonly videos = new Map<string, VideoState>();
  private readonly unsupported = new Set<string>();

  constructor(
    private readonly sources: ReadonlyMap<string, VideoSource>,
    private readonly fps: number,
    private readonly onFrameReady: () => void,
    private readonly onError: (error: Error) => void
  ) {}

  /** Only the requested frames count. Background lookahead can continue. */
  get buffering() {
    for (const { clips, decoder, visible } of this.videos.values())
      for (let i = 0; i < visible; i++) {
        const clip = clips[i];
        if (
          clip.loading &&
          !clip.buffer.has(decoder.frameKey(clip.requested, this.fps))
        )
          return true;
      }
    return false;
  }

  render<T>(draw: () => T, playing = false): T {
    const counts = new Map<string, number>();
    const frame = withVideoResolver(this.requestFrame, draw, counts);
    this.trim(counts, playing);
    return frame;
  }

  private open(name: string, source: VideoSource): VideoState {
    const decoder = new VideoFrameDecoder();
    const lifetime = new AbortController();
    const ready = decoder.initialize(source.url, lifetime.signal);
    const state = { lifetime, decoder, ready, clips: [], visible: 0 };
    this.videos.set(name, state);
    return state;
  }

  private readonly requestFrame: Resolver = (name, pts, slot) => {
    const source = this.sources.get(name);
    if (!source || this.unsupported.has(name)) return null;
    const state = this.videos.get(name) ?? this.open(name, source);
    const clip = (state.clips[slot] ??= {
      requested: pts,
      position: pts,
      step: 1,
      buffer: new Map(),
      loading: false,
    });
    const delta = pts - clip.requested;
    if (delta !== 0) {
      // Rust keeps playback speed in thousandths. Only seeks without a
      // known track clock fall back to microseconds.
      // Don't multiply the rounding noise by the number of lookahead frames.
      const step = Math.round(delta * 1000) / 1000;
      const next = clip.position + step;
      if (step && Math.abs(next - pts) <= this.fps / 1e6) {
        clip.position = next;
        if (Math.abs(step) <= LOOKAHEAD_FRAMES) clip.step = step;
      } else {
        clip.position = pts;
        if (Math.abs(delta) <= LOOKAHEAD_FRAMES) clip.step = delta;
      }
    }
    clip.requested = pts;
    if (!clip.loading) void this.fill(name, state, clip, slot);

    const key = state.decoder.frameKey(pts, this.fps);
    if (clip.buffer.has(key)) {
      clip.held = key;
    } else {
      // A reverse clip trails the playhead at larger source timestamps.
      let closest = Infinity;
      for (const frame of clip.buffer.keys()) {
        const distance = (key - frame) * Math.sign(clip.step);
        if (distance >= 0 && distance < closest) {
          closest = distance;
          clip.held = frame;
        }
      }
    }
    const url =
      clip.held === undefined ? null : clip.buffer.get(clip.held)?.url;
    return url ? { ...source, url } : null;
  };

  private async fill(
    name: string,
    state: VideoState,
    clip: Clip,
    slot: number
  ) {
    clip.loading = true;
    let opened = false;
    let failure: Error | undefined;
    try {
      await state.ready;
      opened = true;
      const frameKey = (pts: number) => state.decoder.frameKey(pts, this.fps);
      while (state.clips[slot] === clip) {
        // Re-read the position after each await so a seek jumps the queue.
        const { requested, position, step } = clip;
        let pts = requested;
        let ahead = 0;
        while (clip.buffer.has(frameKey(pts))) {
          if (slot >= state.visible || ++ahead > LOOKAHEAD_FRAMES) return;
          pts = position + ahead * step;
        }
        const key = frameKey(pts);
        if (key < 0) return;
        let frame;
        try {
          frame = await state.decoder.decodeFrame(
            pts,
            this.fps,
            slot,
            clip.buffer.values()
          );
          if (!frame) throw new Error(`No frame at position ${pts}`);
        } catch (cause) {
          if (state.clips[slot] !== clip) return;
          state.decoder.reset(slot);
          // An old seek or speculative read must not drop the current picture.
          if (requested !== clip.requested) continue;
          if (ahead) return;
          throw cause;
        }
        if (state.clips[slot] !== clip) {
          URL.revokeObjectURL(frame.url);
          return;
        }
        clip.buffer.set(key, frame);
        if (clip.buffer.size > MAX_BUFFERED)
          this.evictFurthest(clip, frameKey(clip.requested));
        // A dense set of fractional positions can evict the lookahead frame
        // we just decoded. Wait for another request instead of decoding it again.
        if (requested === clip.requested && !clip.buffer.has(key)) return;
        if (slot < state.visible && key === frameKey(clip.requested))
          this.onFrameReady();
      }
    } catch (cause) {
      if (state.clips[slot] === clip) {
        const visible = slot < state.visible;
        if (!opened) {
          // Only initialization failures affect every placement of a file.
          if (
            visible &&
            cause instanceof DOMException &&
            cause.name === "NotSupportedError"
          )
            this.unsupported.add(name);
          this.trimVideo(name, state, 0);
        }
        if (!visible) return;
        const message = cause instanceof Error ? cause.message : String(cause);
        failure = new Error(`Failed to decode ${name}: ${message}`, { cause });
      }
    } finally {
      clip.loading = false;
    }
    // A host can synchronously seek to a different frame in onError.
    if (failure) this.onError(failure);
  }

  private evictFurthest(clip: Clip, requested: number) {
    let furthest = requested;
    for (const frame of clip.buffer.keys()) {
      if (
        frame !== clip.held &&
        Math.abs(frame - requested) > Math.abs(furthest - requested)
      )
        furthest = frame;
    }
    const image = clip.buffer.get(furthest)!;
    clip.buffer.delete(furthest);
    if (!Array.from(clip.buffer.values()).includes(image))
      URL.revokeObjectURL(image.url);
  }

  private trimVideo(name: string, state: VideoState, count: number) {
    for (const clip of state.clips.splice(count))
      for (const { url } of new Set(clip.buffer.values()))
        URL.revokeObjectURL(url);
    if (count) state.decoder.trim(count);
    else {
      this.videos.delete(name);
      state.lifetime.abort();
      state.decoder.dispose();
    }
  }

  private trim(counts: ReadonlyMap<string, number>, playing = false) {
    for (const [name, state] of this.videos) {
      // Alternating layers must be able to finish opening a decoder. Keep
      // just the previous frame's placements during playback, none on pause.
      const previous = playing ? state.visible : 0;
      state.visible = counts.get(name) ?? 0;
      this.trimVideo(name, state, Math.max(previous, state.visible));
    }
  }

  dispose() {
    this.trim(new Map());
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
export function withVideoResolver<T>(
  resolve: Resolver,
  render: () => T,
  counts: Map<string, number>
): T {
  const previous = window.__fframes_get_video_frame;
  counts.clear();
  window.__fframes_get_video_frame = (name, pts) => {
    if (!Number.isFinite(pts)) return null;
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
