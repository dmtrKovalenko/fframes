import type {
  AudioMixer,
  AudioRange,
  VideoMeta,
  VideoController,
} from "../renderer";

// Metadata for a render can belong to a parameter snapshot instead of the
// live player. Keep the WASM resource out of the serializable timeline.
const sources = new WeakMap<VideoMeta, VideoController>();

export function registerMixer(meta: VideoMeta, bridge: VideoController) {
  // A missing duration dependency can leave an empty timeline. Rust still
  // needs to validate the mix before an export can commit a silent file.
  if (meta.audioMap && bridge.create_audio_mixer) sources.set(meta, bridge);
  return meta;
}

export function openMixer(meta: VideoMeta) {
  return sources.get(meta)?.create_audio_mixer?.();
}

/** The media panel reports files that failed to load. Play the others. */
export function openPreviewMixer(meta: VideoMeta) {
  return sources.get(meta)?.create_audio_mixer?.(true);
}

export const sampleRate = 48000;

// A custom export snapshot may omit its parent's mixer. Resolve the original
// PCM only on that legacy path, never play the display peaks as samples.
const originals = new WeakMap<AudioBuffer, () => AudioBuffer>();

export function registerWaveform(buffer: AudioBuffer, load: () => AudioBuffer) {
  let pcm: AudioBuffer | undefined;
  originals.set(buffer, () => (pcm ??= load()));
}

/** Schedule the same slice of a legacy track for live and offline Web Audio. */
export function playClip(
  track: AudioRange,
  buffer: AudioBuffer | undefined,
  output: AudioNode,
  fps: number,
  position: number,
  end: number,
  rate: number,
  now: number
) {
  const start = track.start / fps;
  const from = Math.max(position, start);
  const until = Math.min(end, track.end / fps);
  if (until <= from) return;
  if (!buffer) throw new Error("Missing audio: " + track.name);
  buffer = originals.get(buffer)?.() ?? buffer;
  const speed = track.rate ?? 1;
  const offset = (track.offset ?? 0) + (from - start) * speed;
  if (offset >= buffer.duration) return;
  const source = output.context.createBufferSource();
  source.buffer = buffer;
  source.playbackRate.value = rate * speed;
  source.connect(output);
  source.start(now + (from - position) / rate, offset);
  source.stop(now + (until - position) / rate);
  return source;
}

export function mixBlock(mixer: AudioMixer, start: number, length: number) {
  const buffer = new AudioBuffer({ length, sampleRate, numberOfChannels: 2 });
  mixer.mix(start, buffer.getChannelData(0), buffer.getChannelData(1));
  return buffer;
}

/** Keep two blocks scheduled so playback memory is independent of duration. */
export function playMix(
  mixer: AudioMixer,
  context: AudioContext,
  gain: AudioNode,
  meta: VideoMeta,
  position: number,
  rate: number
): () => void {
  const pending = new Set<AudioBufferSourceNode>();
  const end = Math.round((meta.durationInFrames * sampleRate) / meta.fps);
  let start = Math.round(position * sampleRate);
  const origin = context.currentTime - start / sampleRate / rate;
  const schedule = () => {
    if (start >= end) return;
    const length = Math.min(sampleRate, end - start);
    const node = context.createBufferSource();
    node.playbackRate.value = rate;
    node.buffer = mixBlock(mixer, start, length);
    node.connect(gain);
    pending.add(node);
    node.onended = () => {
      // Some Chromium builds dispatch this twice at high speed.
      if (!pending.delete(node)) return;
      node.disconnect();
      schedule();
    };
    const when = origin + start / sampleRate / rate;
    start += length;
    // Mixing takes time. Skip what is already late instead of delaying the
    // block into the next one, and cut the tail that resampling adds to it.
    const late = Math.max(0, context.currentTime - when);
    node.start(when, late * rate);
    node.stop(Math.max(context.currentTime, when + length / sampleRate / rate));
  };
  const stop = () => {
    for (const node of pending) {
      node.onended = null;
      node.stop();
      node.disconnect();
    }
    pending.clear();
  };
  try {
    schedule();
    schedule();
    return stop;
  } catch (error) {
    stop();
    throw error;
  }
}
