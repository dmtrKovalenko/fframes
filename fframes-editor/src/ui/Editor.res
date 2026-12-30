@module("../Studio") external useRefresh: (WasmController.videoMeta => unit) => unit = "useRefresh"

module StudioView = {
  @module("./StudioView") @react.component
  external make: (
    ~theme: string,
    ~frame: int,
    ~playing: bool,
    ~seek: int => unit,
    ~play: unit => unit,
    ~pause: unit => unit,
    ~looping: bool,
    ~setLoop: bool => unit,
    ~setMuted: bool => unit,
    ~setPlaybackRate: float => unit,
    ~pin: unit => unit,
    ~magnet: int=?,
    ~volume: int=?,
    ~setVolume: int => unit,
    ~media: React.element,
    ~children: React.element,
  ) => React.element = "StudioView"
}

@genType.as("Editor") @react.component
let make = () => {
  let context = EditorContext.useEditorContext()
  let theme = Theme.useTheme(context.options.theme->Belt.Option.getWithDefault(#system))
  let (player, dispatch) = context.usePlayer()
  let seek = React.useCallback1(frame => dispatch(Seek(frame)), [dispatch])
  // Parse once per frame. The view re-renders for other reasons too.
  let picture = React.useMemo1(
    () => player.svg->VDom.parseReactElement({htmlparser2: {xmlMode: true}}),
    [player.svg],
  )
  useRefresh(Hooks.useEvent(meta => dispatch(Refresh(meta))))

  <Tooltip.Provider>
    <StudioView
      theme
      frame=player.frame
      playing={player.playState === Playing}
      seek
      play={() => dispatch(Play)}
      pause={() => dispatch(Pause)}
      looping=player.looping
      setLoop={value => dispatch(SetLoop(value))}
      setMuted={value => dispatch(SetMuted(value))}
      setPlaybackRate={value => dispatch(SetRate(value))}
      pin={() => dispatch(SetMagnet)}
      magnet=?{player.magnet}
      volume=?{player.volume}
      setVolume={value => dispatch(SetVolume(value))}
      media={<MediaList media=context.media />}>
      {picture}
    </StudioView>
  </Tooltip.Provider>
}
