open Belt

type playState = Playing | Paused

/// The current preview and its playback state. Timeline layout is local to the view.
@genType
type state = {
  videoMeta: WasmController.videoMeta,
  frame: int,
  playState: playState,
  looping: bool,
  playbackRate: float,
  svg: string,
  volume: int,
  magnet: option<int>,
}

@genType
type action =
  | Seek(int)
  | NewFrame(int)
  | Refresh(WasmController.videoMeta)
  | Play
  | Pause
  | PauseOnError
  | SetLoop(bool)
  | SetRate(float)
  | SetMuted(bool)
  | SetVolume(int)
  | SetMagnet
@inline
let volume_key = "ffvolume"
let min_volume = 0
let max_volume = 100
let validateVolume = Utils.Math.minMax(~min=min_volume, ~max=max_volume)

// Storage may be disabled by a host page or a browser privacy policy.
let readNumber = key => {
  try {
    Dom.Storage.getItem(key, Dom.Storage.localStorage)->Option.flatMap(Js.Int.fromString)
  } catch {
  | _ => None
  }
}

let remember = (key, value) => {
  try {
    switch value {
    | Some(n) => Dom.Storage.setItem(key, n->Js.Int.toString, Dom.Storage.localStorage)
    | None => Dom.Storage.removeItem(key, Dom.Storage.localStorage)
    }
  } catch {
  | _ => ()
  }
}

module MakePlayer = (Wasm: WasmController.WasmBridge) => {
  module AudioRuntime = AnimationRuntime.Make(Wasm)
  let readNumber = key => Wasm.options.embedded ? None : readNumber(key)
  let remember = (key, value) => {
    if !Wasm.options.embedded {
      remember(key, value)
    }
  }
  let frameKey = Wasm.videoMeta.name ++ "_fframe"
  let pinKey = Wasm.videoMeta.name ++ "_ffmagnet"
  let clampFrame = (meta: WasmController.videoMeta, frame) =>
    min(meta.durationInFrames - 1, max(0, frame))
  let render = Wasm.renderFrame
  let level = switch Wasm.options.volume {
  | Some(value) => validateVolume(value)
  | None => readNumber(volume_key)->Option.getWithDefault(60)->validateVolume
  }
  let beforeMute = ref(level > 0 ? level : 60)

  module PlayerState = {
    type t = state
    open WasmController

    let clamp = clampFrame(Wasm.videoMeta)
    let savedMagnet = readNumber(pinKey)->Option.map(clamp)

    let initialFrame = switch savedMagnet {
    | Some(frame) => frame
    | None => readNumber(frameKey)->Option.map(clamp)->Option.getWithDefault(0)
    }

    let initial = {
      videoMeta: Wasm.videoMeta,
      frame: initialFrame,
      playState: Paused,
      looping: Wasm.options.loop,
      playbackRate: Wasm.options.playbackRate,
      volume: Wasm.options.muted ? 0 : level,
      svg: render(initialFrame, false),
      magnet: savedMagnet,
    }
  }

  include UseObservable.Pubsub(PlayerState)

  let recordFrame = frame => remember(frameKey, Some(frame))

  let reducer = (state, action) => {
    let playing = state.playState === Playing
    switch action {
    | Seek(frame) => {
        if playing {
          Wasm.notify("seek", frame)
        }
        {...state, frame, svg: render(frame, playing)}
      }
    | NewFrame(frame) => {...state, frame: frame, svg: render(frame, playing)}
    | Refresh(_) => {...state, svg: render(state.frame, playing)}
    | Play => {...state, playState: Playing}
    | Pause => {...state, playState: Paused, svg: render(state.frame, false)}
    | PauseOnError => {...state, playState: Paused}
    | SetLoop(looping) => {...state, looping: looping}
    | SetRate(playbackRate) => {...state, playbackRate}
    | SetMuted(muted) => {...state, volume: muted ? 0 : beforeMute.contents}
    | SetVolume(volume) => {...state, volume: validateVolume(volume)}
    | SetMagnet if state.magnet === Some(state.frame) => {
        ...state,
        magnet: None,
      }
    | SetMagnet => {
        ...state,
        magnet: Some(state.frame),
      }
    }
  }

  let onFrame = (dispatch, startFrame, ~secondsFromStart) => {
    let meta = get().videoMeta
    let lastFrame = meta.durationInFrames - 1
    let nextFrame =
      (secondsFromStart *. meta.fps->Float.fromInt +. startFrame->Float.fromInt)
        ->Utils.Math.floor

    if nextFrame > lastFrame {
      if get().looping {
        let pinned = get().magnet->Option.getWithDefault(0)
        let start = pinned === lastFrame ? 0 : pinned
        let length = meta.durationInFrames - start
        dispatch(Seek(start + mod(nextFrame - start, length)))
      } else {
        // onFrame can seek or start another session before dispatch returns.
        let session = AudioRuntime.generation.contents
        if get().frame !== lastFrame {
          dispatch(NewFrame(lastFrame))
        }
        if session === AudioRuntime.generation.contents && get().playState === Playing {
          dispatch(Pause)
          Wasm.notify("ended", lastFrame)
        }
      }
    } else if nextFrame !== get().frame {
      dispatch(NewFrame(nextFrame))
    }
    get().playState === Playing
  }

  let startPlaying = (dispatch, frame) => {
    AudioRuntime.setVolume(get().volume)
    AudioRuntime.startAnimation(
      ~onFrame=onFrame(dispatch, frame),
      ~currentFrame=frame,
      ~videoMeta=get().videoMeta,
      ~rate=get().playbackRate,
    )
  }

  let rec dispatch = action => {
    let state = get()
    let lastFrame = state.videoMeta.durationInFrames - 1
    switch action {
    | Play if state.playState === Playing => ()
    | (Pause | PauseOnError) if state.playState === Paused => ()
    | SetRate(rate) if rate === state.playbackRate => ()
    | Play if state.frame === lastFrame && lastFrame > 0 =>
      let start = state.magnet->Option.getWithDefault(0)
      dispatch(Seek(start === lastFrame ? 0 : start))
      if get().frame !== lastFrame {
        dispatch(Play)
      }
    | _ =>
      let action = switch action {
      | Seek(frame) => Seek(clampFrame(state.videoMeta, frame))
      | NewFrame(frame) => NewFrame(clampFrame(state.videoMeta, frame))
      | _ => action
      }
      // Rust has already accepted the new timeline, even if drawing it fails.
      let current = switch action {
      | Refresh(meta) if meta !== state.videoMeta => {
          ...state,
          videoMeta: meta,
          frame: clampFrame(meta, state.frame),
          magnet: switch state.magnet {
          | Some(frame) => Some(clampFrame(meta, frame))
          | None => None
          },
        }
      | _ => state
      }
      try {
        // A full-quality still can take longer than the queued audio blocks.
        if action === Pause || action === PauseOnError {
          AudioRuntime.stop()
        }
        let changed = current.videoMeta !== state.videoMeta
        if changed {
          AudioRuntime.resetMixer()
        }
        let next = reducer(current, action)
        set(next)
        let restart = switch action {
        | Play | Seek(_) | SetRate(_) => true
        | Refresh(_) => next.frame !== state.frame || next.videoMeta.fps !== state.videoMeta.fps
        | _ => false
        }
        if next.playState === Playing {
          if restart {
            startPlaying(dispatch, next.frame)
          } else if changed {
            AudioRuntime.setVolume(next.volume)
            AudioRuntime.refreshAudio(next.videoMeta)
          }
        }
        switch action {
        | Pause | PauseOnError | Seek(_) => recordFrame(next.frame)
        | NewFrame(frame) if mod(frame, next.videoMeta.fps) === 0 => recordFrame(frame)
        | SetVolume(_) | SetMuted(_) =>
          if next.volume > 0 {
            beforeMute := next.volume
          }
          AudioRuntime.setVolume(next.volume)
          remember(volume_key, Some(next.volume))
        | SetMagnet => remember(pinKey, next.magnet)
        | _ => ()
        }
        if state.frame !== next.frame {
          Wasm.notify("frame", next.frame)
        }
        if state.playState !== next.playState {
          Wasm.notify(next.playState === Playing ? "play" : "pause", next.frame)
        }
      } catch {
      | Js_exn.Error(error) =>
        // Keep the last good picture. A normal Pause would draw the failing frame again.
        AudioRuntime.stop()
        set({...current, playState: Paused})
        if state.frame !== current.frame {
          Wasm.notify("frame", current.frame)
        }
        if state.playState === Playing {
          Wasm.notify("pause", current.frame)
        }
        Wasm.onError(error)
      }
    }
  }
}
