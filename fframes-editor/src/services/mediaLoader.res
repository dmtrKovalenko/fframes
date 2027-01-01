type imageInfo = {
  src: string,
  width: int,
  height: int,
}

type fontInfo = {
  name: string,
  style: string,
  weight: int,
}

@genType
type processedMedia =
  | Font(fontInfo)
  | Error(string)
  | Subtitles(int)
  // Length of the animation in seconds
  | Lottie(float)
  | Image(imageInfo)
  | Audio(WebAudio.AudioBuffer.t)
