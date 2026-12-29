type editorContext = {
  videoMeta: WasmController.videoMeta,
  options: WasmController.options,
  media: Belt.Map.String.t<MediaLoader.processedMedia>,
  @uncurry
  usePlayer: unit => (Player.state, Player.action => unit),
}

let editorContext = React.createContext(None)
let providerElement = React.Context.provider(editorContext)

let useEditorContext = () => {
  let context = React.useContext(editorContext)

  switch context {
  | Some(context) => context
  | _ => failwith("Missing editorContext.")
  }
}

module MakeEditorContext = (Wasm: WasmController.WasmBridge) => {
  module PlayerObserver = Player.MakePlayer(Wasm)

  @react.component @genType
  let make = (~children) => {
    React.useEffect0(() => Some(PlayerObserver.AudioRuntime.dispose))
    let usePlayer = () => {
      (PlayerObserver.useObservable(), PlayerObserver.dispatch)
    }

    React.createElement(
      providerElement,
      {
        "value": Some({
          videoMeta: Wasm.videoMeta,
          usePlayer: usePlayer,
          options: Wasm.options,
          media: Wasm.media,
        }),
        "children": children,
      },
    )
  }
}

@genType.as("EditorContext")
let makeEditorContextComponent = (
  ~renderFrame: (int, bool) => string,
  ~videoMeta: WasmController.videoMeta,
  ~options: WasmController.options,
  ~entries: array<(string, MediaLoader.processedMedia)>,
  ~notify: (string, int) => unit,
  ~onError: Js.Error.t => unit,
) => {
  module Bridge = {
    let renderFrame = renderFrame
    let videoMeta = videoMeta
    let options = options
    let media = Belt.Map.String.fromArray(entries)
    let notify = notify
    let onError = onError
  }

  module Context = MakeEditorContext(Bridge)

  @react.component
  let make = (~children) => {
    <Context> {children} </Context>
  }

  make
}
