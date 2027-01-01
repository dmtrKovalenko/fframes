type t = Light | Dark

type mediaQueryList
@val @scope("window") external matchMedia: string => mediaQueryList = "matchMedia"
@get external matches: mediaQueryList => bool = "matches"
@send
external addChangeListener: (mediaQueryList, @as("change") _, unit => unit) => unit =
  "addEventListener"
@send
external removeChangeListener: (mediaQueryList, @as("change") _, unit => unit) => unit =
  "removeEventListener"

let darkQuery = "(prefers-color-scheme: dark)"

let resolve = (preference: [#system | #light | #dark]) =>
  switch preference {
  | #light => Light
  | #dark => Dark
  | #system => matchMedia(darkQuery)->matches ? Dark : Light
  }

let toString = theme =>
  switch theme {
  | Light => "light"
  | Dark => "dark"
  }

// Apply the resolved preference to the editor host so embeds leave the page theme alone.
let useTheme = (preference: [#system | #light | #dark]) => {
  let (theme, setTheme) = React.useState(() => resolve(preference))

  React.useEffect1(() => {
    setTheme(_ => resolve(preference))

    switch preference {
    | #system => {
        let query = matchMedia(darkQuery)
        let onChange = () => setTheme(_ => resolve(preference))
        query->addChangeListener(onChange)
        Some(() => query->removeChangeListener(onChange))
      }
    | _ => None
    }
  }, [preference])

  toString(theme)
}
