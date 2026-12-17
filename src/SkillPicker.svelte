<script lang="ts">
  import { tick } from 'svelte'
  import type { T } from './help'
  import { api, errorHint } from './backend'
  import { BookOpen } from 'lucide-svelte'

  type Entry = { alias: string; name: string; description: string }
  let {
    t,
    enabled,
    insert,
    manage,
    activeId = $bindable(),
  }: {
    t: T
    enabled: boolean
    insert: (start: number, end: number, text: string) => void
    manage: () => void
    activeId?: string
  } = $props()
  let token = $state<{ start: number; end: number; prefix: string; query: string }>()
  let list = $state.raw<Entry[]>([])
  let error = $state('')
  let loading = $state(false)
  let index = $state(0)
  let generation = 0
  let matches = $derived.by(() => {
    const query = token?.query ?? ''
    if (!query) return list
    const names = list.filter((v) => v.alias.startsWith(query))
    return names.concat(
      list.filter(
        (v) =>
          !v.alias.startsWith(query) &&
          (v.alias + ' ' + v.name + ' ' + v.description).toLowerCase().includes(query),
      ),
    )
  })
  $effect(() => {
    activeId = token && matches[index] ? 'chat-skill-' + index : undefined
  })

  export function close() {
    generation++
    token = undefined
    list = []
    error = ''
    loading = false
  }

  export async function update(editor: HTMLTextAreaElement) {
    const { selectionStart: caret, selectionEnd, value } = editor
    const match = /(?:^|\s)([/@])([\p{L}\p{M}\p{N}_-]*)$/u.exec(value.slice(0, caret))
    if (selectionEnd !== caret || !match) return close()
    const start = caret - match[2].length - 1
    const end = caret + (/^[\p{L}\p{M}\p{N}_-]*/u.exec(value.slice(caret))?.[0].length ?? 0)
    if (value[end] && !/[\s.,!?:;)\]»]/.test(value[end])) return close()
    const fresh = !token || start !== token.start
    token = { start, end, prefix: match[1], query: match[2].toLowerCase() }
    index = 0
    if (!fresh || !enabled) return
    const request = ++generation
    loading = true
    try {
      const items = await api<Entry[]>('enabled_skills')
      if (request === generation) list = items
    } catch (e) {
      if (request === generation)
        error = errorHint(String(e), t) || t('Скиллы недоступны', 'Skills unavailable')
    } finally {
      if (request === generation) loading = false
    }
  }

  function choose(entry: Entry) {
    if (!token) return
    const { start, end, prefix } = token
    close()
    insert(start, end, prefix + entry.alias)
  }

  export function handle(e: KeyboardEvent) {
    if (!token || e.isComposing || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return false
    if (e.key === 'Escape') {
      e.preventDefault()
      close()
      return true
    }
    if (!matches.length && !loading) {
      if (e.key === 'Enter' || e.key.startsWith('Arrow')) close()
      return false
    }
    if (!['ArrowDown', 'ArrowUp', 'Enter', 'Tab'].includes(e.key)) return false
    e.preventDefault()
    if (!matches.length) return true
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      index = (index + (e.key === 'ArrowDown' ? 1 : -1) + matches.length) % matches.length
      tick().then(() => document.getElementById('chat-skill-' + index)?.scrollIntoView({ block: 'nearest' }))
    } else if (!e.repeat) choose(matches[index])
    return true
  }
</script>

{#if token && (loading || error || matches.length || !token.query)}
  <div class="picker panel">
    <div class="row heading">
      <BookOpen /><strong>{t('Скиллы', 'Skills')}</strong>
      <span class="grow"></span>
      {#if matches.length}<span class="sub">↑ ↓ · Enter · Tab · Esc</span>{/if}
    </div>
    {#if loading}<p class="sub">{t('Загрузка…', 'Loading…')}</p>
    {:else if error || !matches.length}
      {#if error}<p class="error">{error}</p>{/if}
      <button
        onmousedown={(e) => e.preventDefault()}
        onclick={() => {
          close()
          manage()
        }}
      >
        {t('Подключить скиллы', 'Manage skills')}
      </button>
    {:else}
      <div role="listbox" id="chat-skills" aria-label={t('Подключённые скиллы', 'Enabled skills')}>
        {#each matches as item, i (item.alias)}
          <button
            role="option"
            id={'chat-skill-' + i}
            tabindex="-1"
            aria-selected={i === index}
            onmousedown={(e) => e.preventDefault()}
            onclick={() => choose(item)}
            title={item.description}
          >
            <strong>{token.prefix}{item.alias}</strong>
            <span class="sub">{item.description || item.name}</span>
          </button>
        {/each}
      </div>
    {/if}
  </div>
{/if}

<style>
  .picker {
    position: absolute;
    z-index: 4;
    left: 0;
    bottom: 100%;
    width: min(100%, 560px);
    padding: 7px;
    background: var(--surface-4);
    box-shadow: 0 6px 24px #0002;
    overflow-wrap: anywhere;
  }
  .heading {
    padding: 5px 8px;
    font-size: 0.9286rem;
    flex-wrap: wrap;
  }
  [role='listbox'] {
    max-height: min(31vh, 300px);
    overflow: auto;
    overscroll-behavior: contain;
  }
  [role='option'] {
    width: 100%;
    display: grid;
    text-align: left;
    justify-content: stretch;
    border-color: transparent;
    background: transparent;
    gap: 3px;
    white-space: normal;
    padding: 7px 9px;
  }
  [aria-selected='true'] {
    background: var(--accent-bg);
    color: var(--accent-text);
  }
  .sub {
    display: -webkit-box;
    line-clamp: 2;
    -webkit-line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
</style>
