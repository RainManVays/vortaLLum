<script lang="ts">
  import { ChartNoAxesColumn, ChevronDown } from 'lucide-svelte'
  import type { Usage, Sample } from './contract'
  import type { T } from './help'
  let { t, usage, live = false }: { t: T; usage: Usage; live?: boolean } = $props()
  let expanded = $state(false)
  let calls = $derived(usage.calls?.length ? usage.calls : [usage])
  let many = $derived(calls.length > 1)
  let current = $derived(calls[calls.length - 1])
  let summary = $derived(live ? current : usage)
  let unit = $derived(t('ток/с', 'tok/s'))
  let mib = $derived(t('МиБ', 'MiB'))
  let ms = $derived(t('мс', 'ms'))
  let fmt = $derived(new Intl.NumberFormat(t('ru', 'en'), { maximumFractionDigits: 2 }))
  function num(v?: number | null) {
    return v != null && Number.isFinite(v) ? fmt.format(v) : '—'
  }
  function speed(v?: number | null) {
    return v != null && v > 0 ? num(v) + ' ' + unit : '—'
  }
  function duration(v?: number | null) {
    return v == null ? '—' : v >= 1000 ? num(v / 1000) + ' ' + t('с', 's') : num(v) + ' ' + ms
  }
  function combined(s: Sample) {
    return s.prompt_ms == null || s.predicted_ms == null ? undefined : s.prompt_ms + s.predicted_ms
  }
</script>

<details class="token-stats" bind:open={expanded}>
  <summary title={t('Подробная статистика токенов', 'Detailed token statistics')}>
    <ChartNoAxesColumn />
    {#if many}<b>{live ? t('Вызов', 'Call') : t('Вызовов', 'Calls')} {calls.length}</b>{/if}
    <span>{t('Вход', 'Input')} <strong>{num(summary.prompt_tokens)}</strong></span>
    {#if summary.cache_n != null}<span>{t('Кэш', 'Cached')} <strong>{num(summary.cache_n)}</strong></span
      >{/if}
    <span
      >{t('Обработка', 'Prefill')} <strong>{num(summary.prompt_n ?? summary.processed)}</strong>
      {#if summary.prompt_per_second != null}
        · <strong>{speed(summary.prompt_per_second)}</strong>{/if}
    </span>
    <span
      >{t('Генерация', 'Generation')} <strong>{num(summary.completion_tokens)}</strong>
      {#if summary.predicted_per_second != null}
        · <strong>{speed(summary.predicted_per_second)}</strong>{/if}
    </span>
    {#if current.budget?.omitted}<b
        >{t('Вне окна', 'Outside window')} · {current.budget.omitted} {t('ход.', 'turns')}</b
      >{/if}
    <ChevronDown />
  </summary>
  {#if expanded}
    <div class="body">
      {#if many}
        <div class="meta">
          <b>{t('Суммарно за ход', 'Turn totals')}</b>
          <span>{t('Вход', 'Input')} {num(usage.prompt_tokens)}</span>
          <span>{t('Выход', 'Output')} {num(usage.completion_tokens)}</span>
          <span>{t('Время модели', 'Model time')} {duration(combined(usage))}</span>
        </div>
      {/if}
      {#each calls as s, i}
        <div class="meta">
          {#if many}<b>{t('Вызов', 'Call')} {i + 1}</b>{/if}
          <span>{t('Вход', 'Input')} <strong>{num(s.prompt_tokens)}</strong></span>
          <span>{t('Из кэша', 'From cache')} <strong>{num(s.cache_n)}</strong></span>
          <span>{t('До первого токена', 'First token')} <strong>{duration(s.ttft_ms)}</strong></span>
          <span>{t('Всего токенов', 'Total tokens')} <strong>{num(s.total_tokens)}</strong></span>
        </div>
        {#if s.bmoe}
          {@const b = s.bmoe}
          <div class="meta experts">
            <b>{t('Эксперты BigMoeOnEdge', 'BigMoeOnEdge experts')}</b>
            {#if b.prefill_read_mib != null}<span
                >{t('Прочитано на входе', 'Prefill reads')}
                <strong>{num(b.prefill_read_mib)} {mib}</strong></span
              >{/if}
            {#if b.read_mib != null}<span
                >{t('Прочитано при генерации', 'Generation reads')}
                <strong>{num(b.read_mib)} {mib}</strong></span
              >{/if}
            {#if b.cache_hit_pct != null}<span
                >{t('Попадания в кэш экспертов', 'Expert cache hit rate')}
                <strong>{num(b.cache_hit_pct)} %</strong></span
              >{/if}
            {#if b.cache_resident_mib != null}<span
                >{t('Занято в кэше', 'Cache used')} <strong>{num(b.cache_resident_mib)} {mib}</strong></span
              >{/if}
            {#if b.cache_budget_mib != null}<span
                >{t('Бюджет кэша', 'Cache budget')} <strong>{num(b.cache_budget_mib)} {mib}</strong></span
              >{/if}
            {#if b.cache_evictions != null}<span
                >{t('Вытеснения', 'Evictions')} <strong>{num(b.cache_evictions)}</strong></span
              >{/if}
            {#if b.cache_rereads != null}<span
                >{t('Повторные чтения', 'Rereads')} <strong>{num(b.cache_rereads)}</strong></span
              >{/if}
            {#if b.flash_wait_s_tok != null}<span
                >{t('Ожидание чтения', 'Read wait')}
                <strong>{num(b.flash_wait_s_tok * 1000)} {t('мс/токен', 'ms/token')}</strong></span
              >{/if}
          </div>
        {/if}
        {#if s.budget}
          {@const b = s.budget}
          <div class="meta">
            <span
              >{t('Вход', 'Input')}
              <strong>{b.estimated ? "≈ " : ""}{num(b.input)} / {num(b.window)} · {num((100 * b.input) / b.window)}%</strong></span
            >
            <span>{t('Резерв ответа', 'Response reserve')} <strong>{num(b.reserve)}</strong></span>
            <span
              >{t('Свободно сверх резерва', 'Free beyond reserve')} <strong>{num(b.remaining)}</strong></span
            >
            {#if b.omitted}<span
                >{t(
                  'Старые ходы вне окна сохранены в истории',
                  'Older turns kept in history outside the window',
                )} · {b.omitted}</span
              >{/if}
          </div>
        {/if}
        <div class="scroll">
          <table>
            <thead
              ><tr
                ><th>{t('Этап', 'Phase')}</th><th>{t('Токены', 'Tokens')}</th><th>{t('Время', 'Time')}</th><th
                  >{t('мс/токен', 'ms/token')}</th
                ><th>{t('Скорость', 'Speed')}</th></tr
              ></thead
            >
            <tbody>
              <tr
                ><th>{t('Обработка входа', 'Prompt evaluation')}</th><td>{num(s.prompt_n ?? s.processed)}</td
                ><td>{duration(s.prompt_ms)}</td><td>{num(s.prompt_per_token_ms)}</td><td
                  >{speed(s.prompt_per_second)}</td
                ></tr
              >
              <tr
                ><th>{t('Генерация', 'Generation')}</th><td>{num(s.completion_tokens)}</td><td
                  >{duration(s.predicted_ms)}</td
                ><td>{num(s.predicted_per_token_ms)}</td><td>{speed(s.predicted_per_second)}</td></tr
              >
            </tbody>
          </table>
        </div>
      {/each}
      <p>
        {t(
          'Вход включает историю, инструкции и данные инструментов. Кэш учитывается во входе. Скорость обработки относится к новым токенам.',
          'Input includes history, instructions and tool data. Cached tokens count toward input. Prefill speed covers newly processed tokens.',
        )}
        {#if many}{t(
            'Средние скорости взвешены по времени каждого этапа.',
            'Rates are weighted by time spent in each phase.',
          )}{/if}
      </p>
    </div>
  {/if}
</details>

<style>
  .token-stats {
    margin: 8px 0 16px;
    font-size: 0.8571rem;
    color: var(--text-3);
    font-variant-numeric: tabular-nums;
  }
  summary,
  .meta {
    display: flex;
    align-items: center;
    gap: 6px 16px;
    flex-wrap: wrap;
  }
  summary {
    padding: 5px 0;
    list-style: none;
    width: fit-content;
    max-width: 100%;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  summary:hover,
  summary :global(svg:first-child),
  b {
    color: var(--accent-text);
  }
  summary :global(svg) {
    width: 15px;
    height: 15px;
  }
  details[open] summary :global(svg:last-child) {
    transform: rotate(180deg);
  }
  strong {
    color: var(--text-2);
    font-weight: 600;
  }
  .body {
    border-top: 1px solid var(--border-2);
    margin-top: 5px;
    padding: 2px 0 6px;
  }
  .meta {
    padding: 10px 0;
  }
  .scroll {
    overflow: auto;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    white-space: nowrap;
    color: var(--text-2);
  }
  td,
  th {
    padding: 6px 10px;
    text-align: right;
    font-weight: 450;
    border-bottom: 1px solid var(--border-1);
  }
  th:first-child {
    text-align: left;
  }
  thead {
    background: var(--surface-2);
    color: var(--text-3);
  }
  td:last-child {
    font-weight: 600;
    color: var(--accent-text);
  }
  p {
    margin: 9px 0 0;
    line-height: 1.55;
  }
</style>
