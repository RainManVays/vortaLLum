<script lang="ts">
  import { tick, onDestroy } from 'svelte'
  import { BookOpen, LoaderCircle, MessageCircleQuestion, Square, X } from 'lucide-svelte'
  import type { Settings, Status } from './contract'
  import type { T } from './help'
  import { api, errorHint, modelName } from './backend'
  import Answer from './Answer.svelte'
  import Row from './Row.svelte'

  let {
    t,
    status,
    busy,
    section,
    draft,
    trace,
    onlogs,
  }: {
    t: T
    status: Status
    busy: boolean
    section: string
    trace: boolean
    onlogs: () => void
    draft: Settings
  } = $props()
  let modal: HTMLDialogElement
  let editor = $state<HTMLTextAreaElement>()
  let content: HTMLDivElement
  let question = $state('')
  let answer = $state('')
  let error = $state('')
  let running = $state(false)
  let stopping = $state(false)
  let browsing = $state(false)
  let guide = $state.raw<typeof import('./guide')>()
  let loading = $state(false)
  let ready = $derived(
    status.state === 'ready' && !!status.preset && ['native', 'bigmoe'].includes(status.engine ?? ''),
  )
  let blocked = $derived(
    !ready
      ? t(
          'Откройте «Модели», выберите пресет и нажмите «Выбрать и загрузить».',
          'Open Models, choose a preset and click Choose and load.',
        )
      : busy
        ? t('Дождитесь завершения активного запроса.', 'Wait for the current request to finish.')
        : '',
  )
  let title = $derived(t('Руководство', 'Guide'))
  let chapters = $derived(guide?.manual(t) ?? [])
  let query = $state('')
  const results = $derived.by(() => {
    const words = query.toLowerCase().trim().split(/\s+/)
    const groups = new Map<string, typeof chapters>()
    for (const item of chapters) {
      const index = [item.title, item.topic, item.keywords, item.text].join(' ').toLowerCase()
      if (!words.every((word) => index.includes(word))) continue
      const group = groups.get(item.id) ?? []
      group.push(item)
      groups.set(item.id, group)
    }
    return [...groups.values()]
  })
  let current = $derived(chapters.find((item) => item.id === section)?.title ?? section)
  const askLabel = $derived(t('Спросить модель', 'Ask model'))
  const reasonId = $props.id()
  async function show(manual = false) {
    query = ''
    browsing = manual
    modal.showModal()
    loading = true
    error = ''
    try {
      guide = await import('./guide')
    } catch {
      error = t('Не удалось открыть встроенное руководство.', 'Could not open the bundled guide.')
    } finally {
      loading = false
    }
    await tick()
    if (!modal?.open) return
    if (browsing) scrollTo('[data-current=true]')
    else editor?.focus({ preventScroll: true })
  }
  function scrollTo(selector: string) {
    const target = content.querySelector(selector)
    if (target) content.scrollTop += target.getBoundingClientRect().top - content.getBoundingClientRect().top
  }
  function stop() {
    if (!running || stopping) return
    stopping = true
    api('cancel_help').catch((e) => {
      if (running) error = String(e)
    })
  }
  onDestroy(stop)
  async function ask() {
    if (!guide || blocked || running || !question.trim()) return
    const text = question.trim()
    const { preset, engine, n_ctx } = status
    running = true
    stopping = false
    error = ''
    answer = ''
    const limit = Math.max(
      300,
      Math.min(16000, Math.floor(((n_ctx ?? draft.context) - 640) * 1.5) - text.length),
    )
    try {
      for (const size of new Set([limit, Math.max(250, Math.min(900, Math.floor(limit / 3))), 240])) {
        if (stopping) break
        try {
          const result = await api<{ answer: string }>('help_me', {
            question: text,
            guide: guide.selectGuide(t, section, text, draft, size),
            section,
            preset,
            engine,
          })
          if (!stopping) {
            answer = result.answer
            await tick()
            if (modal?.open) scrollTo('article')
          }
          break
        } catch (e) {
          if (stopping) break
          if (!String(e).includes('context_full') || size === 240) throw e
        }
      }
    } catch (e) {
      error =
        String(e) === 'not_ready'
          ? t('Загрузите модель через раздел «Модели».', 'Load a model in Models.')
          : String(e) === 'empty_response'
            ? t(
                'Модель вернула пустой ответ. Переформулируйте вопрос.',
                'The model returned an empty reply. Try rephrasing the question.',
              )
            : errorHint(String(e), t) || String(e)
    } finally {
      running = false
      if (stopping && !error) error = t('Запрос остановлен.', 'Request stopped.')
      stopping = false
    }
  }
</script>

<div class="helper">
  <button type="button" class="plain" aria-haspopup="dialog" onclick={() => show(true)}>
    <BookOpen />{title}
  </button>
  <button
    type="button"
    class="plain"
    aria-haspopup="dialog"
    aria-describedby={reasonId}
    aria-disabled={!!blocked || running}
    title={blocked || t('Задать вопрос загруженной модели', 'Ask the loaded model')}
    onclick={() => {
      if (!blocked && !running) show()
    }}
  >
    <MessageCircleQuestion />{askLabel}
  </button>
  <span class="hint sub" id={reasonId}>{blocked}</span>
</div>

<dialog bind:this={modal} aria-label={browsing ? title : askLabel} onclose={stop}>
  <header>
    <h2>{browsing ? title : askLabel}</h2>
    <button
      class="icon"
      type="button"
      title={t('Закрыть', 'Close')}
      aria-label={t('Закрыть', 'Close')}
      onclick={() => modal.close()}><X /></button
    >
  </header>
  {#if trace}
    <button
      class="danger"
      type="button"
      disabled={running}
      onclick={() => {
        modal.close()
        onlogs()
      }}
    >
      TRACE · {t('записывается содержимое · Журналы', 'recording content · Logs')}
    </button>
  {/if}
  {#if browsing}
    <input
      type="search"
      aria-label={t('Поиск в руководстве', 'Search guide')}
      placeholder={t('Температура, top_p, RAM…', 'Temperature, top_p, RAM…')}
      onkeydown={(e) => {
        if (e.key === 'Escape' && !e.isComposing) {
          e.preventDefault()
          modal.close()
        }
      }}
      bind:value={query}
      oninput={() => {
        content.scrollTop = 0
      }}
    />
  {/if}
  <div class="content" bind:this={content}>
    {#if loading}<p class="row">
        <LoaderCircle class="spin" />{t('Открываем руководство…', 'Opening guide…')}
      </p>
    {:else if browsing}
      {#each results as group}
        <section data-current={section === group[0].id}>
          <h3>{group[0].title}</h3>
          {#each group as item}
            {#if item.topic}<h4>{item.topic}</h4>{/if}
            <p>{item.text}</p>
          {/each}
        </section>
      {:else}
        <p role="status">{t('Совпадений нет', 'No matches')}</p>
      {/each}
    {:else}
      <p class="sub">{current} · {modelName(undefined, status.preset ?? '')}</p>
      <p>
        {t(
          'Локальная модель получит вопрос, сведения об открытом разделе и встроенное руководство. Чат и изменения настроек сохранятся.',
          'The local model receives the question, current section details and built-in guide. Your chat and draft settings stay intact.',
        )}
      </p>
      <Row {t} field="help_me" value={question} wide>
        <textarea
          bind:this={editor}
          bind:value={question}
          rows="3"
          maxlength="4096"
          disabled={running}
          placeholder={t('Как уменьшить расход памяти?', 'How can I reduce memory usage?')}
          onkeydown={(e) => {
            if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
              e.preventDefault()
              ask()
            }
          }}
        ></textarea>
      </Row>
      {#if running}
        <p class="row progress" role="status">
          <LoaderCircle class="spin" />{stopping
            ? t('Остановка…', 'Stopping…')
            : t('Модель готовит ответ…', 'Preparing reply…')}
        </p>
      {:else if answer}
        <article><Answer {t} text={answer} streaming /></article>
      {/if}
    {/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
  </div>
  <footer>
    {#if blocked}<span class="grow sub">{blocked}</span>{/if}
    {#if running}<button type="button" class="danger" disabled={stopping} onclick={stop}
        ><Square />{t('Остановить', 'Stop')}</button
      >
    {:else if browsing}
      <button
        type="button"
        disabled={!!blocked}
        onclick={() => {
          browsing = false
          content.scrollTop = 0
          tick().then(() => editor?.focus({ preventScroll: true }))
        }}>{askLabel}</button
      >
    {:else}
      <button
        type="button"
        onclick={() => {
          query = ''
          browsing = true
          tick().then(() => scrollTo('[data-current=true]'))
        }}><BookOpen />{title}</button
      >
      <button
        type="button"
        class="primary"
        disabled={!guide || !!blocked || !question.trim()}
        title="Ctrl+Enter"
        onclick={ask}>{t('Спросить', 'Ask')}</button
      >
    {/if}
  </footer>
</dialog>

<style>
  .helper {
    display: flex;
    align-items: center;
    gap: 3px;
    flex-wrap: wrap;
    max-width: 100%;
  }
  .helper .plain {
    color: var(--accent-text);
    padding-inline: 6px;
    white-space: nowrap;
  }
  .hint {
    font-size: 0.8571rem;
    overflow-wrap: anywhere;
    line-height: 1.35;
  }
  .helper [aria-disabled='true'] {
    color: var(--text-3);
    cursor: help;
    opacity: 0.8;
  }
  .helper button:not(:hover, :focus-visible) + .hint,
  .hint:empty {
    display: none;
  }
  dialog {
    width: min(94vw, 46rem);
    overflow-wrap: anywhere;
  }
  dialog[open] {
    display: flex;
    flex-direction: column;
  }
  h4 {
    margin: 12px 0 4px;
  }
  input[type='search'] {
    margin-bottom: 10px;
  }
  .content {
    overflow: auto;
    min-height: 0;
    padding: 4px;
  }
  textarea {
    width: 100%;
    resize: vertical;
  }
  section + section,
  article,
  .progress,
  .error {
    margin-top: 14px;
  }
  section[data-current='true'] h3 {
    color: var(--accent-text);
  }
  h3 {
    margin-bottom: 5px;
  }
  .error {
    padding: 10px;
    border-radius: 6px;
  }
  footer {
    flex-wrap: wrap;
  }
  footer .grow {
    min-width: min(100%, 14rem);
  }
</style>
