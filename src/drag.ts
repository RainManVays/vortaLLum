import { listen } from '@tauri-apps/api/event'

type Handler = (paths: string[]) => void
const handlers = {
  'drag-enter': new Set<Handler>(),
  'drag-leave': new Set<Handler>(),
  'drag-drop': new Set<Handler>(),
}
type Drag = keyof typeof handlers

// Only the app owns IPC subscriptions. Screen transitions modify local sets
// synchronously, so a delayed unlisten cannot target a replacement screen.
export function connectDrag() {
  let live = true
  const stops: (() => void)[] = []
  for (const [event, set] of Object.entries(handlers)) {
    listen<{ paths?: string[] }>('tauri://' + event, ({ payload }) => {
      if (live) for (const handle of [...set]) handle(payload?.paths ?? [])
    }).then((stop) => {
      if (live) stops.push(stop)
      else stop()
    }).catch(() => {
      // The file picker is still available on platforms without drag support.
    })
  }
  return () => {
    live = false
    for (const stop of stops) stop()
  }
}

export function onDrag(event: Drag, handler: Handler) {
  const set = handlers[event]
  set.add(handler)
  return () => { set.delete(handler) }
}
