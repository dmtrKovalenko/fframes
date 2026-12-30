open WebAudio
open Belt

@scope("performance") @val external now: unit => float = "now"
@send external resume: AudioContext.t => Js.Promise.t<unit> = "resume"
@send external close: AudioContext.t => Js.Promise.t<unit> = "close"
@send external onFailure: (Js.Promise.t<unit>, exn => unit) => Js.Promise.t<unit> = "catch"
@get external audioState: AudioContext.t => string = "state"
@set external onStateChange: (AudioContext.t, option<unit => unit>) => unit = "onstatechange"
type mixer
@module("./AudioMixer") external openMixer: WasmController.videoMeta => option<mixer> = "openPreviewMixer"
@send external free: mixer => unit = "free"
// The returned function stops playback. Without the explicit uncurried arity ReScript
// treats this call as partial and starts the audio only when asked to stop it.
@module("./AudioMixer")
external playMix: (
  mixer,
  AudioContext.t,
  AudioNode.t,
  WasmController.videoMeta,
  float,
  float,
) => (. unit) => unit = "playMix"

module Make = (Wasm: WasmController.WasmBridge) => {
  let rafId: ref<option<Webapi.rafId>> = ref(None)
  let sources: ref<array<AudioNode.t>> = ref([])
  let stopMix: ref<option<(. unit) => unit>> = ref(None)
  let output: ref<option<(AudioContext.t, AudioNode.t)>> = ref(None)
  let volume = ref(1.)
  let generation = ref(0)
  let cached: ref<option<(WasmController.videoMeta, mixer)>> = ref(None)

  let releaseMixer = () => {
    cached.contents->Option.forEach(((_, mixer)) => mixer->free)
    cached := None
  }

  let mixerFor = video => {
    switch cached.contents {
    | Some((meta, mixer)) if meta === video => Some(mixer)
    | _ =>
      releaseMixer()
      let mixer = openMixer(video)
      cached := mixer->Option.map(m => (video, m))
      mixer
    }
  }

  let unlock = ctx =>
    if audioState(ctx) !== "running" {
      ctx
      ->resume
      ->onFailure(error => {
        Js.Console.warn2("Cannot resume preview audio", error)
      })
      ->ignore
    }

  let setVolume = value => {
    volume := value->Float.fromInt /. 100.
    output.contents->Option.forEach(((ctx, gain)) => {
      gain["gain"]["value"] = volume.contents
      // The browser blocks sound started without a gesture. Unmuting is one.
      unlock(ctx)
    })
  }

  let stopAudio = () => {
    stopMix.contents->Option.forEach(stop => stop(. ()))
    stopMix := None
    sources.contents->Array.forEach(source => {
      source->AudioNode.stop
      source->AudioNode.disconnect
    })
    sources := []
  }

  let stop = () => {
    generation := generation.contents + 1
    rafId.contents->Option.forEach(Webapi.cancelAnimationFrame)
    rafId := None
    output.contents->Option.forEach(((ctx, _)) => onStateChange(ctx, None))
    stopAudio()
  }

  let dispose = () => {
    stop()
    releaseMixer()
    output.contents->Option.forEach(((ctx, _)) => ctx->close->ignore)
    output := None
  }

  let audioOutput = () => {
    switch output.contents {
    | Some(pair) => pair
    | None =>
      // Create and unlock audio inside the play gesture, never on module import.
      let ctx = AudioContext.create()
      let gain = ctx->AudioContext.createGain
      gain["gain"]["value"] = volume.contents
      gain->AudioNode.connect(ctx.destination)
      output := Some((ctx, gain))
      (ctx, gain)
    }
  }

  let scheduleLegacy = (
    ctx: AudioContext.t,
    gain,
    video: WasmController.videoMeta,
    position,
    rate,
  ) => {
    let time = ctx.currentTime
    let seconds = frame => frame->Float.fromInt /. video.fps->Float.fromInt
    sources :=
      video.audioMap
      ->Js.Nullable.toOption
      ->Option.getWithDefault([])
      ->Array.keepMap(track => {
        let start = seconds(track.start)
        let from = Js.Math.max(position, start)
        let duration = seconds(track.end) -. from
        switch Wasm.media->Map.String.get(track.name) {
        | Some(MediaLoader.Audio(info)) if duration > 0. && from -. start < info.duration =>
          let source = ctx->AudioContext.createBufferSource
          source["playbackRate"]["value"] = rate
          source->AudioNode.setBuffer(info.audioData)
          source->AudioNode.connect(gain)
          source->AudioNode.startWithOffset(
            ~startTime=time +. (from -. position) /. rate,
            ~offset=from -. start,
            ~duration,
          )
          Some(source)
        | _ => None
        }
      })
  }

  let startAnimation = (~onFrame, ~currentFrame, ~videoMeta: WasmController.videoMeta, ~rate) => {
    stop()
    let session = generation.contents
    let start = now()
    let elapsed = () => (now() -. start) /. 1000. *. rate
    // Audio may be absent, suspended by autoplay policy, or interrupted by the OS.
    // A single monotonic clock drives the picture independently of its availability.
    let rec tick = _timestamp => {
      if session === generation.contents {
        let secondsFromStart = elapsed()
        let keepPlaying = onFrame(~secondsFromStart)
        // A loop or seek can replace this session during the callback.
        if session === generation.contents {
          if keepPlaying {
            rafId := Some(Webapi.requestCancellableAnimationFrame(tick))
          } else {
            stop()
          }
        }
      }
    }
    rafId := Some(Webapi.requestCancellableAnimationFrame(tick))
    if videoMeta.hasAudio {
      try {
        let (ctx, gain) = audioOutput()
        let syncAudio = () => {
          if session === generation.contents {
            // Web Audio stops its clock during an interruption. Drop the old
            // schedule and restart at the picture's current time on resume.
            stopAudio()
            if audioState(ctx) === "running" {
              // Building the effects chain can take longer than a frame.
              let mixer = mixerFor(videoMeta)
              let position =
                currentFrame->Float.fromInt /. videoMeta.fps->Float.fromInt +. elapsed()
              switch mixer {
              | Some(mixer) => stopMix := Some(playMix(mixer, ctx, gain, videoMeta, position, rate))
              | None => scheduleLegacy(ctx, gain, videoMeta, position, rate)
              }
            }
          }
        }
        onStateChange(ctx, Some(syncAudio))
        if audioState(ctx) === "running" {
          syncAudio()
        } else {
          unlock(ctx)
        }
      } catch {
      | error => Js.Console.warn2("Cannot start preview audio", error)
      }
    }
  }
}
