@module("../Studio") external useRefresh: (WasmController.videoMeta => unit) => unit = "useRefresh"

module BareView = {
  @module("./BareView") @react.component
  external make: (
    ~frame: int,
    ~playing: bool,
    ~seek: int => unit,
    ~play: unit => unit,
    ~pause: unit => unit,
    ~setLoop: bool => unit,
    ~setMuted: bool => unit,
    ~setPlaybackRate: float => unit,
    ~setVolume: int => unit,
    ~children: React.element,
  ) => React.element = "BareView"
}

@genType.as("BarePlayer") @react.component
let make = () => {
  let context = EditorContext.useEditorContext()
  let (player, dispatch) = context.usePlayer()
  let picture = React.useMemo1(
    () => player.svg->VDom.parseReactElement({htmlparser2: {xmlMode: true}}),
    [player.svg],
  )
  useRefresh(Hooks.useEvent(meta => dispatch(Refresh(meta))))

  <BareView
    frame=player.frame
    playing={player.playState === Playing}
    seek={frame => dispatch(Seek(frame))}
    play={() => dispatch(Play)}
    pause={() => dispatch(Pause)}
    setLoop={value => dispatch(SetLoop(value))}
    setMuted={value => dispatch(SetMuted(value))}
    setPlaybackRate={value => dispatch(SetRate(value))}
    setVolume={value => dispatch(SetVolume(value))}>
    {picture}
  </BareView>
}
