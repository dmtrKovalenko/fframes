open Belt

type playState = Playing | Paused

/// The current preview and its playback state. Timeline layout is local to the view.
@genType
type state = {
  videoMeta: WasmController.videoMeta,
  frame: int,
  startPlayingFrame: int,
  playState: playState,
  looping: bool,
  playbackRate: float,
  svg: string,
  volume: option<int>,
  magnet: option<int>,
}

@genType
type action =
  | Seek(int)
  | NewFrame(int)
  | Refresh(WasmController.videoMeta)
  | Play
  | Pause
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
  let initialVolume = Wasm.options.muted ? 0 : level

  module PlayerState = {
    type t = state
    open WasmController

    let clamp = clampFrame(Wasm.videoMeta)
    let savedMagnet = readNumber(pinKey)->Option.map(clamp)

    let initialFrame = switch savedMagnet {
    | Some(frame) => frame
    | None => readNumber(frameKey)->Option.map(clamp)->Option.getWithDefault(0)
    }

    let volume = if Wasm.videoMeta.hasAudio {
      Some(initialVolume)
    } else {
      None
    }

    let initial = {
      videoMeta: Wasm.videoMeta,
      frame: initialFrame,
      startPlayingFrame: initialFrame,
      playState: Paused,
      looping: Wasm.options.loop,
      playbackRate: Wasm.options.playbackRate,
      volume: volume,
      svg: render(initialFrame, false),
      magnet: savedMagnet,
    }
  }

  include UseObservable.Pubsub(PlayerState)

  let recordFrame = frame => remember(frameKey, Some(frame))

  let reducer = action => {
    let state = get()
    let playing = state.playState === Playing
    switch action {
    | Seek(frame) => {...state, frame: frame, svg: render(frame, playing), startPlayingFrame: frame}
    | NewFrame(frame) => {...state, frame: frame, svg: render(frame, playing)}
    | Refresh(meta) if meta === state.videoMeta => {...state, svg: render(state.frame, playing)}
    | Refresh(meta) =>
      let frame = clampFrame(meta, state.frame)
      let volume = switch (meta.hasAudio, state.volume) {
      | (false, _) => None
      | (true, None) => Some(initialVolume)
      | (true, level) => level
      }
      {
        ...state,
        videoMeta: meta,
        frame: frame,
        startPlayingFrame: frame,
        svg: render(frame, playing),
        volume: volume,
        magnet: state.magnet->Option.map(clampFrame(meta)),
      }
    | Play => {...state, playState: Playing, startPlayingFrame: state.frame}
    | Pause =>
      let svg = if playing {
        render(state.frame, false)
      } else {
        state.svg
      }
      {...state, playState: Paused, svg: svg}
    | SetLoop(looping) => {...state, looping: looping}
    | SetRate(playbackRate) => {
        ...state,
        playbackRate: playbackRate,
        startPlayingFrame: state.frame,
      }
    | SetMuted(muted) =>
      let volume = muted ? 0 : beforeMute.contents
      {...state, volume: Some(volume)}
    | SetVolume(volume) => {...state, volume: Some(validateVolume(volume))}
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

  let onFrame = (dispatch, ~secondsFromStart) => {
    let meta = get().videoMeta
    let lastFrame = meta.durationInFrames - 1
    let nextFrame =
      (secondsFromStart *. meta.fps->Float.fromInt +. get().startPlayingFrame->Float.fromInt)
        ->Utils.Math.floor

    if nextFrame > lastFrame {
      if get().looping {
        let pinned = get().magnet->Option.getWithDefault(0)
        let start = pinned === lastFrame ? 0 : pinned
        let length = meta.durationInFrames - start
        dispatch(Seek(start + mod(nextFrame - start, length)))
      } else {
        if get().frame !== lastFrame {
          dispatch(NewFrame(lastFrame))
        }
        if get().playState === Playing {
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
    get().volume->Option.forEach(AudioRuntime.setVolume)
    AudioRuntime.startAnimation(
      ~onFrame=onFrame(dispatch),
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
    | Pause if state.playState === Paused => ()
    | SetVolume(_) | SetMuted(_) if state.volume === None => ()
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
      try {
        let next = reducer(action)
        set(next)
        if next.videoMeta !== state.videoMeta {
          AudioRuntime.stop()
          AudioRuntime.releaseMixer()
        }
        let restart = switch action {
        | Play | Seek(_) => true
        | SetRate(_) => next.playbackRate !== state.playbackRate
        | _ => next.videoMeta !== state.videoMeta
        }
        if next.playState === Playing && restart {
          startPlaying(dispatch, next.frame)
        }
        switch action {
        | Pause =>
          AudioRuntime.stop()
          recordFrame(next.frame)
        | Seek(_) => recordFrame(next.frame)
        | NewFrame(frame) if mod(frame, next.videoMeta.fps) === 0 => recordFrame(frame)
        | SetVolume(_) | SetMuted(_) =>
          next.volume->Option.forEach(volume => {
            if volume > 0 {
              beforeMute := volume
            }
            AudioRuntime.setVolume(volume)
            remember(volume_key, Some(volume))
          })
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
        set({...state, playState: Paused})
        if state.playState === Playing {
          Wasm.notify("pause", state.frame)
        }
        Wasm.onError(error)
      }
    }
  }
}
