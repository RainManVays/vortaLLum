<script lang="ts">
  import type { ToolDiagnostics, ToolSnapshot } from './contract'
  import type { T } from './help'
  import { permission, reasons, statusLabel } from './toolInfo.svelte'
  let {
    t,
    report,
    calls,
    live = false,
  }: {
    t: T
    report: ToolDiagnostics<ToolSnapshot>
    calls?: { name: string; status: string }[]
    live?: boolean
  } = $props()
  let expanded = $state(false)
  let available = $derived(report.tools.filter((row) => row.available))
  let excluded = $derived(report.tools.filter((row) => !row.available))
  let count = $derived(available.length + ' / ' + report.tools.length)
  let summary = $derived.by(() => {
    if (report.demo) return t('Деморежим', 'Demo') + ' · ' + count
    if (!report.sent)
      return live
        ? t('Подготовка запроса', 'Preparing request')
        : t('Запрос до модели не дошёл', 'Request did not reach the model')
    if (!report.agent) return t('Режим чата · без инструментов', 'Chat mode · no tools')
    if (!available.length) return t('Инструменты не переданы', 'No tools sent')
    return t('Передано инструментов', 'Tools sent') + ' · ' + count
  })
</script>

{#snippet listing()}
  {#each [available, excluded] as rows, index}
    {#if rows.length}
      <h3 class:good={index === 0}>
        {#if index === 0}
          {calls && report.sent ? t('В запросе', 'In the request') : t('Доступны', 'Available')}
        {:else}
          {calls && report.sent
            ? t('Вне запроса', 'Excluded from the request')
            : t('Недоступны', 'Unavailable')}
        {/if}
        · {rows.length}
      </h3>
      {#each rows as row}
        {@const used = calls?.filter((call) => call.name === row.name)}
        <div class="line">
          <code>{row.name}</code>
          <span>
            {#if used?.length}{used.map((call) => statusLabel(t, call.status)).join(' · ')}
            {:else if !row.available}{reasons(t, row)}
            {:else if calls && report.sent}{live
                ? t('Вызова пока нет', 'No call yet')
                : t('Модель не вызвала', 'Not called by model')}
            {:else}{permission(t, row)}{/if}
          </span>
        </div>
      {/each}
    {/if}
  {/each}
{/snippet}

{#if calls}
  <details class="turn-tools sub" bind:open={expanded}>
    <summary
      >{summary}
      {#if calls.length}
        · {t('Вызовов', 'Calls')} {calls.length}
      {:else if live && report.agent}
        · {t('Вызовов пока нет', 'No calls yet')}
      {:else if report.sent && available.length}
        · {t('Модель не вызвала инструменты', 'Model called no tools')}{/if}
    </summary>
    {#if report.demo}<p>
        {t('Демо работает локально без отправки в модель.', 'Demo runs locally without a model request.')}
      </p>{/if}
    {#if expanded}{@render listing()}{/if}
  </details>
{:else}
  {@render listing()}
{/if}

<style>
  .turn-tools {
    margin: -8px 0 15px;
    overflow-wrap: anywhere;
  }
  .turn-tools[open] {
    background: var(--surface-1);
    border: 1px solid var(--border-1);
    border-radius: 8px;
    padding: 8px 14px;
  }
  .turn-tools summary {
    padding-block: 3px;
  }
  summary:hover,
  .good {
    color: var(--accent-text);
  }
  .line {
    display: grid;
    grid-template-columns: minmax(0, 40%) minmax(0, 1fr);
    gap: 10px;
    padding-block: 7px;
    overflow-wrap: anywhere;
    border-bottom: 1px solid var(--border-1);
  }
  .line span {
    color: var(--text-3);
  }
  h3 {
    margin: 14px 0 4px;
    font-size: 1rem;
  }
  code {
    color: var(--text-2);
  }
</style>
