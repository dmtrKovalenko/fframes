open Icons

@module("./icons/frame-f.svg") external mark: string = "default"
@module("./Timeline/time") external clock: (int, int) => string = "clock"

module PlaybackFps = {
  @react.component @module("./PlaybackFps")
  external make: (~frame: int, ~playing: bool, ~fps: int) => React.element = "PlaybackFps"
}

module LoopIcon = {
  @react.component @module("@openai/apps-sdk-ui/components/Icon")
  external make: unit => React.element = "Loop"
}

module SidebarIcon = {
  @react.component @module("@openai/apps-sdk-ui/components/Icon")
  external make: unit => React.element = "Sidebar"
}

@genType.as("Dock") @react.component
let make = (
  ~branded: bool,
  ~fullscreen: bool,
  ~toggleFullscreen: unit => unit,
  ~toggleProject: unit => unit,
  ~expanded: bool,
  ~togglePlayback: unit => unit,
  ~jump: int => unit,
  ~tools: React.element,
) => {
  let context = EditorContext.useEditorContext()
  let (player, dispatch) = context.usePlayer()
  let {durationInFrames, fps} = player.videoMeta
  let playing = player.playState === Playing
  let interval = context.options.rewindStepInSeconds
  let seconds = interval->Belt.Int.toString
  let pin = player.magnet === Some(player.frame)

  <div className="ff-transport" role="group" ariaLabel="Playback controls">
    <div className="ff-time tabular">
      <span>
        {React.string(clock(player.frame, fps))}
        <span className="ff-quiet"> {React.string(" / " ++ clock(durationInFrames, fps))} </span>
      </span>
      <div className="ff-counter">
        {branded
          ? <img src={"data:image/svg+xml;base64," ++ mark} alt="" />
          : <span className="ff-quiet"> {React.string("#")} </span>}
        <span>
          {React.int(player.frame)}
          <span className="ff-quiet">
            {React.string(" / " ++ (durationInFrames - 1)->Belt.Int.toString)}
          </span>
        </span>
        <IconButton
          label={pin ? "Unpin frame" : "Pin frame"}
          shortcut="M"
          pressed=pin
          className="ff-pin"
          onClick={() => dispatch(SetMagnet)}>
          <PinIcon />
        </IconButton>
      </div>
    </div>
    <div className="ff-buttons">
      <IconButton
        label={"Back " ++ seconds ++ "s"}
        shortcut="←"
        onClick={() => jump(-1)}
        className="ff-jump">
        <RewindIcon /> <span> {React.string(seconds)} </span>
      </IconButton>
      <IconButton
        label={playing ? "Pause" : "Play"}
        shortcut="Space"
        variant=IconButton.Brand
        size=IconButton.Lg
        className="ff-play"
        onClick=togglePlayback>
        {playing ? <PauseIcon /> : <PlayIcon />}
      </IconButton>
      <IconButton
        label={"Forward " ++ seconds ++ "s"}
        shortcut="→"
        onClick={() => jump(1)}
        className="ff-jump">
        <ForwardIcon /> <span> {React.string(seconds)} </span>
      </IconButton>
    </div>
    <div className="ff-actions">
      <PlaybackFps frame=player.frame playing fps />
      tools
      {if player.videoMeta.hasAudio {
        let volume = player.volume
        <div className="ff-volume">
          <IconButton
            label={volume === 0 ? "Unmute" : "Mute"} onClick={() => dispatch(SetMuted(volume > 0))}>
            {volume === 0 ? <MuteIcon /> : <VolumeIcon />}
          </IconButton>
          <div className="ff-level">
            <Slider
              label="Volume"
              min=0
              max=100
              value=volume
              step=1
              disabled=false
              onValueChange={value => dispatch(SetVolume(value))}
            />
          </div>
        </div>
      } else {
        React.null
      }}
      {fullscreen
        ? React.null
        : <IconButton
            label="Edit"
            shortcut="E or ⌘B"
            pressed=expanded
            className="ff-edit"
            onClick=toggleProject>
            <SidebarIcon />
          </IconButton>}
      <div className="ff-divider" />
      <IconButton
        label="Loop"
        shortcut="R"
        pressed=player.looping
        className="ff-loop"
        onClick={() => dispatch(SetLoop(!player.looping))}>
        <LoopIcon />
      </IconButton>
      <IconButton
        label={fullscreen ? "Exit fullscreen" : "Fullscreen"} shortcut="F" onClick=toggleFullscreen>
        {fullscreen ? <CollapseIcon /> : <ExpandIcon />}
      </IconButton>
    </div>
  </div>
}
