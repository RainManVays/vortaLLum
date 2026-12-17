import type { Chat } from './contract'
import type { Stored } from './run'

// History arrives as immutable snapshots. Keep individual messages and tool payloads
// out of the reactive proxy graph, even if the whole history is searched.
export class Session implements Chat {
  readonly id: string
  readonly updated_at: number
  pinned = $state(false)
  archived = $state(false)
  title = $state('')
  draft = $state('')
  attachments = $state<Chat['attachments']>()
  settings = $state<Chat['settings']>(null!)
  messages = $state.raw<Stored[]>([])

  constructor(data: Chat) {
    this.id = data.id
    this.updated_at = data.updated_at
    this.pinned = !!data.pinned
    this.archived = !!data.archived
    this.title = data.title
    this.draft = data.draft
    this.attachments = data.attachments
    this.settings = data.settings
    this.messages = data.messages ?? []
  }
}

export type Position = { index: number; offset: number }
// Only keep coordinates here. Chat contents and detached nodes must be collectable.
const positions = new Map<string, Position>()

export function lastPosition(id: string) {
  return positions.get(id)
}

export function rememberPosition(id: string, position?: Position) {
  positions.delete(id)
  if (position) {
    if (positions.size >= 100) positions.delete(positions.keys().next().value!)
    positions.set(id, position)
  }
}

// A single writer per chat survives view changes. A delayed save from a closed
// composer must never overwrite a later edit or resurrect a sent message.
export function draftWriter(
  write: (id: string, text: string) => Promise<void>,
  report: (e: unknown) => void,
) {
  type Entry = { text: string; writing?: Promise<void> }
  const pending = new Map<string, Entry>()
  async function flush(id: string, entry: Entry) {
    while (true) {
      const text = entry.text
      try {
        await write(id, text)
        if (entry.text === text) {
          pending.delete(id)
          return
        }
      } catch (e) {
        if (entry.text !== text) continue
        entry.writing = undefined
        report(e)
        return
      }
    }
  }
  return {
    input(id: string, text: string) {
      const entry: Entry = pending.get(id) ?? { text }
      pending.set(id, entry)
      entry.text = text
      entry.writing ??= flush(id, entry)
    },
    async wait(id: string) {
      while (pending.get(id)?.writing) await pending.get(id)?.writing
      return pending.get(id)?.text
    },
    discard(id: string) {
      pending.delete(id)
    },
    sent(id: string, text: string) {
      const entry = pending.get(id)
      if (entry && !entry.writing && entry.text === text) pending.delete(id)
    },
  }
}
