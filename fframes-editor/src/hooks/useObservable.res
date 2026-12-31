type listener = unit => unit

@module("react")
external useSyncExternalStore: (listener => (. unit) => unit, unit => 'state) => 'state =
  "useSyncExternalStore"

module Make = (Init: {
  type t
  let initial: t
}) => {
  let current = ref(Init.initial)
  let listeners: Js.Set.t<listener> = Js.Set.make()

  let get = () => current.contents
  let set = state => {
    current := state
    listeners->Js.Set.forEach(notify => notify())
  }

  let subscribe = notify => {
    listeners->Js.Set.add(notify)->ignore
    (. ()) => listeners->Js.Set.delete(notify)->ignore
  }

  let useObservable = () => useSyncExternalStore(subscribe, get)
}
