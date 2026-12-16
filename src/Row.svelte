<script lang="ts">
  import type { Snippet } from 'svelte'
  import Help from './Help.svelte'
  import { info, type T, type Field } from './help'

  let {
    t,
    field,
    children,
    value,
    details,
    wide = false,
    description = false,
  }: {
    t: T
    field: Field
    children: Snippet
    value?: unknown
    details?: string
    wide?: boolean
    description?: boolean
  } = $props()
  let entry = $derived(info(t, field))
  let id = $props.id()
  let group: HTMLDivElement
  $effect(() => {
    const name = entry.label
    group
      .querySelectorAll('.segment button, .quick button')
      .forEach((el) => el.setAttribute('aria-describedby', id))
    group.querySelectorAll('input, textarea, select').forEach((el) => {
      el.setAttribute('aria-describedby', id)
      el.setAttribute('aria-label', name)
    })
  })
</script>

<div class="field" class:wide bind:this={group} role="group" aria-label={entry.label}>
  <div class="label row">
    <span>{entry.label}</span>
    <Help {t} {field} current={String(value ?? t('Авто', 'Auto'))} {details} />
  </div>
  <div class="control">{@render children()}</div>
  <span {id} class="sub" class:sr-only={!description}
    >{entry.summary}
    {#if !description}{entry.effect}
    {/if}{details ?? ''}</span
  >
</div>

<style>
  .field {
    display: grid;
    grid-template-columns: minmax(155px, 32%) 1fr;
    gap: 6px 12px;
    align-items: center;
    padding: 11px 0;
    border-bottom: 1px solid var(--border-1);
  }
  .label {
    gap: 3px;
    justify-content: space-between;
    font-size: 0.9286rem;
    font-weight: 530;
    color: var(--text-2);
  }
  .control {
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 7px;
    flex-wrap: wrap;
  }
  .control :global(input[type='number']) {
    width: 112px;
    font-variant-numeric: tabular-nums;
  }
  .wide {
    grid-template-columns: 1fr;
  }
  .wide .label {
    justify-content: flex-start;
  }
  .field:last-child {
    border-bottom: none;
  }
  .sub {
    grid-column: 1/-1;
  }
  .sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    padding: 0;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  @media (max-width: 820px) {
    .field {
      grid-template-columns: 1fr;
    }
    .label {
      justify-content: flex-start;
    }
  }
</style>
