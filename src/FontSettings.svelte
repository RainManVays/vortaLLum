<script lang="ts">
  import { RotateCcw } from 'lucide-svelte'
  import type { Settings } from './contract'
  import { info, type T, type FontField } from './help'
  import Row from './Row.svelte'

  let {
    t,
    draft,
    change,
  }: {
    t: T
    draft: Settings
    change: (field: FontField, size: number) => void
  } = $props()
  const sizes = [
    { field: 'chat_font_size', max: 26, initial: 15 },
    { field: 'ui_font_size', max: 20, initial: 14 },
  ] as const
</script>

{#each sizes as { field, max, initial }}
  {@const size = draft[field] ?? initial}
  {@const reset = t('Сбросить', 'Reset') + ' · ' + info(t, field).label + ' · ' + initial + ' px'}
  <Row {t} {field} value={size + ' px'}>
    <input
      type="range"
      min="12"
      {max}
      step="1"
      value={size}
      aria-valuetext={size + ' px'}
      oninput={(event) => change(field, event.currentTarget.valueAsNumber)}
    />
    <output>{size} px</output>
    <button
      type="button"
      class="icon"
      title={reset}
      aria-label={reset}
      disabled={size === initial}
      onclick={() => change(field, initial)}><RotateCcw /></button
    >
  </Row>
{/each}
<div class="sample panel">
  <strong>{t('Предпросмотр', 'Preview')}</strong>
  <div>{t('Какой размер текста вам удобнее читать?', 'Which text size feels comfortable to read?')}</div>
  <span class="sub"
    >{t('Сохраните изменения для всех чатов.', 'Save to apply these changes to all chats.')}</span
  >
</div>

<style>
  input {
    flex: 1;
    max-width: 24rem;
  }
  input:focus-visible {
    outline: 2px solid var(--accent-text);
    outline-offset: 2px;
  }
  output {
    min-width: 3.25em;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .sample {
    background: var(--surface-1);
    padding: 14px 16px;
    margin-top: 20px;
    display: grid;
    gap: 6px;
  }
  .sample div {
    font-size: var(--chat-font-size, 15px);
    line-height: 1.55;
  }
</style>
