module AudioBuffer = {
  type t

  @get external duration: t => float = "duration"
  @get external sampleRate: t => int = "sampleRate"
}

module AudioNode = {
  type t

  @send external stop: t => unit = "stop"
  @send external disconnect: t => unit = "disconnect"
}

module GainNode = {
  type t = {"gain": {@set "value": float}}

  @send external connect: (t, AudioNode.t) => unit = "connect"
}

module AudioContext = {
  type t = {
    destination: AudioNode.t,
    currentTime: float,
  }

  @new external create: unit => t = "AudioContext"
  @send external createGain: t => GainNode.t = "createGain"
}
