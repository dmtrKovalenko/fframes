type audioInfo = {
  duration: float,
  sampleRate: int,
  audioData: WebAudio.AudioBuffer.t,
  /* It is not really planar as we support only mono */
  fltpData: Js.Float32Array.t,
}

type imageInfo = {
  src: string,
  width: int,
  height: int,
}

type fontInfo = {
  name: string,
  style: string,
  weight: int,
  unicodeRange: string,
}

@genType
type processedMedia =
  | Font(fontInfo)
  | Error(string)
  | Subtitles(int)
  // Length of the animation in seconds
  | Lottie(float)
  | Image(imageInfo)
  | Audio(audioInfo)
