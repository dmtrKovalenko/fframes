import type { AudioMixer, VideoMeta, WasmController } from "../renderer";

// Metadata for a render can belong to a parameter snapshot instead of the
// live player. Keep the WASM resource out of the serializable timeline.
const sources = new WeakMap<VideoMeta, WasmController>();

export function registerMixer(meta: VideoMeta, bridge: WasmController) {
  if (meta.hasAudio && bridge.create_audio_mixer) sources.set(meta, bridge);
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
