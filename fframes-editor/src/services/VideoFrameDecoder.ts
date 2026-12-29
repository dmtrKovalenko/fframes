import {
  Input,
  CanvasSink,
  UrlSource,
  ALL_FORMATS,
  type InputVideoTrack,
  type WrappedCanvas,
} from "mediabunny";

/** Use the same retry and cancellation policy for probing and decoding. */
export function videoInput(url: string, signal: AbortSignal) {
  const source = new UrlSource(url, {
    getRetryDelay: attempts =>
      !signal.aborted && attempts === 1 ? 0.25 : null,
    fetchFn(resource, init) {
      // Keep Mediabunny's range cancellation and also interrupt a stalled
      // request before the first response headers arrive.
      const combined =
        init?.signal &&
        "any" in AbortSignal &&
        typeof AbortSignal.any === "function"
          ? AbortSignal.any([init.signal, signal])
          : signal;
      return fetch(resource, { ...init, signal: combined });
    },
  });
  return new Input({ source, formats: ALL_FORMATS });
}

// One forward cursor per simultaneous clip. The two canvases belong to the
// current frame and the next one, even when another clip reads the same file.
class ClipCursor {
  private readonly sink: CanvasSink;
  private sequence?: ReturnType<CanvasSink["canvases"]>;
  private current?: WrappedCanvas;
  private next?: WrappedCanvas;
  private position = 0;

  constructor(track: InputVideoTrack) {
    this.sink = new CanvasSink(track, { alpha: true, poolSize: 2 });
  }

  async read(time: number) {
    if (!this.sequence || time < this.position || time - this.position > 1) {
      await this.sequence?.return();
      this.sequence = this.sink.canvases(time);
      this.current = this.next = undefined;
    }
    this.position = time;
    while (!this.current || this.current.timestamp < time) {
      if (!this.next) {
        const result = await this.sequence.next();
        if (result.done) break;
        this.next = result.value;
      }
      if (this.current && this.next.timestamp > time) break;
      this.current = this.next;
      this.next = undefined;
    }
    return (this.current?.canvas as HTMLCanvasElement | undefined) ?? null;
  }

  dispose() {
    void this.sequence?.return().catch(() => {});
    this.sequence = this.current = this.next = undefined;
  }
}

export class VideoFrameDecoder {
  private input?: Input;
  private track?: InputVideoTrack;
  private first = 0;
  private ticks = 0;
  private transparent = false;
  private readonly clips: ClipCursor[] = [];

  async initialize(videoUrl: string, signal: AbortSignal) {
    if (typeof VideoDecoder === "undefined")
      throw new Error("WebCodecs is not available in this browser");
    try {
      this.input = videoInput(videoUrl, signal);
      const track = await this.input.getPrimaryVideoTrack();
      if (!track) throw new Error("No video track found");
      if (!(await track.canDecode()))
        throw new Error(
          `Codec not supported by this browser (${(await track.getInternalCodecId()) || (await track.getCodec()) || "unknown"})`
        );
      this.ticks = await track.getTimeResolution();
      this.first = await track.getFirstTimestamp();
      this.transparent = await track.canBeTransparent();
      signal.throwIfAborted();
      this.track = track;
    } catch (error) {
      this.dispose();
      throw error;
    }
  }

  /** Read a clip serially. The canvas stays valid until its next read. */
  async decodeToCanvas(pts: number, fps: number, slot: number) {
    if (!this.track) return null;
    // WebM timestamps are usually stored in milliseconds. Asking even a
    // fraction of a tick early would select the preceding frame.
    const ticks = this.ticks;
    const time = Math.max(this.first, Math.round((pts * ticks) / fps) / ticks);
    const clip = (this.clips[slot] ??= new ClipCursor(this.track));
    return clip.read(time);
  }

  /** The caller owns the URL and must revoke it when the frame is evicted. */
  async decodeFrame(pts: number, fps: number, slot: number) {
    const canvas = await this.decodeToCanvas(pts, fps, slot);
    if (!canvas) return null;
    const blob = await new Promise<Blob | null>(resolve =>
      canvas.toBlob(resolve, this.transparent ? "image/png" : "image/jpeg", 0.9)
    );
    return blob && URL.createObjectURL(blob);
  }

  dispose() {
    for (const clip of this.clips) clip?.dispose();
    this.clips.length = 0;
    this.input?.dispose();
    this.input = this.track = undefined;
  }
}
