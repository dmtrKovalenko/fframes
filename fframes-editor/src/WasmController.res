// Only the playback state machine crosses this boundary. The renderer owns
// the WASM bridge, frame transforms, source decoders and render jobs.
type namedRange = {
  name: string,
  start: float,
  end: float,
}

@genType
type options = {
  loop: bool,
  embedded: bool,
  playbackRate: float,
  volume: option<int>,
  muted: bool,
  rewindStepInSeconds: int,
  theme: option<[#system | #light | #dark]>,
}

@genType
type videoMeta = {
  name: string,
  width: int,
  height: int,
  fps: int,
  durationInFrames: int,
  hasAudio: bool,
  audioMap: Js.Nullable.t<array<namedRange>>,
}

module type WasmBridge = {
  let videoMeta: videoMeta
  let renderFrame: (int, bool) => string
  let options: options
  let media: Belt.Map.String.t<MediaLoader.processedMedia>
  let notify: (string, int) => unit
  let onError: Js.Error.t => unit
}
