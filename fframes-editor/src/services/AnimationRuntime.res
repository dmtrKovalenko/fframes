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

@module("./AudioMixer")
external playClip: (
  WasmController.namedRange,
  AudioBuffer.t,
  AudioNode.t,
  int,
  float,
  float,
  float,
  float,
) => option<AudioNode.t> = "playClip"

module Make = (Wasm: WasmController.WasmBridge) => {
  let rafId: ref<option<Webapi.rafId>> = ref(None)
  let sources: ref<array<AudioNode.t>> = ref([])
  let stopMix: ref<option<(. unit) => unit>> = ref(None)
  let output: ref<option<(AudioContext.t, AudioNode.t)>> = ref(None)
  let volume = ref(1.)
  let generation = ref(0)
  let cached: ref<option<(WasmController.videoMeta, mixer)>> = ref(None)
  let scheduleAudio: ref<option<WasmController.videoMeta => unit>> = ref(None)
  let refreshAudio = meta => scheduleAudio.contents->Option.forEach(schedule => schedule(meta))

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

  let detachAudio = () => {
    output.contents->Option.forEach(((ctx, _)) => onStateChange(ctx, None))
    stopAudio()
  }

  let resetMixer = () => {
    detachAudio()
    releaseMixer()
  }

  let stop = () => {
    generation := generation.contents + 1
    rafId.contents->Option.forEach(Webapi.cancelAnimationFrame)
    rafId := None
    scheduleAudio := None
    detachAudio()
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
    let endTime = video.durationInFrames->Float.fromInt /. video.fps->Float.fromInt
    sources :=
      video.audioMap
      ->Js.Nullable.toOption
      ->Option.getWithDefault([])
      ->Array.keepMap(track => {
        switch Wasm.media->Map.String.get(track.name) {
        | Some(MediaLoader.Audio(info)) =>
          playClip(track, info.audioData, gain, video.fps, position, endTime, rate, time)
        | _ => None
        }
      })
  }

  let startAnimation = (~onFrame, ~currentFrame, ~videoMeta: WasmController.videoMeta, ~rate) => {
    stop()
    let session = generation.contents
    let start = ref(None)
    let elapsed = () => switch start.contents {
    | Some(origin) => (now() -. origin) /. 1000. *. rate
    // Start at sample zero after mixer setup, before scheduling the first blocks.
    | None =>
      start := Some(now())
      0.
    }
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
    // A gain or effect edit needs a new mix at the current fractional time.
    // Keep the picture clock and its pending animation frame running.
    let schedule = (videoMeta: WasmController.videoMeta) => if videoMeta.hasAudio {
      try {
        let (ctx, gain) = audioOutput()
        // Effects can process the entire track. Prepare even if the context
        // hasn't resumed yet, before starting the initial playback clock.
        let mixer = mixerFor(videoMeta)
        // A newly created context can already be running when its first
        // statechange arrives. Schedule the initial blocks only once.
        let running = ref(false)
        let syncAudio = () => {
          let active = audioState(ctx) === "running"
          if session === generation.contents && active !== running.contents {
            running := active
            // Web Audio stops its clock during an interruption. Drop the old
            // schedule and restart at the picture's current time on resume.
            stopAudio()
            if active {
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
    scheduleAudio := Some(schedule)
    schedule(videoMeta)
    // A silent video or suspended context hasn't needed a playback position yet.
    if start.contents->Option.isNone {
      start := Some(now())
    }
    rafId := Some(Webapi.requestCancellableAnimationFrame(tick))
  }
}
