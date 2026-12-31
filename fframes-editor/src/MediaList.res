open Belt

@module("./ui/Timeline/time") external formatSeconds: float => string = "formatSeconds"

module LoadedMediaIcon = {
  @react.component
  let make = (~name, ~media: MediaLoader.processedMedia) => {
    <div
      className="flex size-10 shrink-0 items-center justify-center overflow-hidden rounded-lg bg-primary-soft-alpha text-secondary [&>svg]:size-5">
      {switch media {
      | Image({src}) =>
        React.cloneElement(
          <img src alt=name className="size-full object-cover" />,
          {"loading": "lazy"},
        )
      | Audio(_) => <Icons.MusicIcon />
      | Error(_) => <span className="font-semibold text-orange-400"> {React.string("!")} </span>
      | Font(_) => <Icons.FontIcon />
      | Subtitles(_) => <Icons.CaptionsIcon />
      | Lottie(_) => <Icons.AnimationIcon />
      }}
    </div>
  }
}

let stringifyFontWeight = weight => {
  switch weight {
  | 100 => "Thin"
  | 200 => "Extra light"
  | 300 => "Light"
  | 400 => "Regular"
  | 500 => "Medium"
  | 600 => "Semi Bold"
  | 700 => "Bold"
  | 800 => "Extra bold"
  | 900 => "Black"
  | _ => "Unknown"
  }
}

module LoadedMedia = {
  @react.component
  let make = (~name, ~media: MediaLoader.processedMedia) => {
    <li
      title={switch media {
      | Error(message) => message
      | _ => name
      }}
      className="flex items-center gap-3 p-2">
      <LoadedMediaIcon media name />
      <div className="flex min-w-0 flex-1 flex-col">
        <p className="truncate text-sm text-default"> {name->React.string} </p>
        <p className="truncate text-xs text-secondary">
          {switch media {
          | Audio(buffer) =>
            let duration = buffer->WebAudio.AudioBuffer.duration->formatSeconds
            let rate = buffer->WebAudio.AudioBuffer.sampleRate->Int.toString
            React.string(`${duration}, ${rate} Hz`)
          | Font({name, style, weight}) =>
            let suffix = style === "normal" ? "" : ` ${style}`
            React.string(`${name} ${weight->stringifyFontWeight}${suffix}`)
          | Subtitles(phrasesCount) => React.string(`${phrasesCount->Int.toString} phrases`)
          | Error(message) => React.string(message)
          | Lottie(duration) => `Lottie, ${duration->formatSeconds}`->React.string
          | Image({width, height}) => `${width->Int.toString} × ${height->Int.toString}`->React.string
          }}
        </p>
      </div>
    </li>
  }
}

@react.component
let make = React.memo((~media) => {
  if media->Map.String.isEmpty {
    React.null
  } else {
    <>
      <h2 className="px-4 pb-1 pt-4 text-xs font-medium text-secondary">
        {React.string("Media")}
      </h2>
      <ul ariaLabel="Media" className="px-2 pb-4">
        {media
        ->Map.String.toArray
        ->Array.map(((name, media)) => <LoadedMedia key=name name media />)
        ->React.array}
      </ul>
    </>
  }
})
