<script lang="ts">
  import { onMount, tick, untrack, type Snippet } from 'svelte'
  import type { Stored } from './run'
  import { lastPosition, rememberPosition } from './session.svelte'

  let {
    id,
    messages,
    stick = $bindable(),
    children,
  }: {
    id: string
    messages: Stored[]
    stick: boolean
    children: Snippet<[Stored]>
  } = $props()

  // One bounded window with overscan on both sides. The live reply stays mounted
  // outside this window even while the user is reading an earlier message.
  const limit = 48
  let slice: HTMLDivElement
  let feed: HTMLElement
  let inset = 0
  const heights = new WeakMap<Stored, number>()
  let revision = $state(0)
  const offsets = $derived.by(() => {
    void revision
    const values = new Float64Array(messages.length + 1)
    for (let i = 0; i < messages.length; i++) {
      const row = messages[i]
      const estimate = row.role === 'assistant' ? (row.content ? 132 : 0) : 76
      values[i + 1] = values[i] + (heights.get(row) ?? estimate)
    }
    return values
  })
  let position = untrack(() => lastPosition(id))
  let center = $state(position?.index ?? 0)
  const last = $derived(Math.max(0, messages.length - limit))
  const start = $derived(stick ? last : Math.max(0, Math.min(last, center - 16)))
  const rows = $derived(messages.slice(start, start + limit))
  const after = $derived(offsets[messages.length] - offsets[start + rows.length])

  function measure() {
    if (!slice?.isConnected) return
    let changed = false
    for (let i = 0; i < rows.length; i++) {
      const height = slice.children[i]?.getBoundingClientRect().height
      if (height == null || heights.get(rows[i]) === height) continue
      heights.set(rows[i], height)
      changed = true
    }
    if (changed) revision++
  }
  function positionFeed() {
    if (!feed?.isConnected) return
    if (!stick && position) {
      // Anchor by message, not absolute pixels: earlier rows may have just
      // acquired real heights or been rewrapped after a font/width change.
      const offset = offsets[Math.min(position.index, messages.length)]
      feed.scrollTop = inset + offset + position.offset
    }
  }
  function scroll() {
    if (!feed?.isConnected) return
    stick = feed.scrollHeight - feed.scrollTop - feed.clientHeight < 60
    if (stick) {
      position = undefined
      rememberPosition(id)
      return
    }
    const y = feed.scrollTop - inset
    let lo = 0
    let hi = messages.length
    while (lo < hi) {
      const mid = (lo + hi) >>> 1
      if (offsets[mid + 1] <= y) lo = mid + 1
      else hi = mid
    }
    position = { index: lo, offset: y - offsets[lo] }
    rememberPosition(id, position)
    if (lo < start + 8 || lo >= start + limit - 16) center = lo
  }
  $effect(() => {
    void rows
    untrack(measure)
    if (stick) {
      rememberPosition(id)
      tick().then(() => {
        if (feed?.isConnected && stick) feed.scrollTop = feed.scrollHeight
      })
    }
  })
  $effect(() => {
    void offsets
    void stick
    tick().then(positionFeed)
  })
  onMount(() => {
    feed = slice.closest('.feed')!
    inset = parseFloat(getComputedStyle(slice.parentElement!).paddingTop)
    feed.addEventListener('scroll', scroll)
    const observer = new ResizeObserver(() => {
      measure()
      // Expanding a code block or a tool at the end must leave its heading in view.
      if (stick && feed.scrollHeight - feed.scrollTop - feed.clientHeight >= 60) scroll()
    })
    observer.observe(slice)
    return () => {
      observer.disconnect()
      feed.removeEventListener('scroll', scroll)
    }
  })
</script>

<div style:height={offsets[start] + 'px'}></div>
<div bind:this={slice}>
  {#each rows as msg, i (msg)}
    <div class="history-row" data-index={start + i}>{@render children(msg)}</div>
  {/each}
</div>
<div style:height={after + 'px'}></div>

<style>
  .history-row {
    display: flow-root;
  }
</style>
