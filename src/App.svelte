<script lang="ts">
  import { onMount, tick } from 'svelte'
  import { traceActive } from './trace.svelte'
  import { connectDrag } from './drag'
  import { listen } from '@tauri-apps/api/event'
  import {
    MessagesSquare,
    Ellipsis,
    GitCompareArrows,
    Box,
    Settings as Cog,
    ArrowUpRight,
    PanelLeft,
    Cpu,
    Activity,
    X,
    AlertCircle,
    LoaderCircle,
    Square,
  } from 'lucide-svelte'
  import logo from '../src-tauri/icons/icon.png'
  import { locale } from './help'
  import { api, errorHint, engineName, modeName, modelName, memory, projector, setVisionOverride } from './backend'
  import type { Profiles, Settings, Chat, Bootstrap, Status, Model, AppEvent, ToolDecision } from './contract'
  import { batchedEvents, currentEvent, event, type Run } from './run'
  import { Session, rememberPosition, lastPosition, type Position, draftWriter } from './session.svelte'
  import Conversation from './Conversation.svelte'
  import Setup from './Setup.svelte'
  import type { ComponentProps } from 'svelte'
  type FirstRun = ComponentProps<typeof Setup>['initial']
  let setup = $state.raw<FirstRun>()
  import Profile from './Profile.svelte'

  type Page = 'chat' | 'models' | 'settings' | 'stand'
  let more = $state(false)
  let moreButton = $state<HTMLButtonElement>(null!)
  function dismissMore(e: Event) {
    if (more && !(e.target as Element)?.closest?.('.more')) more = false
  }
  let page = $state<Page>('chat'),
    section = $state('chat')
  let chat = $state.raw<Session>(),
    chats = $state<Chat[]>([])
  let defaults = $state<Settings>(),
    draft = $state<Settings>()
  let status = $state<Status>({ state: 'empty' }),
    catalog = $state<Model[]>([])
  let savedProfiles = $state<Profiles>()
  let profiles = $state<Profiles>()
  let toolNames = $state<string[]>([])
  let run = $state<Run>()
  let error = $state(''),
    notice = $state('')
  let errorChat = $state('')
  let locked = $state(false),
    stopping = $state(false)
  let busy = $derived(!!run || locked)
  let scheme = window.matchMedia('(prefers-color-scheme: dark)')
  let dark = $state(scheme.matches)
  let side = $state(window.innerWidth >= 1040)
  let continuation = $state<HTMLDialogElement>(null!)
  let summary = $state('')
  let fromQuestion = $state(false)
  function prepareContinuation() {
    if (!chat) return
    const answer = chat.messages.filter((m) => m.role === 'assistant' && m.content?.trim()).at(-1)?.content
    fromQuestion = !answer
    const excerpt = answer || chat.messages.filter((m) => m.role === 'user').at(-1)?.content || chat.draft
    summary = [chat.title, excerpt.slice(0, 800) + (excerpt.length > 800 ? '…' : '')]
      .filter(Boolean)
      .join('\n\n')
    continuation.showModal()
  }
  async function continueDraft() {
    if (!summary.trim() || busy) return
    continuation.close()
    await open(undefined, summary.trim())
  }
  let profile = $state<ReturnType<typeof Profile>>()
  let nextPage: Page = 'chat'
  let home = $state<HTMLButtonElement>(null!)
  let loadingOnly = $state(false)
  type Pending = { id: string; run: string; page: Page; draft: Settings; profiles: Profiles }
  let pending = $state<Pending>()
  let recovery = $state<Pending>()
  let deferrable = $derived(
    !!run?.id && run.chat === chat?.id && !loadingOnly && !locked && !stopping && !pending,
  )
  let nextSection = 'chat'
  let profileVersion = $state(0)
  let usage = $derived(
    run?.chat === chat?.id && run && !loadingOnly ? run.usage : chat?.messages?.at(-1)?.usage,
  )
  let latest = $derived(usage?.calls?.at(-1) ?? usage)
  function rate(n?: number) {
    return n != null && n > 0
      ? n.toLocaleString(t('ru', 'en'), { maximumFractionDigits: 1 }) + ' ' + t('ток/с', 'tok/s')
      : '—'
  }
  let settings = $derived(page === 'chat' || page === 'stand' ? chat?.settings : draft)
  let t = $derived(locale(settings?.locale ?? 'system'))
  let loadedContext = $derived(
    status.state === 'ready' && status.preset === settings?.preset && status.engine === settings?.engine
      ? status.n_ctx
      : undefined,
  )
  let capacity = $derived(loadedContext || settings?.context || 0)
  let used = $derived.by(() => {
    if (
      !chat ||
      !settings ||
      settings.preset !== chat.settings.preset ||
      settings.engine !== chat.settings.engine ||
      settings.context !== chat.settings.context
    )
      return
    const active = run?.chat === chat.id && !loadingOnly
    const prev = chat.messages?.at(-1)?.profile
    if (
      !active &&
      prev &&
      (prev.preset !== settings.preset ||
        prev.engine !== settings.engine ||
        prev.context !== settings.context)
    )
      return
    if (!active && !chat.messages?.length) return 0
    return (
      latest?.total_tokens ??
      (latest?.prompt_tokens != null
        ? latest.prompt_tokens + (latest.completion_tokens ?? 0)
        : latest?.budget?.input)
    )
  })
  let fill = $derived(used != null && capacity > 0 ? used / capacity : 0)
  const digits = (value: number) => value.toLocaleString(t('ru', 'en'))
  const current = $derived(chat?.settings)
  const selected = $derived(catalog.find((m) => m.id === current?.preset))
  const model = $derived(modelName(selected, current?.preset ?? ''))
  const canToggleVision = $derived(!!selected?.available && !!current && current.engine !== 'demo' && !!projector(selected, current))
  const modelState = $derived(
    status.state === 'ready' && status.preset === current?.preset && status.engine === current?.engine
      ? 'loaded'
      : status.state === 'loading'
        ? 'unknown'
        : selected?.available
          ? 'available'
          : 'missing',
  )
  const visionState = $derived(
    modelState === 'loaded' && canToggleVision && current?.vision_mode === 'off'
      ? t(' · Зрение отключено', ' · Vision off')
      : status.state === 'ready' && status.vision ? ' · Vision' : '',
  )
  const tracing = traceActive(() => savedProfiles?.logging)
  const trace = $derived(tracing.active)
  let completion = $state('')
  let noEngine = $derived(status.state === 'empty' || status.state === 'stopped')
  let stateName = $derived(
    (
      {
        ready: t('Загружена', 'Loaded'),
        loading: t('Загрузка', 'Loading'),
        empty: t('Модель не загружена', 'No model loaded'),
        stopped: t('Остановлен', 'Stopped'),
        error: t('Ошибка', 'Error'),
        failed: t('Ошибка', 'Error'),
        sleeping: t('Сон', 'Sleeping'),
      } as Record<string, string>
    )[status.state] ?? status.state,
  )
  let runName = $derived(
    (
      {
        prefill: t('Обработка входа', 'Processing input'),
        planning: t('Расчёт размещения', 'Planning placement'),
        question: t('Ждёт ответа', 'Awaiting your answer'),
        approval: t('Ждёт решения', 'Awaiting permission'),
        executing: t('Выполнение', 'Executing'),
        generating: t('Генерация', 'Generating'),
        thinking: t('Размышление', 'Thinking'),
        loading: t('Загрузка модели', 'Loading model'),
      } as Record<string, string>
    )[run?.phase ?? ''] ?? t('Подготовка', 'Preparing'),
  )
  const announcement = $derived(
    run
      ? run.question
        ? t('Агент ждёт ответа', 'Agent needs an answer')
        : run.calls.some((c) => c.status === 'pending')
          ? t('Агент ждёт разрешения', 'Agent needs permission')
          : runName
      : completion,
  )
  const drafts = draftWriter((id, draft) => api('edit_chat', { id, patch: { draft } }), report)
  let started = $state(false)
  $effect(() => {
    document.documentElement.dataset.theme =
      settings?.theme === 'light' || settings?.theme === 'dark' ? settings.theme : dark ? 'dark' : 'light'
    document.documentElement.style.setProperty('--ui-font-size', (settings?.ui_font_size ?? 14) + 'px')
    document.documentElement.style.setProperty('--chat-font-size', (settings?.chat_font_size ?? 15) + 'px')
    document.documentElement.lang = t('ru', 'en')
  })
  let cutoff = window.matchMedia('(min-width: 1040px)')
  onMount(() => {
    const disconnectDrag = connectDrag()
    let unlisten: (() => void) | undefined
    let disposed = false
    const resize = () => (side = cutoff.matches)
    const follow = () => (dark = scheme.matches)
    scheme.addEventListener('change', follow)
    cutoff.addEventListener('change', resize)
    const events = batchedEvents(receive)
    listen<AppEvent>('vortallum', ({ payload }) => {
      if (disposed || !run) return
      if (!run.id && payload.v === 1 && payload.kind === 'run.started' && payload.session_id === run.chat)
        run.id = payload.run_id
      if (currentEvent(run, payload)) events.push(payload)
    })
      .then((stop) => {
        if (disposed) return stop()
        unlisten = stop
        started = true
        bootstrap()
      })
      .catch(report)
    const timer = setInterval(() => {
      if (chat && !setup) refresh()
    }, 2000)
    return () => {
      disposed = true
      clearInterval(timer)
      events.dispose()
      disconnectDrag()
      unlisten?.()
      scheme.removeEventListener('change', follow)
      cutoff.removeEventListener('change', resize)
    }
  })
  function report(e: unknown, owner = '') {
    errorChat = owner
    notice = ''
    error = String(e)
  }
  async function bootstrap() {
    try {
      error = ''
      const data = await api<Bootstrap | { setup: FirstRun }>('bootstrap')
      if ('setup' in data) {
        setup = data.setup
        return
      }
      setup = undefined
      chat = new Session(data.chat)
      archive = !!data.chat.archived
      catalogRoot = data.chat.settings.models_root
      chats = data.chats
      catalog = data.models
      catalogError = data.models_error
      presets = data.presets ?? Object.fromEntries(data.models.map((m) => [m.id, m]))
      status = data.status
      defaults = data.defaults
      savedProfiles = data.profiles
      toolNames = data.tool_names
    } catch (e) {
      if (setup) throw e
      report(e)
    }
  }
  async function restartSetup() {
    if (busy || pending || !chat) return
    locked = true
    try {
      if ((await drafts.wait(chat.id)) !== undefined) {
        report(t('Сначала сохраните черновик в чате.', 'Save the draft in chat first.'))
        return
      }
      await api('restart_setup')
      navigate('chat', 'chat', true)
      draft = profiles = undefined
      chat = jump = undefined
      query = ''
      requestNo++
      await bootstrap()
    } catch (e) {
      report(e)
    } finally {
      locked = false
    }
  }
  let lastFault = ''
  let polling = false
  async function refresh() {
    if (polling) return
    polling = true
    try {
      status = await api<Status>('status')
      if (status.log_error && !error)
        report(
          t(
            'Ошибка записи журнала. Проверьте права и свободное место.',
            'Failed to write the log. Check permissions and disk space.',
          ),
        )
      if (status.state === 'error' && status.error && status.error !== lastFault && !error) {
        lastFault = status.error
        report(status.error)
        previousProfile()
      }
      if (status.state !== 'error') lastFault = ''
    } catch (e) {
      report(e)
    } finally {
      polling = false
    }
  }
  let query = $state('')
  let archive = $state(false)
  let jump = $state.raw<{ query: string; positions: number[]; index: number; prior?: Position }>()
  let requestNo = 0
  let resultQuery = $state('')
  function moveHit(by: number) {
    if (!jump) return
    const size = jump.positions.length
    jump = { ...jump, index: (jump.index + size + by) % size }
  }
  async function removeChat(id: string, token: string) {
    if (busy || chat?.id !== id) return
    locked = true
    try {
      await drafts.wait(id)
      await api('delete_chat', { id, token })
      drafts.discard(id)
      error = notice = completion = ''
      rememberPosition(id)
      if (recovery?.id === id) recovery = undefined
      chat = draft = profiles = jump = undefined
      requestNo++
      chats = []
      archive = false
      query = ''
      if (!cutoff.matches) side = false
      await bootstrap()
    } finally {
      locked = false
    }
  }
  async function history(q = query) {
    const n = ++requestNo
    try {
      const results = await api<Chat[]>('list_chats', { query: q })
      if (n === requestNo && q === query) {
        chats = results
        resultQuery = q
      }
    } catch (e) {
      if (n === requestNo && q === query) report(e)
    }
  }
  $effect(() => {
    const input = query
    if (!started || setup) return
    const timer = setTimeout(() => history(input), 150)
    return () => clearTimeout(timer)
  })
  function goHome() {
    for (const modal of document.querySelectorAll<HTMLDialogElement>('dialog[open]')) {
      if (modal.hasAttribute('data-leave')) return
      if (modal.dispatchEvent(new Event('cancel', { cancelable: true }))) modal.close()
      if (modal.open) return
    }
    if (!cutoff.matches) side = false
    if (page !== 'chat') navigate('chat')
  }
  // Native modal backdrops receive pointer events on behalf of the covered top bar.
  let pressed: HTMLDialogElement | undefined
  function backdrop(e: MouseEvent) {
    dismissMore(e)
    const modal = e.target instanceof HTMLDialogElement ? e.target : undefined
    const isOutside = (el: HTMLElement) => {
      const r = el.getBoundingClientRect()
      return e.clientX < r.left || e.clientX >= r.right || e.clientY < r.top || e.clientY >= r.bottom
    }
    if (e.type === 'pointerdown') {
      pressed = modal && isOutside(modal) ? modal : undefined
      return
    }
    if (!modal || pressed !== modal || !isOutside(modal)) return
    pressed = undefined
    if (home && !setup && !isOutside(home)) goHome()
    else if (modal.matches('[data-help], [data-dismissible]')) modal.close()
  }
  function navigate(target: Page, initial = 'chat', force = false) {
    more = false
    if (!force && locked) return
    if (!force && pending && target !== 'chat') {
      notice = t('Настройки ожидают завершения ответа.', 'Settings will apply after the reply.')
      return
    }
    if (!force && (page === 'settings' || page === 'models') && profile?.confirmExit()) {
      nextPage = target
      nextSection = initial
      return
    }
    // Keep the frequently reopened context form for this chat. Models have a
    // separate layout. Never mount a hidden form just because a chat was edited.
    const keep = target !== 'stand' && (target !== 'chat' || page === 'settings' || (page === 'chat' && !!draft))
    if (target !== 'chat' && (page !== 'chat' || target === 'models')) profileVersion++
    page = target
    section = initial
    draft = keep && chat ? $state.snapshot(chat.settings) : undefined
    profiles = keep && savedProfiles ? $state.snapshot(savedProfiles) : undefined
    if (chat && catalogRoot !== chat.settings.models_root) reloadCatalog(chat.settings.models_root)
  }
  let catalogRoot = $state<string>()
  let catalogError = $state<string>()
  let presets = $state<NonNullable<Bootstrap['presets']>>({})
  let scanId = 0
  async function reloadCatalog(root: string) {
    catalogRoot = undefined
    catalogError = undefined
    catalog = []
    const scan = ++scanId
    try {
      const models = await api<Model[]>('scan_models', { root })
      if (scan === scanId) {
        catalogRoot = root
        catalog = models
      }
    } catch (e) {
      if (scan === scanId) {
        catalogRoot = root
        catalogError = String(e)
        report(e)
      }
    }
  }
  async function open(id?: string, initialDraft = '', search = '') {
    if (!chat || locked || page !== 'chat') return
    if (search.trim() && search !== resultQuery) return
    locked = true
    try {
      const unsaved = id ? await drafts.wait(id) : undefined
      const previous = run
      let next = id
        ? await api<Chat>('read_chat', { id })
        : await api<Chat>('create_chat', { settings: { ...chat.settings, policy: 'ask_each' } })
      // A read started before run.finished may contain only part of the turn.
      if (id && previous?.chat === id && previous !== run)
        next = await api<Chat>('read_chat', { id, background: true })
      if (unsaved !== undefined) next.draft = unsaved
      if (!id && initialDraft) {
        next.draft = initialDraft
        await api('edit_chat', { id: next.id, patch: { draft: initialDraft } })
      }
      if (!id) query = ''
      const matches =
        search.trim() && search === query && resultQuery === search
          ? chats.find((c) => c.id === next.id)?.matches
          : undefined
      const prior = id === chat.id && jump ? jump.prior : lastPosition(next.id)
      jump = undefined
      if (matches?.length) {
        const ids = new Set(matches)
        const positions: number[] = []
        next.messages?.forEach((m, i) => {
          if (m.seq != null && ids.has(m.seq)) positions.push(i)
        })
        if (positions.length) {
          jump = { query: search, positions, index: 0, prior }
          rememberPosition(next.id, { index: positions[0], offset: 0 })
        }
      }
      archive = !!next.archived
      draft = undefined
      profiles = undefined
      chat = new Session(next)
      if (errorChat !== next.id) error = notice = ''
      if (!cutoff.matches) side = false
      if (catalogRoot !== next.settings.models_root) await reloadCatalog(next.settings.models_root)
      history()
      await tick()
      document.querySelector<HTMLTextAreaElement>('.composer textarea')?.focus({ preventScroll: true })
    } catch (e) {
      report(e)
    } finally {
      locked = false
    }
  }
  let fallback = $state<Partial<Settings>>()
  async function previousProfile() {
    try {
      const data = await api<Partial<Settings> | null>('last_working_profile')
      fallback = data ?? undefined
    } catch {
      fallback = undefined
    }
  }
  async function reviewFallback() {
    if (!chat || !fallback || !savedProfiles || busy) return
    const { preset, models_root, ...values } = fallback
    if (!preset || !models_root) return
    if (catalogRoot !== models_root) await reloadCatalog(models_root)
    const chosen = catalog.find((m) => m.id === preset)
    if (!chosen) {
      report('missing_part')
      return
    }
    navigate('models')
    if (!profiles || !draft) return
    profiles.common.models_root = models_root
    profiles.overrides[preset] = { ...profiles.overrides[preset], ...values }
    draft = {
      ...draft,
      ...defaults,
      ...profiles.common,
      ...chosen.recommended,
      ...profiles.overrides[preset],
      agent: chat.settings.agent,
      workspace: chat.settings.workspace,
      policy: chat.settings.policy,
      preset,
    }
    error = ''
    notice = t(
      'Проверьте рабочую конфигурацию и нажмите «Выбрать и загрузить».',
      'Review the working profile and select Choose and load.',
    )
  }
  async function restoreDraft() {
    if (!recovery || busy || page !== 'chat') return
    const item = recovery
    if (chat?.id !== item.id) await open(item.id)
    if (chat?.id !== item.id) return
    navigate(item.page)
    profiles = item.profiles
    draft = item.draft
    recovery = undefined
    error = notice = ''
  }
  async function toggleVision() {
    if (!chat || !savedProfiles || !defaults || busy || pending || !canToggleVision || page !== 'chat') return
    const changes = $state.snapshot(chat.settings)
    const proposed = $state.snapshot(savedProfiles)
    changes.vision_mode = changes.vision_mode === 'off' ? 'always' : 'off'
    setVisionOverride(proposed, defaults, catalog, changes.preset, 'vision_mode', changes.vision_mode)
    await save(changes, modelState === 'loaded', 'chat', proposed)
  }
  async function save(
    changes: Settings, load = false, action: 'chat' | 'leave' | 'stay' = 'chat',
    proposed = page === 'chat' ? undefined : profiles,
  ) {
    const deferred = page !== 'chat' && !load && deferrable ? run?.id : undefined
    if (!chat || (busy && !deferred)) return
    const destination = action === 'leave' ? nextPage : 'chat'
    const initial = action === 'leave' ? nextSection : 'chat'
    locked = true
    try {
      const id = chat.id

      if (proposed) {
        if (deferred && draft)
          pending = {
            id,
            run: deferred,
            page,
            draft: $state.snapshot(draft),
            profiles: $state.snapshot(proposed),
          }
        const updated = await api<{ chat: Chat; profiles: Profiles } | { deferred: true }>('save_profiles', {
          id,
          settings: changes,
          profiles: proposed,
          ...(deferred ? { after_run_id: deferred } : {}),
        })
        if ('deferred' in updated) {
          navigate('chat', 'chat', true)
          if (pending) {
            error = ''
            notice = t('Настройки применятся после ответа.', 'Settings will apply after the reply.')
          }
          return
        }
        savedProfiles = updated.profiles
        chat.settings = updated.chat.settings
      } else {
        const updated = await api<Chat>('edit_chat', { id, patch: { settings: changes } })
        chat.settings = updated.settings ?? changes
      }

      if (page !== 'chat') recovery = undefined
      if (action === 'stay' && savedProfiles && page === 'settings') {
        profiles = $state.snapshot(savedProfiles)
        if (catalogRoot !== chat.settings.models_root) await reloadCatalog(chat.settings.models_root)
        await tick()
        profile?.applied()
      } else navigate(destination, initial, true)
      error = notice = ''
      if (load) {
        loadingOnly = true
        run = newRun('', id, 'loading')
        try {
          const result = await api<{ run_id: string }>('load_model', { id, settings: chat.settings })
          if (run && !run.id) run.id = result.run_id
        } catch (e) {
          run = undefined
          loadingOnly = false
          throw e
        }
      }
      await refresh()
    } catch (e) {
      if (deferred) pending = undefined
      report(e)
    } finally {
      locked = false
    }
  }
  async function unload() {
    if (busy) return
    locked = true
    try {
      await api('unload_model')
      await refresh()
      error = ''
    } catch (e) {
      report(e)
    } finally {
      locked = false
    }
  }
  function newRun(id: string, session: string, phase: string): Run {
    return { id, chat: session, model, phase, seq: 0, text: '', reasoning: '', calls: [] }
  }
  async function send(text: string) {
    if (!chat || busy || !text.trim()) return
    const id = chat.id
    error = notice = ''
    const run_id =
      crypto.randomUUID?.() ??
      Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, '0')).join('')
    run = newRun(run_id, id, 'starting')
    const messages = chat.messages ?? []
    const attachments = chat.attachments ?? []
    const pending = { role: 'user', content: text, run_id, attachments }
    chat.attachments = []
    chat.messages = [...messages, pending]
    chat.draft = ''
    locked = true
    try {
      await api('send_message', {
        id,
        settings: chat.settings,
        text,
        attachment_ids: attachments.map((a) => a.id),
        run_id,
      })
      drafts.sent(id, text)
      history()
    } catch (e) {
      if (chat.id === id) {
        chat.messages = messages
        chat.attachments = attachments
        if (!chat.draft) chat.draft = text
      }
      run = undefined
      report(e)
    } finally {
      locked = false
    }
  }
  async function receive(e: AppEvent) {
    if (!run) return
    if (!event(run, e)) return
    if (e.kind === 'tool.decided' && e.payload.decision === 'allow_all' && chat?.id === run.chat) {
      chat.settings.policy = 'full'
    }
    // A new engine snapshot must not inherit the previous model's plan or expert mode.
    if (e.kind === 'model.state' && (e.payload.engine || e.payload.state === 'empty')) status = e.payload
    else if (e.kind === 'model.state' || e.kind === 'metrics.sample') status = { ...status, ...e.payload }
    if (pending?.run === e.run_id && e.kind === 'settings.applied') {
      run.changedSettings = true
      savedProfiles = e.payload.profiles
      if (chat?.id === pending.id) chat.settings = e.payload.chat.settings
      recovery = pending = undefined
      error = ''
      notice = t('Настройки применены.', 'Settings applied.')
    }
    if (pending?.run === e.run_id && e.kind === 'settings.failed') {
      recovery = pending
      pending = undefined
      if (e.payload.error !== 'cancelled') {
        report(e.payload.error)
        previousProfile()
      }
    }
    if (e.kind === 'run.finished') {
      const id = run.chat
      completion =
        e.payload.error || e.payload.status === 'cancelled'
          ? ''
          : loadingOnly
            ? stateName
            : t('Ответ завершён', 'Reply complete')
      const changedSettings = run.changedSettings
      if (e.payload.error) {
        report(e.payload.error, id)
        if (!String(e.payload.error).startsWith('context_full')) previousProfile()
      } else if (e.payload.status === 'cancelled') notice = t('Остановлено', 'Stopped')
      try {
        if (chat?.id !== id) return
        const updated = await api<Chat>('read_chat', { id, background: true })
        if (chat?.id === id) {
          const last = chat.messages?.at(-1) as import('./run').Stored | undefined
          if (
            e.payload.status === 'failed' &&
            last?.run_id === e.run_id &&
            !updated.messages?.some((m: import('./run').Stored) => m.run_id === e.run_id) &&
            !chat.draft
          ) {
            chat.draft = last.content
          }
          chat.attachments = updated.attachments ?? []
          if (!chat.draft && e.payload.status !== 'completed' && updated.draft) chat.draft = updated.draft
          chat.messages = updated.messages ?? []
          chat.title = updated.title
        }
      } catch (err) {
        report(err)
      } finally {
        run = undefined
        loadingOnly = false
        stopping = false
        if (changedSettings && chat && chat.id !== id && !pending) {
          const current = chat
          const before = current.settings
          api<Chat>('read_chat', { id: current.id, background: true })
            .then((fresh) => {
              if (current === chat && current.settings === before) current.settings = fresh.settings
            })
            .catch(report)
        }
        history()
        refresh()
      }
    }
  }
  async function stop() {
    if (!run?.id || stopping) return
    const owner = run
    stopping = true
    try {
      await api('cancel_run', { run_id: owner.id })
    } catch (e) {
      if (owner !== run) return
      report(e)
      stopping = false
    }
  }
  async function answer(call_id: string, value: string | null) {
    if (!run?.question || run.question.call_id !== call_id || run.question.sending) return
    const question = run.question
    question.sending = true
    try {
      await api('answer_question', { run_id: run.id, call_id, answer: value })
    } catch (e) {
      if (run?.question !== question) return
      question.sending = false
      report(e)
    }
  }
  async function decide(call_id: string, choice: ToolDecision) {
    const call = run?.calls.find((c) => c.call_id === call_id)
    if (!run || !call || call.status !== 'pending') return
    call.status = 'executing'
    try {
      await api('decide_tool', {
        run_id: run.id,
        call_id,
        allow: choice !== 'deny',
        always: choice === 'always',
        full_chat: choice === 'full_chat',
      })
    } catch (e) {
      if (!run?.calls.includes(call) || call.status !== 'executing' || call.decision) return
      call.status = 'pending'
      report(e)
    }
  }
  async function key(e: KeyboardEvent) {
    if (setup && e.key !== 'F1') return
    if (busy && (e.key === 'F5' || ((e.ctrlKey || e.metaKey) && e.code === 'KeyR'))) {
      e.preventDefault()
      return
    }
    if (e.altKey && e.key === 'Home') {
      e.preventDefault()
      goHome()
      return
    }
    if (e.isComposing || e.defaultPrevented) return
    if (e.key === 'F1') {
      const el = e.target as HTMLElement
      const help =
        el.closest<HTMLButtonElement>('button.help') ??
        el?.closest('[role=group]')?.querySelector<HTMLButtonElement>('.help')
      if (help) {
        e.preventDefault()
        help.click()
      }
      return
    }
    if (document.querySelector('dialog[open]')) return
    if (e.key === 'Escape') {
      if (more) {
        more = false
        moreButton.focus()
      } else if (page !== 'chat') {
        e.preventDefault()
        navigate('chat')
      } else if ((e.target as Element)?.closest?.('#history-panel')) return
      else if (side && !cutoff.matches) side = false
      else if (
        run &&
        run.chat === chat?.id &&
        !run.question &&
        !run.calls.some((c) => c.status === 'pending') &&
        (e.target as Element)?.closest?.('.chat > section') &&
        !e.repeat
      ) {
        e.preventDefault()
        stop()
      }
    }
    if (!e.ctrlKey && !e.metaKey) return
    if (e.code === 'Comma') {
      e.preventDefault()
      navigate('settings')
    }
    if (e.code === 'KeyS' && page !== 'chat') {
      e.preventDefault()
      if (!e.repeat) profile?.submit()
    }
    if (e.code === 'KeyN' && page === 'chat') {
      e.preventDefault()
      open()
    }
    if (e.code === 'KeyK' && page === 'chat') {
      e.preventDefault()
      side = true
      await tick()
      document.getElementById('history-search')?.focus()
    }
  }
</script>

<svelte:window onfocusin={dismissMore} onkeydown={key} onpointerdowncapture={backdrop} onclickcapture={backdrop} />
{#if setup}
  <Setup {t} initial={setup} oncomplete={bootstrap} />
{:else}
  <div class="shell">
    <span class="sr-only" role="status" aria-atomic="true">{announcement}</span>
    <header class="top">
      <button
        type="button"
        class="brand"
        bind:this={home}
        onclick={goHome}
        title={t('Вернуться в чат', 'Return to chat') + ' · Alt+Home'}
        aria-label="vortaLLum"
      >
        <img src={logo} alt="" /><span>vortaLLum</span></button
      >
      {#if settings}
        {#if page === 'chat'}
          <button
            class="icon"
            id="history-toggle"
            aria-expanded={side}
            aria-controls="history-panel"
            aria-label={t('История', 'History')}
            title={t('История', 'History') + ' · Ctrl+K'}
            onclick={() => (side = !side)}><PanelLeft /></button
          >
        {/if}
        {#if page !== 'stand'}
          <button
            class="model"
            title={t('Открыть модели', 'Open models') + ' · ' + model}
            onclick={() => navigate('models')}
          >
            <Box /><span class="ellipsis">{model}</span><ArrowUpRight />
          </button>
          <button
            class="plain engine"
            title={t('Открыть настройки движка', 'Open engine settings')}
            onclick={() => navigate('settings', 'memory')}
          >
            <Cpu />{engineName(current?.engine ?? '', t)}{current?.engine === 'demo'
              ? ''
              : ' · ' + modeName(current?.mode ?? '', t)}<ArrowUpRight />
          </button>
        {/if}
        <nav>
          {#each [['chat', t('Чат', 'Chat'), MessagesSquare], ['models', t('Модели', 'Models'), Box], ['settings', t('Настройки', 'Settings'), Cog]] as tab}
            {@const Icon = tab[2] as typeof Box}
            <button
              class:current={page === tab[0]}
              aria-current={page === tab[0] ? 'page' : undefined}
              title={String(tab[1])}
              aria-label={String(tab[1])}
              onclick={() => {
                if (page !== tab[0]) navigate(tab[0] as Page)
              }}><Icon /><span>{tab[1]}</span></button
            >
          {/each}
          <div class="more">
            <button
              bind:this={moreButton}
              class:current={page === 'stand'}
              aria-expanded={more}
              aria-label={t('Ещё', 'More')}
              title={t('Ещё', 'More')}
              onclick={() => (more = !more)}
            ><Ellipsis /><span>{page === 'stand' ? t('Стенд моделей', 'Model bench') : t('Ещё', 'More')}</span></button>
            {#if more}
              <div class="panel">
                <button onclick={() => navigate('stand')}><GitCompareArrows />{t('Стенд моделей', 'Model bench')}</button>
              </div>
            {/if}
          </div>
        </nav>
      {/if}
    </header>
    {#if error || notice}
      <div class="row banner" role="status" class:error={!!error}>
        <AlertCircle /><span class="grow">
          {#if error && errorHint(error, t)}{errorHint(error, t)} <code>{error}</code>{:else}{error ||
              notice}{/if}
        </span>
        {#if error && errorChat && errorChat !== chat?.id && page === 'chat'}
          <button disabled={locked} onclick={() => open(errorChat)}>{t('К диалогу', 'Go to chat')}</button>
        {:else if error && fallback && page === 'chat' && !error.startsWith('context_full')}
          <button disabled={busy} onclick={reviewFallback}
            >{t('Вернуть рабочий профиль', 'Restore working profile')} · {modelName(
              undefined,
              fallback.preset ?? '',
            )}</button
          >
        {:else if error.startsWith('context_full') && page === 'chat'}
          <button onclick={() => navigate('settings', 'chat')}>{t('Изменить окно', 'Adjust window')}</button>
          <button onclick={prepareContinuation}
            >{t('Создать чат с отрывком', 'Create chat with excerpt')}</button
          >
        {/if}
        <button class="icon" aria-label={t('Закрыть', 'Close')} onclick={() => (error = notice = '')}
          ><X /></button
        >
      </div>
    {/if}
    {#if recovery && page === 'chat'}
      <div class="row banner">
        <span class="grow"
          >{t('Отложенные изменения не применены.', 'Pending changes were not applied.')}</span
        >
        <button disabled={busy} onclick={restoreDraft}>{t('Вернуть черновик', 'Restore draft')}</button>
        <button
          class="icon"
          aria-label={t('Убрать черновик', 'Dismiss draft')}
          onclick={() => (recovery = undefined)}><X /></button
        >
      </div>
    {/if}
    {#if run && (page !== 'chat' || run.chat !== chat?.id)}
      <div class="row banner">
        <LoaderCircle class="spin" /><span class="grow">{runName} · {run.model}</span>
        <button
          onclick={() => {
            navigate('chat')
            if (page === 'chat' && chat?.id !== run?.chat) open(run?.chat)
          }}>{t('К задаче', 'Go to task')}</button
        >
        <button disabled={stopping} onclick={stop}><Square />{t('Остановить', 'Stop')}</button>
      </div>
    {/if}
    <main>
      {#if chat && defaults}
        {#key chat}
          <Conversation
            visible={page === 'chat'}
            {chat}
            {drafts}
            {chats}
            {side}
            closeHistory={() => (side = false)}
            {modelState}
            vision={canToggleVision && chat.settings.vision_mode !== 'off'}
            toggleVision={canToggleVision ? toggleVision : undefined}
            {removeChat}
            bind:archive
            bind:jump
            {moveHit}
            bind:query
            {open}
            {save}
            {send}
            {stop}
            {stopping}
            {busy}
            {run}
            {runName}
            {decide}
            {answer}
            profiles={savedProfiles}
            prompts={savedProfiles?.prompts ?? []}
            {t}
            {model}
            {report}
            {history}
            settings={(initial) => navigate('settings', initial)}
            models={() => navigate('models')}
          />
        {/key}
        {#if page === 'stand'}
          {#await import('./stand/Stand.svelte')}
            <div class="splash"><LoaderCircle class="spin" /></div>
          {:then module}
            <module.default {catalog} {t} />
          {:catch problem}
            <div class="splash error">{String(problem)}</div>
          {/await}
        {:else if draft && profiles && savedProfiles}
          {#key profileVersion}
            <Profile
              bind:this={profile}
              {locked}
              chatTitle={chat.title}
              ondiscard={() => navigate(nextPage, nextSection, true)}
              onmodels={() => navigate('models')}
              {refresh}
              {t}
              chatId={chat.id}
              visible={page !== 'chat'}
              initial={section}
              modelsPage={page === 'models'}
              bind:draft
              bind:profiles
              {savedProfiles}
              {toolNames}
              {catalog}
              {catalogRoot}
              {catalogError}
              {presets}
              onscan={(root, models) => {
                scanId++
                catalogError = undefined
                catalogRoot = root
                catalog = models
              }}
              saved={chat.settings}
              {defaults}
              {status}
              {busy}
              {deferrable}
              onapply={(load, selection, action) => save(selection, load, action)}
              oncancel={() => navigate('chat')}
              {stateName}
              {trace}
              onsetup={restartSetup}
              onunload={unload}
              onerror={report}
            />
          {/key}
        {/if}
      {:else}
        <div class="splash">
          <img src={logo} alt="" width="68" />
          {#if error}<button onclick={() => (started ? bootstrap() : location.reload())}
              >{t('Повторить запуск', 'Retry')}</button
            >
          {:else}<LoaderCircle class="spin" />{/if}
        </div>
      {/if}
    </main>
    {#if settings && page !== 'stand'}
      <div class="status">
        <button
          class="diagnostics"
          aria-describedby="runtime-state"
          aria-label={t('Диагностика', 'Diagnostics')}
          title={t('Диагностика', 'Diagnostics')}
          onclick={() => navigate('settings', 'metrics')}
        >
          <span class="dot" class:live={!!run || status.state === 'ready'}></span>
          <span id="runtime-state" class="state ellipsis"
            >{run
              ? runName
              : status.engine === 'demo'
                ? t('Демонстрация', 'Demo')
                : stateName + (!noEngine && status.preset ? ' · ' + status.preset : '') + visionState}</span
          >
          <span class="grow"></span>
          {#if latest}
            <span class="token-line"
              >{t('Вход', 'Input')} {latest.prompt_tokens ?? '—'} · {rate(latest.prompt_per_second)}</span
            >
            <span class="token-line"
              >{t('Выход', 'Output')}
              {latest.completion_tokens ?? '—'} · {rate(latest.predicted_per_second)}</span
            >
          {/if}
          <span class="cpu">CPU {settings.threads} {t('пот.', 'threads')}</span><span class="memory"
            >RAM {memory(status.ram_limit_mib ? status.ram_charged_mib : status.ram_mib, t)}{status.ram_limit_mib ? ' / ' + memory(status.ram_limit_mib, t) : ''}</span
          >
          <span class="memory"
            >VRAM {memory(status.vram_mib, t)}{settings.mode === 'hybrid' && settings.engine !== 'demo'
              ? ' / ' + memory(settings.vram_target_mib, t)
              : ''}</span
          >
          <Activity />
        </button>
        {#if trace}
          <button class="trace" onclick={() => navigate('settings', 'logging')}>
            TRACE · {t('записывается содержимое', 'recording content')}
          </button>
        {/if}
        <button
          class="context"
          aria-label={t('Контекст · Последний вызов', 'Context · Last call') +
            ' · ' +
            (used ?? '—') +
            ' / ' +
            capacity +
            (fill >= 0.9
              ? t(' · Почти заполнен', ' · Almost full')
              : fill >= 0.75
                ? t(' · Заполнено ≥75 %', ' · ≥75% used')
                : '')}
          onclick={() => navigate('settings', 'chat')}
          title={t(
            'Токены последнего вызова / размер окна. Задано',
            'Last call tokens / window size. Requested',
          ) +
            ' ' +
            settings.context +
            (loadedContext ? ' · ' + t('Загружено', 'Loaded') + ' ' + loadedContext : '')}
        >
          {#if fill >= 0.9}{t('Почти заполнен', 'Almost full')}
          {:else if fill >= 0.75}{t('Заполнено ≥75 %', '≥75% used')}
          {:else}{t('Контекст', 'Context')}{/if}
          <span class:yellow={fill >= 0.75 && fill < 0.9} class:red={fill >= 0.9}
            >{used != null ? digits(used) : '—'} / {capacity ? digits(capacity) : '—'}</span
          >
        </button>
      </div>
    {/if}
  </div>
  <dialog bind:this={continuation} aria-labelledby="excerpt-title">
    <h2 id="excerpt-title">{t('Создать чат с отрывком', 'Create chat with excerpt')}</h2>
    <p>
      {fromQuestion
        ? t('Взят последний вопрос.', 'Using the last question.')
        : t('Взят отрывок из последнего ответа.', 'Using the last answer excerpt.')}
      {t(
        'Отредактируйте название и отрывок. Текст станет черновиком нового диалога. История и файлы останутся в исходном диалоге.',
        'Edit the title and excerpt. The text becomes a draft in a new chat. History and files stay in the original conversation.',
      )}
    </p>
    <textarea aria-label={t('Отрывок', 'Excerpt')} bind:value={summary} rows="8" style="width:100%"
    ></textarea>
    <footer>
      <button onclick={() => continuation.close()}>{t('Отмена', 'Cancel')}</button>
      <button class="primary" disabled={!summary.trim() || busy} onclick={continueDraft}
        >{t('Создать черновик', 'Create draft')}</button
      >
    </footer>
  </dialog>

{/if}

<style>
  .shell {
    height: 100%;
    display: flex;
    flex-direction: column;
  }
  .top {
    display: flex;
    gap: 8px;
    align-items: center;
    min-height: var(--topbar);
    border-bottom: 1px solid var(--border-2);
    background: var(--surface-1);
    padding: 0 16px;
  }
  button.brand {
    padding: 2px 0;
    border: 0;
    background: transparent;
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 1.2143rem;
    font-weight: 680;
    letter-spacing: -0.55px;
    margin-right: 6px;
  }
  .brand img {
    width: 26px;
    height: 26px;
    border-radius: 7px;
  }
  .model,
  .engine {
    font-size: 0.9286rem;
    font-weight: 560;
  }
  .model {
    max-width: 290px;
  }
  .engine {
    white-space: nowrap;
    flex: none;
  }
  .model :global(svg:last-child),
  .engine :global(svg:last-child) {
    width: 14px;
    color: var(--text-3);
  }
  nav {
    display: flex;
    align-items: center;
    gap: 4px;
    margin-left: auto;
  }
  .more {
    position: relative;
  }
  .more .panel {
    position: absolute;
    z-index: 20;
    top: calc(100% + 6px);
    right: 0;
    padding: 5px;
    white-space: nowrap;
    box-shadow: 0 6px 20px rgb(0 0 0 / 15%);
  }
  .more .panel button {
    color: var(--text-1);
  }
  nav button {
    background: transparent;
    color: var(--text-3);
    border: 0;
    font-size: 0.9286rem;
  }
  nav button.current,
  nav button.current:hover {
    background: var(--accent-bg);
    color: var(--accent-text);
    font-weight: 620;
  }
  main {
    flex: 1;
    min-height: 0;
    position: relative;
    background: var(--surface-2);
  }
  .splash {
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    flex-direction: column;
    gap: 18px;
  }
  .status {
    display: flex;
    align-items: stretch;
    border-top: 1px solid var(--border-2);
    background: var(--surface-1);
    min-height: var(--statusbar);
    font-size: 0.7857rem;
    color: var(--text-3);
    font-family: var(--font-code);
    container-type: inline-size;
  }
  .status button {
    border: 0;
    background: transparent;
    border-radius: 0;
    white-space: nowrap;
    min-height: 0;
    padding: 4px 14px;
  }
  .status button:hover {
    background: var(--surface-hover);
  }
  .status button:focus-visible {
    outline-offset: -2px;
  }
  .diagnostics {
    flex: 1;
    overflow: hidden;
    gap: 1rem;
    justify-content: flex-start;
  }
  .status .trace {
    flex: none;
    color: var(--warn-text);
    background: var(--warn-bg);
    font-weight: 650;
    font-family: var(--font-ui);
    font-size: 0.93rem;
    white-space: normal;
    max-width: 35vw;
  }
  .context {
    flex: none;
  }
  .context span {
    font-weight: 650;
  }
  .context .yellow {
    color: #876200;
  }
  .context .red {
    color: #bf2329;
  }
  :global([data-theme='dark']) .context .yellow {
    color: #ffd75a;
  }
  :global([data-theme='dark']) .context .red {
    color: #ff8585;
  }
  .token-line {
    color: var(--text-2);
  }
  .diagnostics > span:not(.state, .grow) {
    flex-shrink: 0;
  }
  .state {
    min-width: 0;
    font-family: var(--font-ui);
    font-size: 0.8571rem;
    margin-left: -0.35rem;
  }
  dialog footer {
    flex-wrap: wrap;
  }
  @container (max-width: 83rem) {
    .diagnostics {
      gap: 0.6rem;
    }
    .diagnostics .cpu {
      display: none;
    }
  }
  @container (max-width: 72rem) {
    .diagnostics .memory {
      display: none;
    }
  }
  @container (max-width: 54rem) {
    .diagnostics .token-line {
      display: none;
    }
    .status button {
      padding-inline: 7px;
    }
  }
  .dot {
    width: 7px;
    height: 7px;
    background: var(--text-off);
    border-radius: 50%;
    flex: none;
  }
  .live {
    background: var(--accent-text);
  }
  .banner {
    padding: 6px 16px;
    background: var(--accent-bg);
    color: var(--accent-text);
    font-size: 0.9286rem;
    max-height: 24vh;
    overflow: auto;
    overflow-wrap: anywhere;
  }
  .banner.error {
    flex-wrap: wrap;
  }
  .banner.error .grow {
    min-width: min(100%, 220px);
  }
  .banner.error {
    background: var(--warn-bg);
    color: var(--warn-text);
  }
  @media (max-width: 70rem) {
    nav button span {
      display: none;
    }
    .top {
      gap: 4px;
    }
  }
  @media (max-width: 770px) {
    .engine {
      display: none;
    }
  }
  @media (max-width: 640px) {
    .brand span {
      display: none;
    }
    .top {
      padding: 0 8px;
    }
    nav button {
      padding-inline: 7px;
    }
  }
</style>
