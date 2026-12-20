<script module lang="ts">
  import type { StandJob } from '../contract'
  // Only keep the unsent form in this window. Completed results live in the stand database.
  let draft: { job: StandJob; top: number } | undefined
</script>

<script lang="ts">
  import { onMount, tick, untrack } from 'svelte'
  import { listen } from '@tauri-apps/api/event'
  import {
    GitCompareArrows, History, Paperclip, Play, Square, Copy, Bookmark, Trash2,
    SlidersHorizontal, Rows2, LoaderCircle, X, Plus, ChevronRight,
  } from 'lucide-svelte'
  import { api, engineName, modelName } from '../backend'
  import { copy } from '../markdown'
  import type { T } from '../help'
  import type { StandResources, Comparison, ComparisonSummary, Model, StandEvent, StandPreview, StandRun, StandProfile } from '../contract'
  import { consume, defaults, describe, pending, statusLabel, type NamedProfile } from './stand'
  import ProfileCard from './ProfileCard.svelte'
  import Results from './Results.svelte'

  let { t, catalog }: { t: T; catalog: Model[] } = $props()
  let viewport: HTMLDivElement
  let files = $state<HTMLInputElement>(null!)
  let dialog: HTMLDialogElement
  let tab = $state<'form' | 'results' | 'history' | 'profiles'>('form')
  let comparison = $state<Comparison>()
  let history = $state<ComparisonSummary[]>([])
  let library = $state<NamedProfile[]>([])
  let preview = $state<StandPreview>()
  let resources = $state<StandResources>()
  let response = $state('')
  let submitting = $state(false)
  const waiting = $derived(comparison?.runs.find(r => r.decision && pending(r)))
  async function respond(value: Record<string, unknown>) {
    const run = waiting
    if (!request || submitting || !run?.decision) return
    const id = run.decision.call_id
    submitting = true
    try {
      await api('respond_comparison', {
        comparison_id: comparison?.comparison_id, request_id: request, run_id: run.run_id, call_id: id, ...value,
      })
      if (run.decision?.call_id === id) delete run.decision
      response = ''
    } catch (e) { report(e) } finally { submitting = false }
  }
  let error = $state('')
  let issue = $state('')
  let notice = $state('')
  let phase = $state('')
  let ready = $state(false)
  let request = $state('')
  let working = $state(false)
  let stopping = $state(false)
  let onlyB = $state(false)
  let disposed = false
  let starting = false
  let early: StandEvent[] = []
  const seen = new Map<string, number>()
  const busy = $derived(working || !!request)
  const models = $derived(catalog.filter(m => m.available).sort((a,b) => a.bytes - b.bytes))
  function empty(): StandJob {
    return { prompt: '', files: [], A: defaults(models[0]), B: defaults(models[1] ?? models[0]) }
  }
  let job = $state<StandJob>(draft?.job ?? untrack(empty))

  const extended = $derived([job.A,job.B].some(p => p.execution && p.execution !== 'model'))
  $effect(() => {
    if (extended && !resources) {
      void api<StandResources>('comparison_resources').then(data => resources = data).catch(report)
    }
  })
  function report(e: unknown) {
    error = describe(e,t)
    notice = ''
  }
  async function perform(fn: () => Promise<void>) {
    if (busy) return
    error = notice = ''
    working = true
    try { await fn() } catch (e) { report(e) } finally { working = false }
  }
  async function refreshHistory() {
    history = await api<ComparisonSummary[]>('list_comparisons')
  }
  async function refreshLibrary() {
    library = await api<NamedProfile[]>('list_comparison_profiles')
  }
  async function restore(id: string) {
    const saved = await api<Comparison>('read_comparison', { comparison_id: id })
    if (disposed) return
    // A retry can only refer to the comparison from which A was pinned.
    if (comparison?.comparison_id !== id) onlyB = false
    comparison = saved
    tab = 'results'
    viewport.scrollTop = 0
  }
  function show(next: typeof tab) {
    if (busy) return
    error = notice = ''
    tab = next
    viewport.scrollTop = 0
    if (next === 'history') void perform(refreshHistory)
    if (next === 'profiles') void perform(refreshLibrary)
  }
  function edit(retry: boolean) {
    if (!comparison) return
    job = $state.snapshot(comparison.job)
    const b = comparison.runs.filter(r => r.variant === 'B').at(-1)
    if (b) job.B = $state.snapshot(b.profile)
    onlyB = retry
    show('form')
  }

  // A debounced preview resolves all effective parameters, including model defaults.
  let revision = $state(0)
  $effect(() => {
    void revision
    issue = ''
    preview = undefined
    if (tab !== 'form' || !job.prompt.trim() || !job.A.preset || !job.B.preset) return
    const input = $state.snapshot(job)
    let stale = false
    const timer = setTimeout(async () => {
      try {
        const result = await api<StandPreview>('preview_comparison', { job: input })
        if (!stale) preview = result
      } catch (e) {
        if (!stale) issue = describe(e,t)
      }
    }, 250)
    return () => { stale = true; clearTimeout(timer) }
  })
  const diffLabels: Record<string,string> = $derived({
    execution: t('Режим сравнения','Comparison mode'), skill_aliases: t('Скиллы','Skills'),
    round_limit: t('Лимит раундов','Round limit'),
    tool_names: t('Инструменты','Tools'), preset: t('Модель','Model'), engine: t('Движок','Engine'), context: t('Контекст','Context'),
    mode: t('Режим','Mode'), template_id: t('Источник шаблона','Template source'), weights_id: t('Веса','Weights'),
    device_id: t('Устройство','Device'), build_id: t('Сборка','Build'), system: t('Инструкция','Instruction'),
    thinking: t('Размышление','Thinking'), temperature: t('Температура','Temperature'),
    ram_limit_mib: t('Лимит RAM','RAM limit'), vram_target_mib: t('Бюджет VRAM','VRAM budget'),
    max_tokens: t('Токены ответа','Output tokens'),
  })
  function difference(profile: StandProfile, key: string) {
    const value = profile[key as keyof StandProfile]
    if (typeof value === 'boolean') return value ? t('Вкл.', 'On') : t('Выкл.', 'Off')
    if (key === 'execution') return profile.execution ?? 'model'
    if (Array.isArray(value)) return value.join(', ') || '—'
    if (key === 'engine') return engineName(profile.engine,t)
    return value == null || value === '' ? '—' : String(value)
  }

  async function stop() {
    if (!request || stopping) return
    stopping = true
    try {
      await api('cancel_comparison', {
        request_id: request, comparison_id: starting ? undefined : comparison?.comparison_id,
      })
    } catch (e) { stopping = false; report(e) }
  }
  function receive(event: StandEvent) {
    if (disposed || !request) return
    if (starting) {
      early.push(event)
      return
    }
    if (!comparison) return
    const next = consume(comparison,event,seen)
    if (event.kind === 'decision' && waiting) {
      response = ''
      void tick().then(() => viewport?.querySelector('.decision')?.scrollIntoView({ block: 'nearest' }))
    }
    if (next) phase = next
    if (!comparison.runs.some(pending)) void settle()
  }
  async function settle() {
    if (!request || !comparison) return
    request = ''
    stopping = false
    // Reconcile late or missed fragments with the final persisted results.
    const id = comparison.comparison_id
    await perform(async () => {
      comparison = await api<Comparison>('read_comparison', { comparison_id: id })
      await refreshHistory()
    })
  }
  async function start() {
    if (busy || !preview || !ready || !job.prompt.trim()) return
    const request_id =
      crypto.randomUUID?.() ??
      Array.from(crypto.getRandomValues(new Uint8Array(16)), b => b.toString(16).padStart(2, '0')).join('')
    request = request_id
    error = notice = phase = ''
    starting = true
    stopping = false
    seen.clear()
    early = []
    try {
      const pair = await api<Comparison>('start_comparison', {
        request_id, plan_hash: preview.plan_hash, job: preview.job,
        ...(onlyB ? { only_b: true, comparison_id: comparison?.comparison_id } : {}),
      })
      if (disposed) return
      comparison = pair
      tab = 'results'
      viewport.scrollTop = 0
      onlyB = false
      starting = false
      for (const e of early) receive(e)
      if (!pair.runs.some(pending)) void settle()
    } catch (e) {
      request = ''
      stopping = false
      report(e)
      revision++
    } finally { starting = false; early = [] }
  }
  onMount(() => {
    let unlisten: (() => void) | undefined
    viewport.scrollTop = draft?.top ?? 0
    listen<StandEvent>('stand', ({ payload }) => receive(payload))
      .then(stopListening => {
        if (disposed) return stopListening()
        unlisten = stopListening
        ready = true
        void perform(async () => { await Promise.all([refreshHistory(),refreshLibrary()]) })
      }).catch(report)
    return () => {
      disposed = true
      unlisten?.()
      void stop()
      draft = { job: $state.snapshot(job), top: tab === 'form' ? viewport?.scrollTop ?? 0 : 0 }
    }
  })
  async function attach() {
    const picked = [...(files.files ?? [])]
    files.value = ''
    await perform(async () => {
      const bytes = new Blob([job.prompt, ...job.files.map(f => f.text), ...picked]).size
      if (bytes > 1048576 || job.files.length + picked.length > 8)
        throw t('До 8 файлов и 1 МиБ вместе с запросом.', 'Up to 8 files and 1 MiB including the prompt.')
      const added = []
      for (const f of picked) {
        let text
        try { text = new TextDecoder('utf-8', { fatal: true }).decode(await f.arrayBuffer()) } catch { text = null }
        if (text == null || text.includes('\0')) throw t('Требуется текст UTF-8','UTF-8 text required') + ' · ' + f.name
        added.push({ name: f.name, text })
      }
      job.files.push(...added)
    })
  }
  async function choose(run: StandRun) {
    if (!comparison) return
    const pair = comparison
    await perform(async () => {
      await api('select_comparison_result', { comparison_id: pair.comparison_id, run_id: run.run_id })
      pair.selected_run_id = run.run_id
    })
  }
  type Action = { kind: 'save'; profile: StandProfile } | { kind: 'remove'; name: string } |
    { kind: 'delete'; id: string } | { kind: 'copy' }
  let action = $state<Action>()
  let name = $state('')
  const duplicate = $derived(library.some(p => p.name === name.trim()))
  const nameTaken = $derived(t('Это название занято. Выберите другое.', 'That name is taken. Choose another.'))
  async function ask(next: Action) {
    action = next
    name = ''
    await tick()
    dialog.showModal()
  }
  async function confirmAction() {
    const target = action
    if (target?.kind === 'save' && (!name.trim() || duplicate)) return
    dialog.close()
    await perform(async () => {
      if (target?.kind === 'save') {
        await refreshLibrary()
        if (duplicate) throw nameTaken
        await api('save_comparison_profile', { name: name.trim(), profile: target.profile })
        await refreshLibrary()
        notice = t('Профиль сохранён', 'Profile saved')
      } else if (target?.kind === 'remove') {
        await api('delete_comparison_profile', { name: target.name })
        await refreshLibrary()
      } else if (target?.kind === 'delete') {
        await api('delete_comparison', { comparison_id: target.id })
        if (comparison?.comparison_id === target.id) {
          comparison = undefined
          onlyB = false
          job = empty()
        }
        await refreshHistory()
      } else if (target?.kind === 'copy') {
        if (!await copy(JSON.stringify(comparison,null,2))) throw t('Ошибка копирования','Copy failed')
        notice = t('JSON скопирован','JSON copied')
      }
    })
  }
</script>

<svelte:window onpagehide={stop} onkeydown={e => {
  if (request && (e.key === 'F5' || ((e.ctrlKey || e.metaKey) && e.code === 'KeyR'))) e.preventDefault()
}} />
<div class="stand" bind:this={viewport}>
  <header class="row">
    <h2 class="row"><GitCompareArrows />{t('Стенд моделей','Model bench')}</h2>
    <div class="row tabs">
      <button disabled={busy} aria-pressed={tab === 'form'} onclick={() => show('form')}><SlidersHorizontal />{t('Запрос','Prompt')}</button>
      {#if comparison}
        <button disabled={busy} aria-pressed={tab === 'results'} onclick={() => show('results')}><Rows2 />{t('Результаты','Results')}</button>
      {/if}
      <button disabled={busy} aria-pressed={tab === 'profiles'} onclick={() => show('profiles')}><Bookmark />{t('Профили','Profiles')}</button>
      <button disabled={busy} aria-pressed={tab === 'history'} onclick={() => show('history')}><History />{t('История','History')} · {history.length}</button>
    </div>
    {#if request}
      <button class="danger" onclick={stop} disabled={stopping}><Square />{t('Остановить','Stop')}</button>
    {:else if working}<LoaderCircle class="spin" />{/if}
  </header>

  <div class="content" class:expanded={tab === 'results'}>
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    {#if notice}<p class="sub" role="status">{notice}</p>{/if}
    {#if tab === 'form'}
      <form onsubmit={(e) => { e.preventDefault(); void start() }}>
        <fieldset disabled={busy}>
          <div class="row title">
            <h1 class="grow">{onlyB ? t('Изменить только B','Edit B only') : t('Сравнение моделей','Compare models')}</h1>
            {#if onlyB}
              <button type="button" onclick={() => (onlyB = false)}>{t('Изменить оба','Edit both')}</button>
            {:else}
              <button type="button" class="plain" onclick={() => (job = empty())}><Plus />{t('Новый запрос','New prompt')}</button>
              <button type="button" onclick={() => files.click()}><Paperclip />{t('Текстовые файлы','Text files')}</button>
              <input hidden type="file" multiple bind:this={files} onchange={attach} />
            {/if}
          </div>
          <label>{t('Общий запрос для A и B','Shared prompt for A and B')}
            <textarea required rows="3" placeholder={t('Введите задачу для обеих моделей…','Enter a task for both models…')} readonly={onlyB} bind:value={job.prompt}></textarea>
          </label>
          {#if job.files.length}
            <div class="row file-list">
              {#each job.files as file,i}
                <button type="button" disabled={onlyB} onclick={() => job.files.splice(i,1)}>{file.name} <X /></button>
              {/each}
            </div>
          {/if}
          <div class="pair">
            <fieldset disabled={onlyB}><ProfileCard variant="A" bind:profile={job.A} {catalog} {library} {t} {resources} /></fieldset>
            <ProfileCard variant="B" bind:profile={job.B} {catalog} {library} {t} {resources} />
          </div>
          {#if !models.length}<p class="error">{t('Добавьте локальную модель в разделе «Модели».','Add a local model under Models.')}</p>{/if}
          {#if issue}<p class="error" role="alert">{issue}</p>{/if}
          {#if preview?.differences.length}
            <details class="diff">
              <summary>{t('Отличия','Differences')} · {preview.differences.map(k => diffLabels[k] ?? k).join(', ')}</summary>
              {#each preview.differences as key}
                <div><strong>{diffLabels[key] ?? key}</strong><span>A · {difference(preview.job.A,key)}</span><span>B · {difference(preview.job.B,key)}</span></div>
              {/each}
            </details>
          {/if}
          <footer class="row">
            <span class="sub grow">
              {preview?.busy ? t('Движок занят. Задание дождётся своей очереди.', 'Engine busy. This job will wait in the queue.') :
                extended ? t('A и B выполняются по очереди со своими настройками.', 'A and B run sequentially with independent settings.') :
                t('Запуск по очереди. Инструменты отключены.', 'Sequential runs. Tools are disabled.')}
            </span>
            <button type="submit" class="primary" disabled={!ready || !preview || busy || !models.length}>
              <Play />{onlyB ? t('Повторить B','Run B again') : t('Запустить A и B','Run A and B')}
            </button>
          </footer>
        </fieldset>
      </form>
    {:else if tab === 'results' && comparison}
      <div class="row title">
        <h1 class="grow">{t('Результаты','Results')}</h1>
        {#if request}
          <span class="sub">{t('Выход со стенда остановит запуск.', 'Leaving the bench will stop the run.')}</span>
        {:else}
          <button disabled={busy} onclick={() => ask({kind: 'copy'})}><Copy />{t('Скопировать JSON','Copy JSON')}</button>
        {/if}
      </div>
      {#if waiting?.decision}
        {@const action = waiting.decision}
        <section class="panel decision" aria-live="polite">
          <h2>{waiting.variant} · {action.name}</h2>
          {#if action.question}
            <p>{action.question}</p>
            <div class="row">
              {#each action.options ?? [] as option}
                <button disabled={submitting} onclick={() => respond({answer: option})}>{option}</button>
              {/each}
            </div>
            <textarea aria-label={t('Ответ агенту','Answer the agent')} bind:value={response} rows="2"></textarea>
            <div class="row">
              <button disabled={submitting} onclick={() => respond({answer: null})}>{t('Пропустить','Skip')}</button>
              <button class="primary" disabled={submitting || !response.trim()} onclick={() => respond({answer: response})}>{t('Ответить','Answer')}</button>
            </div>
          {:else}
            {#if action.recipient || action.runner}<p>{action.recipient ?? action.runner}</p>{/if}
            <pre>{action.code ?? JSON.stringify(action.arguments, null, 2)}</pre>
            <div class="row">
              <button disabled={submitting} onclick={() => respond({decision:'deny'})}>{t('Отклонить','Deny')}</button>
              <button disabled={submitting} onclick={() => respond({decision:'once'})}>{t('Разрешить один раз','Allow once')}</button>
              <button disabled={submitting} onclick={() => respond({decision:'attempt'})}>{t('Разрешить все выбранные инструменты до конца попытки','Allow all selected tools for this attempt')}</button>
            </div>
          {/if}
        </section>
      {/if}
      {#key comparison.comparison_id}
        <Results {comparison} {catalog} {busy} {phase} {t} onedit={edit} onselect={choose} onsave={r => ask({kind:'save',profile:r.profile})}/>
      {/key}
    {:else if tab === 'history'}
      <h1>{t('История сравнений','Comparison history')}</h1>
      {#each history as entry}
        <div class="panel row">
          <button class="entry grow" disabled={busy} onclick={() => perform(() => restore(entry.comparison_id))}>
            <span class="grow">
              <strong>{entry.prompt.slice(0,200)}</strong>
              <span class="sub">{new Date(entry.created_at * 1000).toLocaleString(t('ru','en'))} · {statusLabel(entry.status,t)}
                {entry.selected_run_id ? ' · ' + t('Результат выбран','Result chosen') : ''}</span>
            </span>
            <ChevronRight />
          </button>
          <button class="icon" disabled={busy} aria-label={t('Удалить сравнение','Delete comparison')} onclick={() => ask({kind:'delete',id:entry.comparison_id})}><Trash2 /></button>
        </div>
      {:else}<p class="sub">{t('Здесь появятся ваши сравнения.', 'Your comparisons will appear here.')}</p>{/each}
    {:else if tab === 'profiles'}
      <h1>{t('Профили стенда','Bench profiles')}</h1>
      {#each library as saved}
        <div class="panel row">
          <div class="grow">
            <strong>{saved.name}</strong>
            <div class="sub">{modelName(catalog.find(m => m.id === saved.profile.preset),saved.profile.preset)} · {engineName(saved.profile.engine,t)}</div>
          </div>
          {#each ['A','B'] as variant}
            <button disabled={busy || (onlyB && variant === 'A')} onclick={() => {
              job[variant as 'A'|'B'] = { ...saved.profile }
              show('form')
            }}>{t('Задать','Use as')} {variant}</button>
          {/each}
          <button class="icon" disabled={busy} aria-label={t('Удалить профиль','Delete profile')} onclick={() => ask({kind:'remove',name:saved.name})}><Trash2 /></button>
        </div>
      {:else}<p class="sub">{t('После сравнения выберите «Сохранить профиль» под ответом.', 'After a comparison, select Save profile below a result.')}</p>{/each}
    {/if}
  </div>
</div>

<dialog bind:this={dialog} data-dismissible aria-labelledby="stand-action">
  <form onsubmit={(e) => { e.preventDefault(); void confirmAction() }}>
    {#if action?.kind === 'save'}
      <h2 id="stand-action">{t('Сохранить профиль','Save profile')}</h2>
      <label>{t('Название','Name')}<input bind:value={name} maxlength="128" required /></label>
      {#if duplicate}<p role="alert" class="error">{nameTaken}</p>{/if}
    {:else if action?.kind === 'copy'}
      <h2 id="stand-action">{t('Скопировать JSON?', 'Copy JSON?')}</h2>
      <p>{t('В буфер попадут запрос, содержимое файлов, инструкции, ответы и метрики всех попыток.', 'Includes the prompt, file contents, instructions, replies and metrics of all attempts.')}</p>
    {:else}
      <h2 id="stand-action">{action?.kind === 'remove' ? t('Удалить профиль?', 'Delete profile?') : t('Удалить сравнение со всеми попытками?', 'Delete comparison and all attempts?')}</h2>
    {/if}
    <footer>
      <button type="button" onclick={() => dialog.close()}>{t('Отмена', 'Cancel')}</button>
      {#if action?.kind === 'save'}
        <button class="primary" disabled={!name.trim() || duplicate}>{t('Сохранить','Save')}</button>
      {:else if action?.kind === 'copy'}
        <button class="primary">{t('Копировать','Copy')}</button>
      {:else}
        <button class="danger">{t('Удалить','Delete')}</button>
      {/if}
    </footer>
  </form>
</dialog>

<style>
  .stand {
    --tone: var(--accent-text);
    --tint: var(--accent-bg);
    height: 100%;
    overflow: auto;
    background: var(--surface-1);
    overflow-wrap: anywhere;
    padding: 0 clamp(12px, 3vw, 48px) 24px;
  }
  .stand :global(.secondary) {
    --tone: #614297;
    --tint: #eae2fb;
  }
  :global([data-theme=dark]) .stand :global(.secondary) {
    --tone: #c1a8ff;
    --tint: #352c4c;
  }
  .stand :global(.badge) {
    background: var(--tint);
    color: var(--tone);
    display: grid;
    place-items: center;
    width: 34px;
    height: 34px;
    border-radius: 9px;
    font-weight: 720;
  }
  .stand :global(.pair) {
    display: grid;
    grid-template-columns: repeat(2, minmax(0,1fr));
    gap: 16px;
    margin-bottom: 16px;
  }
  header {
    border-bottom: 1px solid var(--border-2);
    padding: 12px 0;
    margin-bottom: 22px;
    gap: 18px;
  }
  h1, h2 { margin: 0; }
  h2 { font-size: 1.15rem; }
  h2 :global(svg) { color: var(--tone); }
  .row { flex-wrap: wrap; }
  .tabs { gap: 3px; flex: 1 1 auto; }
  .tabs button { background: transparent; border-color: transparent; color: var(--text-3); font-size: .9286rem; }
  .tabs button[aria-pressed=true] { background: var(--tint); color: var(--tone); }
  .tabs button:last-child { margin-left: auto; }
  .content { max-width: 80rem; margin-inline: auto; }
  .expanded { max-width: 116rem; }
  .title { margin-bottom: 15px; }
  h1.grow { min-width: min(100%, 17rem); }
  fieldset { margin: 0; padding: 0; border: 0; min-width: 0; }
  label { display: block; font-size: .9286rem; font-weight: 560; color: var(--text-3); }
  textarea, input {
    display: block;
    font-size: 1rem;
    color: var(--text-1);
    background: var(--surface-3);
    width: 100%;
    margin: 6px 0 15px;
    padding: 12px 14px;
    resize: vertical;
    font-weight: 470;
  }
  input[hidden] { display: none; }
  .file-list { margin-bottom: 10px; }
  fieldset footer { margin-top: 12px; padding-top: 13px; border-top: 1px solid var(--border-2); }
  .primary { padding: 10px 18px; }
  .diff { font-size: .9286rem; color: var(--text-3); }
  .diff > div { display: grid; grid-template-columns: 1fr 2fr 2fr; gap: 12px; margin-top: 5px; padding: 8px; background: var(--surface-3); }
  .decision { padding: 14px; margin-block: 12px; border-color: var(--tone); }
  .decision pre { white-space: pre-wrap; overflow-wrap: anywhere; max-height: 32vh; overflow: auto; }
  .decision button { white-space: normal; }
  .error { padding: 12px; border-radius: var(--r-control); }
  .panel.row { margin: 12px 0; padding: 10px; }
  .entry { text-align: left; background: transparent; border: none; }
  .entry .sub { display: block; margin-top: 6px; }
  @media (max-height: 800px) {
    header { margin-bottom: 12px; padding-block: 8px; }
    .title { margin-bottom: 8px; }
    textarea { padding: 8px; margin-bottom: 10px; }
    .stand :global(.pair) { margin-bottom: 10px; }
    fieldset footer { margin-top: 6px; padding-top: 8px; }
  }
  @media (max-width: 54rem) {
    .stand :global(.pair) { grid-template-columns: minmax(0,1fr); }
    header { gap: 8px; margin-bottom: 14px; }
    .tabs button { padding: 6px; }
  }
</style>
