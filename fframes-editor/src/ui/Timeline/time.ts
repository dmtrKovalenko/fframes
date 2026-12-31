import type { AudioRange, VideoMeta } from "../../renderer";

// Preserve the complete timeline in metadata. Only a choice of scenes needs a lane.
export function visibleScenes(video: VideoMeta) {
  const scenes = video.scenesTimeline;
  return scenes && scenes.length > 1 ? scenes : [];
}

export function clock(frame: number, fps: number) {
  return formatSeconds(Math.floor(frame / fps));
}

export function formatSeconds(duration: number) {
  const seconds = Math.round(duration);
  const parts = [Math.floor(seconds / 60) % 60, seconds % 60];
  if (seconds >= 3600) parts.unshift(Math.floor(seconds / 3600));
  return parts.map(n => String(n).padStart(2, "0")).join(":");
}

export function clamp(value: number, min: number, max: number) {
  return Math.max(min, Math.min(value, max));
}

// As in the native player, overlap creates a new lane. Adjacent clips share one.
export function packAudio(clips: AudioRange[]) {
  const lanes: AudioRange[][] = [];
  for (const clip of [...clips].sort((a, b) => a.start - b.start)) {
    if (clip.end <= clip.start) continue;
    const lane = lanes.find(items => items[items.length - 1].end <= clip.start);
    if (lane) lane.push(clip);
    else lanes.push([clip]);
  }
  return lanes;
}

export function ruler(frames: number, fps: number, length: number) {
  const minInterval = (88 * frames) / length;
  const seconds = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600];
  const step =
    minInterval < fps / 2
      ? ([1, 2, 5, 10, 15, 20, 30, 60].find(n => n >= minInterval) ?? fps)
      : (seconds.find(n => n * fps >= minInterval) ??
          Math.ceil(minInterval / fps / 3600) * 3600) * fps;
  const ticks = [];
  for (let frame = 0; frame <= frames; frame += step) {
    const label = step < fps ? frame + "f" : clock(frame, fps);
    ticks.push({ frame, label });
  }
  return { ticks, step };
}
