<script lang="ts">
  import { CircleHelp, X } from 'lucide-svelte'
  import { onMount, tick } from 'svelte'
  import { info, type Field, type T } from './help'

  let {
    t,
    field,
    current = '',
    details = '',
    subject = '',
  }: { t: T; field: Field; current?: string; details?: string; subject?: string } = $props()
  let entry = $derived(info(t, field))
  let title = $derived(subject || entry.label)
  let tip = $state<HTMLSpanElement>()
  let button: HTMLButtonElement
  let modal: HTMLDialogElement
  let bounds = $state('')
  let step = $state('')
  let source = $state('')
  let peek = $state(false)
  let x = $state(0),
    y = $state(0)
  let timer: ReturnType<typeof setTimeout>
  function open() {
    hide()
    const group = button.closest('.field')
    const number = group?.querySelector<HTMLInputElement>('input[type=number],input[type=range]')
    const unit = field.endsWith('_mib')
      ? t(' МиБ', ' MiB')
      : field.endsWith('_font_size')
        ? ' px'
        : field === 'idle_seconds'
          ? t(' с', ' s')
          : ['context', 'max_tokens'].includes(field)
            ? t(' токенов', ' tokens')
            : ''
    bounds = number?.min && number.max ? number.min + '…' + number.max + unit : ''
    step = number && number.step !== 'any' ? number.step || '1' : ''
    source = group?.querySelector('.sources .active')?.textContent?.trim() ?? ''
    modal.showModal()
  }
  function show(event: Event) {
    if (event.target instanceof Element && event.target.closest('.help') && event.target !== button) return
    clearTimeout(timer)
    timer = setTimeout(async () => {
      const openDialog = document.querySelector('dialog[open]')
      if (modal.open || !button.isConnected || (openDialog && !openDialog.contains(button))) return
      peek = true
      await tick()
      if (!tip || !peek || !tip.isConnected) return
      tip.showPopover?.()
      const rect = button.getBoundingClientRect()
      const { width, height } = tip.getBoundingClientRect()
      x = Math.max(10, Math.min(rect.left, window.innerWidth - width - 10))
      y = Math.max(
        10,
        rect.bottom + height + 18 > window.innerHeight ? rect.top - height - 8 : rect.bottom + 8,
      )
    }, 400)
  }
  function hide() {
    clearTimeout(timer)
    // focusout can be dispatched synchronously while a conditional field unmounts.
    queueMicrotask(() => {
      peek = false
    })
  }
  $effect(() => {
    if (!peek) return
    const dismiss = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.isComposing || modal.open) return
      if (e.target instanceof Element && e.target.closest('dialog[open]') && !button.closest('dialog[open]'))
        return
      e.preventDefault()
      hide()
    }
    window.addEventListener('keydown', dismiss, true)
    return () => window.removeEventListener('keydown', dismiss, true)
  })
  onMount(() => {
    const group = button.closest<HTMLElement>('.field,[data-help-trigger]')
    // The profile explains the shared token budget below both fields.
    if (group?.closest('#profile-form') && (field === 'context' || field === 'max_tokens')) return
    const trigger = group?.querySelector('.help') === button ? group : button
    trigger.addEventListener('mouseenter', show)
    trigger.addEventListener('mouseleave', hide)
    trigger.addEventListener('focusin', show)
    trigger.addEventListener('focusout', hide)
    const scroller = trigger.closest('.model-detail,dialog')
    scroller?.addEventListener('scroll', hide)
    window.addEventListener('resize', hide)
    return () => {
      clearTimeout(timer)
      trigger.removeEventListener('mouseenter', show)
      trigger.removeEventListener('mouseleave', hide)
      trigger.removeEventListener('focusin', show)
      trigger.removeEventListener('focusout', hide)
      scroller?.removeEventListener('scroll', hide)
      window.removeEventListener('resize', hide)
    }
  })
</script>

<button
  type="button"
  class="icon help"
  aria-label={title + ' · F1'}
  data-field={field}
  aria-haspopup="dialog"
  bind:this={button}
  onclick={open}
  onkeydown={(event) => {
    if (event.key === 'F1' && !event.defaultPrevented) {
      event.preventDefault()
      open()
    }
  }}><CircleHelp size={15} /></button
>
{#if peek}
  <span
    class="tip"
    bind:this={tip}
    popover="manual"
    role="tooltip"
    style:left={x + 'px'}
    style:top={y + 'px'}
  >
    <strong>{title}</strong>
    {entry.summary}
    {entry.effect}
  </span>
{/if}
<dialog bind:this={modal} aria-label={title} data-help onclose={hide}>
  <header>
    <h2>{title}</h2>
    <button class="icon" type="button" aria-label={t('Закрыть', 'Close')} onclick={() => modal.close()}
      ><X /></button
    >
  </header>
  <p>{entry.summary}</p>
  <p>{entry.effect}</p>
  {#if details}<p>{details}</p>{/if}
  {#if current}<div class="detail">{t('Значение', 'Value')} <strong>{current}</strong></div>{/if}
  {#if bounds}<div class="detail">{t('Диапазон', 'Range')}<strong>{bounds}</strong></div>{/if}
  {#if step}<div class="detail">{t('Шаг', 'Step')}<strong>{step}</strong></div>{/if}
  {#if source}<div class="detail">{t('Источник', 'Source')}<strong>{source}</strong></div>{/if}
  <div class="detail">{t('Применение', 'Takes effect')} <strong>{entry.when}</strong></div>
</dialog>

<style>
  button.icon.help {
    width: 32px;
    height: 32px;
    min-height: 32px;
    color: var(--text-3);
  }
  .tip {
    position: fixed;
    margin: 0;
    inset: auto;
    max-height: calc(100vh - 20px);
    overflow: hidden;
    overflow-wrap: anywhere;
    z-index: 20;
    width: min(330px, 90vw);
    padding: 12px;
    border: 1px solid var(--border-3);
    border-radius: 8px;
    background: var(--surface-4);
    color: var(--text-2);
    white-space: normal;
    line-height: 1.55;
    pointer-events: none;
    font-size: 0.9286rem;
  }
  .tip strong {
    display: block;
    color: var(--accent-text);
  }
  p {
    line-height: 1.6;
  }
  .detail {
    padding: 10px 0;
    border-top: 1px solid var(--border-1);
    display: flex;
    justify-content: space-between;
    gap: 12px;
    overflow-wrap: anywhere;
  }
</style>
