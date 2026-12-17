<script lang="ts">
  import { onDestroy } from 'svelte'
  import { Check, Copy, Code, Text } from 'lucide-svelte'
  import type { T } from './help'
  import { markdown, copy } from './markdown'

  let { t, text, streaming = false }: { t: T; text: string; streaming?: boolean } = $props()
  let raw = $state(false)
  let result = $state('')
  let answer = $state<HTMLDivElement>()
  let timer: ReturnType<typeof setTimeout>
  let disposed = false
  onDestroy(() => {
    disposed = true
    clearTimeout(timer)
  })
  const copyText = $derived(t('Копировать', 'Copy'))
  const toggle = $derived(raw ? 'Markdown' : t('Исходник', 'Source'))
  $effect(() => {
    if (!answer || streaming || raw) return
    void text
    const code = answer.querySelectorAll('pre')
    const label = copyText
    const buttons = Array.from(code, (el) => {
      let reset: ReturnType<typeof setTimeout>
      const btn = document.createElement('button')
      btn.className = 'copy-code'
      btn.textContent = label
      btn.onclick = async () => {
        const ok = await copy(el.textContent ?? '')
        if (!btn.isConnected) return
        clearTimeout(reset)
        btn.textContent = ok ? '✓' : t('Ошибка', 'Failed')
        reset = setTimeout(() => (btn.textContent = label), 1600)
      }
      el.before(btn)
      return () => {
        clearTimeout(reset)
        btn.onclick = null
        btn.remove()
      }
    })
    return () => buttons.forEach((cleanup) => cleanup())
  })
</script>

{#if raw}
  <pre class="source">{text}</pre>
{:else}
  <div bind:this={answer} class="markdown">{@html markdown(text)}</div>
{/if}
{#if !streaming}
  <div class="answer-tools">
    <button
      class="icon"
      aria-label={copyText}
      title={copyText}
      onclick={async () => {
        const ok = await copy(text)
        if (disposed) return
        clearTimeout(timer)
        result = ok ? '✓' : t('Ошибка', 'Failed')
        timer = setTimeout(() => (result = ''), 1600)
      }}
      >{#if result === '✓'}<Check />{:else}<Copy />{/if}</button
    >
    <button class="icon" aria-label={toggle} title={toggle} onclick={() => (raw = !raw)}
      >{#if raw}<Text />{:else}<Code />{/if}</button
    >
    {#if result && result !== '✓'}{result}{/if}
  </div>
{/if}

<style>
  .answer-tools {
    display: flex;
    gap: 4px;
    margin: 6px 0 0 -6px;
    color: var(--text-3);
  }
  .answer-tools button {
    height: 26px;
    width: 26px;
    min-height: 26px;
  }
  .markdown :global(pre),
  .source {
    font-size: 0.875em;
  }
  .source {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .markdown :global(:first-child) {
    margin-top: 0;
  }
  .markdown :global(:last-child) {
    margin-bottom: 0;
  }
  .markdown :global(p),
  .markdown :global(ul),
  .markdown :global(ol),
  .markdown :global(blockquote) {
    max-width: 85ch;
  }
  .markdown :global(table) {
    display: block;
    max-width: 100%;
    overflow: auto;
    border-collapse: collapse;
  }
  .markdown :global(th),
  .markdown :global(td) {
    padding: 5px 9px;
    border: 1px solid var(--border-2);
  }
  .markdown :global(code) {
    font-family: var(--font-code);
    font-size: 0.875em;
    background: var(--surface-2);
    border-radius: 4px;
    padding: 2px 4px;
  }
  .markdown :global(pre) {
    overflow: auto;
    background: var(--surface-2);
    border-radius: 7px;
    padding: 12px;
  }
  .markdown :global(pre code) {
    font-size: inherit;
    padding: 0;
  }
  .markdown :global(.copy-code) {
    display: block;
    font-size: 0.857rem;
    margin: 8px 0 0 auto;
    min-height: 24px;
  }
  .markdown :global(blockquote) {
    margin-inline: 0;
    padding-left: 14px;
    border-left: 3px solid var(--border-3);
  }
  .markdown :global(h1) {
    font-size: 1.4em;
  }
  .markdown :global(h2) {
    font-size: 1.25em;
  }
  .markdown :global(h3) {
    font-size: 1.1em;
  }
</style>
