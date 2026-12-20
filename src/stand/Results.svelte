<script lang="ts">
  import { Bookmark, Check, Link2, Pin, SlidersHorizontal, RotateCw, LoaderCircle } from 'lucide-svelte'
  import type { Comparison, Model, StandRun, StandUsage } from '../contract'
  import { engineName, modeName, modelName, memory } from '../backend'
  import type { T } from '../help'
  import Answer from '../Answer.svelte'
  import TokenStats from '../TokenStats.svelte'
  import { defaultRoundLimit, describe, pending, statusLabel, variants, type Variant } from './stand'

  let { comparison, t, catalog, busy, onedit, onsave, onselect, phase }: {
    comparison: Comparison
    t: T
    catalog: Model[]
    busy: boolean
    onedit: (onlyB: boolean) => void
    onsave: (run: StandRun) => void
    onselect: (run: StandRun) => void
    phase: string
  } = $props()

  let synced = $state(false)
  let pick = $state('')
  const a = $derived(comparison.runs.filter(r => r.variant === 'A').at(-1))
  const attempts = $derived(comparison.runs.filter(r => r.variant === 'B'))
  const b = $derived(busy ? attempts.at(-1) : attempts.find(r => r.run_id === pick) ?? attempts.at(-1))
  const panes: Partial<Record<Variant, HTMLDivElement>> = {}
  function sync(from: Variant) {
    const source = panes[from]
    const other = panes[from === 'A' ? 'B' : 'A']
    if (synced && source && other && Math.abs(other.scrollTop - source.scrollTop) > 1)
      other.scrollTop = source.scrollTop
  }

  const actionLabels = $derived<Record<string,string>>({
    ok: t('Успех','Success'), error: t('Ошибка','Error'), denied: t('Отказ','Denied'),
    skipped: t('Пропуск','Skipped'), pending: t('Ожидание','Pending'),
    cancelled: t('Отменено','Cancelled'), interrupted: t('Прервано','Interrupted'),
  })
  const fmt = $derived(new Intl.NumberFormat(t('ru','en'), {maximumFractionDigits: 2}))
  function seconds(n?: number) {
    return n == null ? '—' : fmt.format(n / 1000) + t(' с', ' s')
  }
  type Metric = [keyof StandUsage, string, (n?: number) => string]
  const stats: Metric[] = $derived([
    ['predicted_per_second', t('Генерация', 'Generation'), n => n == null ? '—' : fmt.format(n) + t(' ток/с', ' tok/s')],
    ['ttft_ms', t('До 1-го токена', 'First token'), seconds],
    ['total_ms', t('Вся задача', 'End to end'), seconds],
    ['peak_rss_mib', t('Пик RAM', 'Peak RAM'), n => memory(n,t)],
  ])
  const bar = (value: number | undefined, max: number | undefined) =>
    value == null || !max ? 0 : (100 * value) / Math.max(value, max)
</script>

<div class="row switches">
  <button onclick={() => (synced = !synced)} aria-pressed={synced}><Link2 />{t('Синхронная прокрутка', 'Sync scrolling')}</button>
  <button disabled={busy} onclick={() => onedit(false)}><RotateCw />{t('Повторить A и B', 'Repeat A and B')}</button>
</div>
<details class="panel prompt">
  <summary>{t('Запрос', 'Prompt')} · {comparison.job.prompt.slice(0,120)}{comparison.job.prompt.length > 120 ? '…' : ''}</summary>
  <p>{comparison.job.prompt}</p>
  {#each comparison.job.files as file}<details><summary>{file.name} · SHA-256 {file.sha256}</summary><p>{file.text}</p></details>{/each}
</details>
<div class="pair">
  {#each variants as variant}
    {@const run = variant === 'A' ? a : b}
    {@const other = variant === 'A' ? b : a}
    {#if run}
      {@const p = run.profile}
      {@const u = run.usage}
      {@const chosen = comparison.selected_run_id === run.run_id}
      <article class="panel" class:secondary={variant === 'B'} data-variant={variant}>
        <header class="row">
          <strong class="badge">{variant}</strong>
          <div class="grow">
            <h3>{modelName(catalog.find(m => m.id === p.preset), p.preset)}</h3>
            <div class="sub">{p.execution === 'agent' ? 'Agent' : p.execution === 'skills' ? 'Skills' : 'Model'} · {engineName(p.engine,t)} · {modeName(p.mode ?? 'cpu',t)} · {u?.n_ctx ?? p.context ?? '—'}</div>
          </div>
          {#if variant === 'A'}
            <span class="sub row"><Pin />{t('Эталон', 'Baseline')}</span>
          {:else}
            <button disabled={busy || a?.status !== 'completed'} onclick={() => { pick = ''; onedit(true) }}>
              <SlidersHorizontal />{t('Изменить B', 'Edit B')}
            </button>
          {/if}
        </header>
        {#if variant === 'B' && attempts.length > 1}
          <select aria-label={t('Попытка B','Attempt B')} disabled={busy} value={run.run_id} onchange={(e) => (pick = e.currentTarget.value)}>
            {#each attempts as attempt, i}
              <option value={attempt.run_id}>{t('Попытка','Attempt')} {i + 1} · {statusLabel(attempt.status,t)}{attempt.run_id === comparison.selected_run_id ? ' ✓' : ''}</option>
            {/each}
          </select>
        {/if}
        <div class="body" bind:this={panes[variant]} onscroll={() => sync(variant)}>
          {#if run.status !== 'completed'}
            <div class="row sub" role="status">
              {#if run.status === 'running'}<LoaderCircle class="spin" />{/if}
              {run.status === 'running' && phase === 'loading' ? t('Загрузка модели','Loading model') : statusLabel(run.status,t)}
            </div>
          {/if}
          {#if run.error && run.status === 'failed'}<p class="error">{describe(run.error,t)}</p>{/if}
          {#if run.reasoning}<details open={pending(run) && !run.text}><summary>{t('Рассуждения', 'Reasoning')}</summary><p>{run.reasoning}</p></details>{/if}
          {#if run.text}
            {#if pending(run)}<p>{run.text}</p>{:else}<Answer text={run.text} {t} />{/if}
          {/if}
        </div>
        {#if p.execution === 'agent'}
          <details class="meta actions" open={pending(run)}>
            <summary>{t('Раунд','Round')} {u?.round ?? u?.calls?.length ?? 0}/{p.round_limit ?? defaultRoundLimit} · {t('Вызовы', 'Calls')} · {u?.tool_calls ?? 0} / {t('Успешно', 'Successful')} · {u?.tool_ok ?? 0} / {t('Ошибки', 'Errors')} · {u?.tool_errors ?? 0} / {t('Отказы', 'Denied')} · {u?.tool_denied ?? 0}</summary>
            {#each u?.actions ?? [] as action}
              <div class="row"><code>{action.name}</code><span>{actionLabels[action.status] ?? action.status}</span></div>
            {:else}
              <p>{t('Вызовов пока нет', 'No calls yet')}</p>
            {/each}
            <div class="sub">{t('Ожидание пользователя', 'Waiting for user')} · {seconds(u?.wait_ms)}</div>
          </details>
        {/if}
        <div class="stats">
          {#each stats as [key,label,format]}
            {@const n = u?.[key] as number | undefined}
            <div>
              <span>{label}</span>
              <strong>{format(n)}</strong>
              <div class="bar"><i style:width={bar(n,other?.usage?.[key] as number | undefined) + '%'}></i></div>
            </div>
          {/each}
        </div>
        <div class="meta">
          <details>
            <summary>{t('Метрики и параметры', 'Metrics and settings')}</summary>
            {#if u}
              <TokenStats {t} usage={u} />
              <div class="sub">
                {t('Загрузка', 'Load')} {seconds(u.load_ms)}
                {u.reused ? t(' · Уже загружена',' · Reused') : ''}
                · {t('До текста', 'First text')} {seconds(u.first_text_ms)}
                · {t('Пик VRAM', 'Peak VRAM')} {memory(u.peak_vram_mib,t)}
                · RAM cgroup {memory(u.peak_charged_mib,t)}
              </div>
            {/if}
            {#if p.skill_aliases?.length}<p>{t('Скиллы','Skills')} · {p.skill_aliases.join(', ')}</p>{/if}
            <pre>{JSON.stringify(p, null, 2)}</pre>
          </details>
        </div>
        <footer class="row">
          <button class="plain" disabled={busy} onclick={() => onsave(run)}><Bookmark />{t('Сохранить профиль','Save profile')}</button>
          <button class="select" aria-pressed={chosen} disabled={busy || run.status !== 'completed'} onclick={() => onselect(run)}>
            {#if chosen}<Check />{/if}{chosen ? t('Выбран','Selected') : t('Выбрать','Choose')} {variant}
          </button>
        </footer>
      </article>
    {/if}
  {/each}
</div>
{#if a && b && a.profile.preset !== b.profile.preset}
  <p class="sub">{t('У моделей могут отличаться токенизаторы. Сравните время всей задачи с учётом загрузки.', 'Tokenizers may differ. Compare end-to-end times including load.')}</p>
{/if}

<style>
  article { display: flex; flex-direction: column; min-width: 0; }
  .switches, footer, header { flex-wrap: wrap; }
  .switches { justify-content: flex-end; }
  header, .meta, footer, .prompt, .body { padding: 12px 16px; }
  header { border-bottom: 1px solid var(--border-2); }
  header .grow { min-width: min(12rem, 75%); }
  h3 { margin: 0; }
  .prompt { margin: 12px 0; }
  p, pre { margin: 10px 0; white-space: pre-wrap; overflow-wrap: anywhere; }
  .body { min-height: 9rem; flex: 1 1 auto; max-height: 55vh; overflow: auto; line-height: 1.65; }
  .stats, .meta, footer { border-top: 1px solid var(--border-2); }
  .stats { display: grid; grid-template-columns: repeat(auto-fit,minmax(min(7rem,100%),1fr)); gap: 12px; padding: 14px 16px; }
  .stats span { font-size: .85rem; color: var(--text-3); }
  .stats strong { display: block; font-size: 1.08rem; margin: 3px 0 7px; }
  .stats > div:first-child strong { color: var(--tone); }
  .bar { background: var(--border-2); }
  .bar, i { height: 4px; display: block; border-radius: 2px; }
  i { background: var(--tone); }
  .meta { font-size: .9286rem; color: var(--text-3); }
  .meta .sub { margin: 10px 0; }
  footer { justify-content: space-between; }
  button[aria-pressed='true'], .select { color: var(--tone); background: var(--tint); }
  .select[aria-pressed='true'] { border-color: var(--tone); }
</style>
