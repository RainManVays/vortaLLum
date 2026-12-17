<script lang="ts">
  import { onMount, tick, untrack, type Snippet } from 'svelte'
  import type { SearchJump } from './contract'
  import type { Stored } from './run'
  import { lastPosition, rememberPosition } from './session.svelte'

  let {
    id,
    messages,
    jump,
    query,
    clearJump,
    stick = $bindable(),
    children,
  }: {
    id: string
    messages: Stored[]
    jump?: SearchJump
    query: string
    clearJump: () => void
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

  $effect(() => {
    if (!jump) return
    const reset = query !== jump.query
    position = reset ? jump.prior : { index: jump.positions[jump.index], offset: 0 }
    stick = !position
    if (position) center = position.index
    rememberPosition(id, position)
    if (reset) clearJump()
    tick().then(positionFeed)
  })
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
      // Fractional line heights can leave a sliver of the preceding row at the top.
      const target = inset + offset + position.offset
      feed.scrollTop = position.offset === 0 ? Math.ceil(target) : target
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
    let chatSize = ''
    const observer = new ResizeObserver((entries) => {
      measure()
      // Reflow after a window/font change keeps the last line visible for readers following the end.
      const size = getComputedStyle(feed).getPropertyValue('--chat-font-size')
      const reflow = chatSize !== size || entries.some(({ target }) => target === feed)
      chatSize = size
      if (stick && reflow) feed.scrollTop = feed.scrollHeight
      // Expanding a code block or a tool at the end must leave its heading in view.
      else if (stick && feed.scrollHeight - feed.scrollTop - feed.clientHeight >= 60) scroll()
    })
    observer.observe(feed)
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
    <div class="history-row" class:match={jump?.positions[jump.index] === start + i} data-index={start + i}>
      {@render children(msg)}
    </div>
  {/each}
</div>
<div style:height={after + 'px'}></div>

<style>
  .match {
    margin-inline: -9px;
    padding-inline: 9px;
    background: var(--accent-bg);
    box-shadow: inset 3px 0 var(--accent-text);
  }
  .history-row {
    display: flow-root;
  }
</style>
