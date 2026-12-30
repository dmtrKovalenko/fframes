import { ALL_FORMATS, BufferSource, Input } from "mediabunny";
import { abortable, assets, type Assets } from "./FrameRenderer";
import type {
  FontInfo,
  MediaOptions,
  VideoMeta,
  WasmController,
} from "../renderer";
import { videoInput } from "./VideoFrameDecoder";

type StaticMediaResolver = (options: {
  wasmController: WasmController;
}) => Promise<void>;
type MediaResolver = (options: {
  wasmController: WasmController;
  name: string;
  url: string;
  imageLimit: number;
}) => Promise<void>;

interface VideoMetadata {
  width: number;
  height: number;
  duration: number;
  hasAudio?: boolean;
}

// The old WASM import passes only a filename. Serialize just the legacy
// prepare calls so each asynchronous callback sees its own project's audio.
let legacyQueue = Promise.resolve();
let legacyAudio: Assets["audio"] | undefined;

export function legacyAudioDuration(name: string) {
  const buffer = legacyAudio?.get(name);
  if (!buffer) throw new Error("Missing audio: " + name);
  return buffer.duration;
}

export function prepareProject(
  bridge: WasmController,
  fps?: number,
  owner = bridge
): Promise<VideoMeta> {
  if (bridge.create_audio_mixer) return bridge.prepare(fps);
  const project = assets(owner);
  const ready = legacyQueue.then(async () => {
    project.lifetime.signal.throwIfAborted();
    legacyAudio = project.audio;
    try {
      return await bridge.prepare(fps);
    } finally {
      legacyAudio = undefined;
    }
  });
  legacyQueue = ready.then(
    () => {},
    () => {}
  );
  return ready;
}

async function fetchMedia(url: string, signal: AbortSignal) {
  const response = await fetch(url, { signal });
  if (!response.ok)
    throw new Error(`Cannot fetch ${url} (HTTP ${response.status})`);
  return response;
}

const resolveAudio: MediaResolver = async ({ url, wasmController, name }) => {
  const project = assets(wasmController);
  const { signal } = project.lifetime;
  const response = await fetchMedia(url, signal);
  const arrayBuffer = await response.arrayBuffer();

  const decoder = await audioDecoder(arrayBuffer);
  const audioData = await decoder.decodeAudioData(arrayBuffer);
  signal.throwIfAborted();
  project.audio.set(name, audioData);
  const channelData = audioData.getChannelData(0);
  wasmController.add_audio_source(
    name,
    audioData.sampleRate,
    channelData,
    audioData.numberOfChannels > 1 ? audioData.getChannelData(1) : undefined
  );

  project.media.set(name, {
    tag: "Audio",
    value: {
      audioData,
      fltpData: channelData,
      sampleRate: audioData.sampleRate,
      duration: audioData.length / audioData.sampleRate,
    },
  });
};

let cachedDecoder: OfflineAudioContext | undefined;

// The visualizer takes a fixed number of source samples per frame. Leave
// resampling to the mixer so its frequency bins match native rendering.
async function audioDecoder(bytes: ArrayBuffer) {
  const input = new Input({
    source: new BufferSource(bytes),
    formats: ALL_FORMATS,
  });
  try {
    const track = await input.getPrimaryAudioTrack();
    const rate = await track?.getSampleRate();
    if (rate) {
      if (cachedDecoder?.sampleRate !== rate)
        cachedDecoder = new OfflineAudioContext(2, 1, rate);
      return cachedDecoder;
    }
  } catch {
    // Web Audio can still decode formats and rates the probe cannot handle.
  } finally {
    input.dispose();
  }
  return new OfflineAudioContext(2, 1, 48000);
}

const resolveStaticAudios: StaticMediaResolver = async ({ wasmController }) => {
  let i = 0;
  while (true) {
    const audio = wasmController.get_static_audio_data_by_index(i);
    if (!audio) {
      break;
    }

    const { fltp_data, sample_rate, name } = audio;
    audio.free?.();
    const audioBuffer = new AudioBuffer({
      numberOfChannels: 1,
      length: fltp_data.length,
      sampleRate: sample_rate,
    });
    audioBuffer.copyToChannel(fltp_data, 0);

    assets(wasmController).audio.set(name, audioBuffer);
    assets(wasmController).media.set(name, {
      tag: "Audio",
      value: {
        audioData: audioBuffer,
        sampleRate: sample_rate,
        duration: fltp_data.length / sample_rate,
        fltpData: fltp_data,
      },
    });

    i++;
  }
};

async function prepareFontMediaData(
  fontInfo: FontInfo,
  arrayBuffer: ArrayBuffer,
  name: string,
  project: Assets
) {
  if (!fontInfo.name || fontInfo.name === "") {
    throw new Error("Failed to process font file: " + name);
  }

  const fontFace = new FontFace(fontInfo.name, arrayBuffer, {
    weight: String(fontInfo.weight),
    style: fontInfo.style.toLowerCase(),
  });
  const loadedFont = await fontFace.load();
  project.lifetime.signal.throwIfAborted();
  document.fonts.add(loadedFont);
  project.faces.add(loadedFont);

  project.media.set(name, {
    tag: "Font",
    value: {
      name: fontInfo.name,
      style: fontInfo.style.toLowerCase(),
      weight: fontInfo.weight,
      unicodeRange: loadedFont.unicodeRange,
    },
  });
}

const resolveStaticFonts: StaticMediaResolver = async ({ wasmController }) => {
  const project = assets(wasmController);
  const fonts = [];
  for (let i = 0; ; i++) {
    const font = wasmController.get_static_font_data_by_index(i);
    if (!font) break;
    const { data, info, name } = font;
    font.free?.();
    const bytes = data.slice().buffer;
    project.fonts.set(name, { info, data: bytes });
    fonts.push(prepareFontMediaData(info, bytes, name, project));
  }
  await Promise.all(fonts);
};

const resolveFont: MediaResolver = async ({ name, url, wasmController }) => {
  const project = assets(wasmController);
  const response = await fetchMedia(url, project.lifetime.signal);
  const arrayBuffer = await response.arrayBuffer();
  project.lifetime.signal.throwIfAborted();
  const fontInfo = wasmController.ingest_font(new Uint8Array(arrayBuffer));
  if (!fontInfo) throw new Error("Invalid font: " + name);
  project.fonts.set(name, { info: fontInfo, data: arrayBuffer });
  return prepareFontMediaData(fontInfo, arrayBuffer, name, project);
};

const resolveTextMedia: MediaResolver = async ({
  name,
  url,
  wasmController,
}) => {
  const project = assets(wasmController);
  const { signal } = project.lifetime;
  const response = await fetchMedia(url, signal);
  const text = await response.text();
  signal.throwIfAborted();
  // Explicit caption filenames must not fall through to Lottie.
  const captions = /\.vtt$|(?:^|\.)(?:captions|subtitles)\.json$/i.test(name);
  const count = captions
    ? wasmController.add_subtitles_source(name, text)
    : wasmController.add_json_subtitles_source?.(name, text);
  if (count !== undefined) {
    project.media.set(name, { tag: "Subtitles", value: count });
  } else {
    const duration = wasmController.add_lottie_source(name, text);
    project.media.set(name, { tag: "Lottie", value: duration ?? 0 });
  }
};

// We load image through this very unfamiliar way because
// 1. It is fast enough and caches image in browser memory
// 2. We need to get image natural width and height which can be done only through encoding.
const loadImage = (url: string, sizeLimit: number, signal: AbortSignal) => {
  return Promise.all([
    fetchMedia(url, signal)
      .then(response => response.blob())
      .then(imageBlob => {
        if (imageBlob.size > sizeLimit) {
          return Promise.resolve(null);
        }

        return new Promise<string>((resolve, reject) => {
          const reader = new FileReader();
          reader.onload = e => {
            if (typeof e.target?.result !== "string") {
              return reject("Failed to read image as data url");
            }

            return resolve(e.target.result);
          };
          reader.onerror = e => {
            return reject(e);
          };

          reader.readAsDataURL(imageBlob);
        });
      }),
    new Promise<{ width: number; height: number }>((resolve, reject) => {
      const image = new Image();
      image.onload = () =>
        resolve({ width: image.naturalWidth, height: image.naturalHeight });
      image.onerror = () => reject(new Error("Cannot decode image: " + url));
      image.src = url;
    }),
  ]);
};

const resolveImage: MediaResolver = async ({
  name,
  url,
  wasmController,
  imageLimit,
}) => {
  const project = assets(wasmController);
  const { signal } = project.lifetime;
  const [image, { width, height }] = await loadImage(url, imageLimit, signal);
  signal.throwIfAborted();
  wasmController.add_image_source(name, url, width, height, image ?? undefined);

  project.media.set(name, {
    tag: "Image",
    value: {
      width,
      height,
      src: url,
    },
  });
};

async function loadVideoMetadataViaElement(url: string, signal: AbortSignal) {
  const video = document.createElement("video");
  let timeout: number | undefined;
  const ready = new Promise<VideoMetadata>((resolve, reject) => {
    timeout = window.setTimeout(
      () => reject(new Error("Video metadata timeout")),
      10000
    );
    video.onloadedmetadata = () =>
      resolve({
        width: video.videoWidth,
        height: video.videoHeight,
        duration: video.duration,
      });
    video.onerror = () => reject(video.error);
    video.src = url;
  });
  try {
    return await abortable(ready, signal);
  } finally {
    clearTimeout(timeout);
    video.onloadedmetadata = video.onerror = null;
    video.removeAttribute("src");
    video.load();
  }
}

async function loadVideoMetadata(
  url: string,
  signal: AbortSignal
): Promise<VideoMetadata> {
  const input = videoInput(url, signal);
  try {
    const track = await abortable(input.getPrimaryVideoTrack(), signal);
    if (!track) throw new Error("No video track found");
    const duration = await abortable(track.computeDuration(), signal);
    return {
      width: await track.getDisplayWidth(),
      height: await track.getDisplayHeight(),
      duration,
      hasAudio: !!(await abortable(input.getPrimaryAudioTrack(), signal)),
    };
  } catch {
    signal.throwIfAborted();
    return loadVideoMetadataViaElement(url, signal);
  } finally {
    input.dispose();
  }
}

const resolveVideo: MediaResolver = async options => {
  const { url, wasmController, name } = options;
  const project = assets(wasmController);
  const { signal } = project.lifetime;

  let metadata: VideoMetadata;
  try {
    metadata = await loadVideoMetadata(url, signal);
  } catch (e) {
    // Surface it like every other resolver does instead of silently
    // dropping the video from the composition.
    throw new Error(`Could not load video metadata for ${name} (${url})`, {
      cause: e,
    });
  }

  signal.throwIfAborted();
  const { width, height, duration, hasAudio } = metadata;
  // WASM requests frames by the basename of the placeholder path. Only the
  // browser decoder needs the URL, which can be a blob or a signed URL.
  wasmController.add_video_source_placeholder(
    name,
    name,
    width,
    height,
    duration
  );

  project.videos.set(name, { url, width, height });

  // Avoid downloading the whole movie to try decoding a nonexistent track.
  if (hasAudio === false) return;
  try {
    return await resolveAudio(options);
  } catch (e) {
    signal.throwIfAborted();
    if (hasAudio) throw e;
    // Videos without an audio track still render; only their audio is skipped.
    console.warn(`Could not decode the audio track of ${name}.`, e);
  }
};

const resolvers: Record<string, MediaResolver> = {
  mp3: resolveAudio,
  aac: resolveAudio,
  m4a: resolveAudio,
  ogg: resolveAudio,
  wav: resolveAudio,
  pcm: resolveAudio,
  flac: resolveAudio,
  vtt: resolveTextMedia,
  json: resolveTextMedia,
  ttf: resolveFont,
  otf: resolveFont,
  png: resolveImage,
  jpg: resolveImage,
  jpeg: resolveImage,
  webp: resolveImage,
  mp4: resolveVideo,
  webm: resolveVideo,
  mov: resolveVideo,
  avi: resolveVideo,
  mkv: resolveVideo,
};

/** Load each asset once before the bridge resolves durations. Dynamic files override embedded ones. */
export async function loadProjectMedia(
  wasmController: WasmController,
  options: MediaOptions
) {
  const project = assets(wasmController);
  const { signal } = project.lifetime;
  wasmController.populate_static_fonts_db_with_static_fonts();
  await Promise.all([
    resolveStaticFonts({ wasmController }),
    resolveStaticAudios({ wasmController }),
  ]);
  signal.throwIfAborted();
  const files = new Map<string, { url: string; resolve: MediaResolver }>();
  const ignore =
    options.ignoreMediaRegex && new RegExp(options.ignoreMediaRegex);
  for (const [path, url] of Object.entries(options.dynamicMediaFolder ?? {})) {
    if (ignore) {
      ignore.lastIndex = 0;
      if (ignore.test(path)) continue;
    }
    const name = path.split("/").pop()!;
    const extension = name.split(".").pop()!.toLowerCase();
    if (!Object.prototype.hasOwnProperty.call(resolvers, extension)) {
      console.warn("Skipped media with an unsupported extension: " + path);
      continue;
    }
    if (files.has(name))
      throw new Error("Duplicate dynamic media filename: " + name);
    files.set(name, { url, resolve: resolvers[extension] });
  }
  const imageLimit = options.dynamicImageSizeLimitBytes ?? 512 * 1024;
  await Promise.all(
    Array.from(files, async ([name, { url, resolve }]) => {
      try {
        await resolve({ name, url, wasmController, imageLimit });
      } catch (error) {
        signal.throwIfAborted();
        project.media.set(name, {
          tag: "Error",
          value: error instanceof Error ? error.message : String(error),
        });
      }
    })
  );
}
