import {
  Input,
  CanvasSink,
  UrlSource,
  ALL_FORMATS,
  type InputVideoTrack,
  type WrappedCanvas,
} from "mediabunny";

export interface PreviewFrame {
  timestamp: number;
  url: string;
}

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

// Each simultaneous placement owns its cursor and one reusable canvas.
class ClipCursor {
  private readonly sink: CanvasSink;
  private sequence?: ReturnType<CanvasSink["canvases"]>;
  private current?: WrappedCanvas;
  private position = 0;
  private disposed = false;

  constructor(track: InputVideoTrack) {
    this.sink = new CanvasSink(track, { alpha: true, poolSize: 1 });
  }

  async read(time: number) {
    if (!this.sequence || time < this.position || time - this.position > 1) {
      await this.sequence?.return();
      if (this.disposed) return;
      this.sequence = this.sink.canvases(time);
      this.current = undefined;
    }
    this.position = time;
    // Match FFmpegDecoder::decode_up_to_pts. Advance to the first timestamp
    // at or after the target, keeping the last frame through its duration.
    while (!this.current || this.current.timestamp < time) {
      const result = await this.sequence.next();
      if (this.disposed) return;
      if (result.done) break;
      this.current = result.value;
    }
    return this.current;
  }

  dispose() {
    this.disposed = true;
    void this.sequence?.return().catch(() => {});
    this.sequence = this.current = undefined;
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
      throw new DOMException(
        "WebCodecs is not available in this browser",
        "NotSupportedError"
      );
    try {
      this.input = videoInput(videoUrl, signal);
      const track = await this.input.getPrimaryVideoTrack();
      if (!track)
        throw new DOMException("No video track found", "NotSupportedError");
      if (!(await track.canDecode()))
        throw new DOMException(
          `Codec not supported by this browser (${(await track.getInternalCodecId()) || (await track.getCodec()) || "unknown"})`,
          "NotSupportedError"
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

  /** Cache and decode the same source tick, even for a rounded seek. */
  frameKey(pts: number, fps: number) {
    if (!this.ticks) return Math.round(pts * 1e6) / 1e6;
    // Normalize on the source clock. Rounding project frames first can
    // turn an exact half tick into a value just below the FFmpeg boundary.
    const ticks = (pts / fps) * this.ticks;
    // Match video_frame_tick. Scaling the full timestamp loses precision on
    // fine clocks, so apply the half-millionth tolerance only to the fraction.
    const whole = Math.trunc(ticks);
    const fraction = ticks - whole;
    return Math.abs(fraction) >= 0.5 - 0.5e-6
      ? whole + Math.sign(fraction)
      : whole;
  }

  private async sample(pts: number, fps: number, slot: number) {
    if (!this.track) return null;
    const time = Math.max(this.first, this.frameKey(pts, fps) / this.ticks);
    const clip = (this.clips[slot] ??= new ClipCursor(this.track));
    return clip.read(time);
  }

  /** Read a clip serially. The canvas stays valid until its next read. */
  async decodeToCanvas(pts: number, fps: number, slot: number) {
    const frame = await this.sample(pts, fps, slot);
    return (frame?.canvas as HTMLCanvasElement | undefined) ?? null;
  }

  /** Slow motion can sample one source image at many different positions. */
  async decodeFrame(
    pts: number,
    fps: number,
    slot: number,
    cached: Iterable<PreviewFrame>
  ) {
    const frame = await this.sample(pts, fps, slot);
    if (!frame) return null;
    for (const image of cached)
      if (image.timestamp === frame.timestamp) return image;
    const canvas = frame.canvas as HTMLCanvasElement;
    const blob = await new Promise<Blob | null>(resolve =>
      canvas.toBlob(resolve, this.transparent ? "image/png" : "image/jpeg", 0.9)
    );
    return (
      blob && { timestamp: frame.timestamp, url: URL.createObjectURL(blob) }
    );
  }

  /** Release the cursors and pooled canvases of placements no longer in the frame. */
  trim(count: number) {
    while (this.clips.length > count) this.clips.pop()?.dispose();
  }

  /** Restart a failed decode without disturbing other placements of the file. */
  reset(slot: number) {
    this.clips[slot]?.dispose();
    delete this.clips[slot];
  }

  dispose() {
    this.trim(0);
    this.input?.dispose();
    this.input = this.track = undefined;
  }
}
