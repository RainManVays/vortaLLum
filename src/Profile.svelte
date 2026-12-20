<script lang="ts">
  import { resultKeys } from './resultKeys'
  const searchKeys = resultKeys('.list button[data-result]')
  import {
    changePlan,
    logLimits,
    policyName,
    searchSettings,
    setting,
    validLimit,
    type Change,
  } from './changes'
  import { onMount, tick } from 'svelte'
  import { onDrag } from './drag'
  import {
    Cpu,
    MessageSquare,
    BookOpen,
    ShieldCheck,
    Database,
    Palette,
    Check,
    FolderOpen,
    Search,
    RotateCw,
    Play,
    Unplug,
    Box,
    TriangleAlert,
    Copy,
    Activity,
    Info,
    FileText,
  } from 'lucide-svelte'
  import type { Settings, Model, Status, Profiles, CustomTool } from './contract'
  import { api, engineName, modeName, modelName, memory, projector, setVisionOverride, profileChanged } from './backend'
  import { info, type T, type Field } from './help'
  import Row from './Row.svelte'
  import FontSettings from './FontSettings.svelte'
  import HardwareInfo from './HardwareInfo.svelte'
  import type { Hardware, Estimate } from './contract'
  import Help from './Help.svelte'
  import Skills from './Skills.svelte'
  import { Library } from 'lucide-svelte'
  import HelpMe from './HelpMe.svelte'
  import Logging from './Logging.svelte'
  import About from './About.svelte'
  import AccessMode from './AccessMode.svelte'
  import ToolManager from './ToolManager.svelte'
  import Projector from './Projector.svelte'
  import ProfileSource from './ProfileSource.svelte'
  import PromptLibrary from './PromptLibrary.svelte'
  import { copy } from './markdown'

  let {
    t,
    chatId,
    chatTitle,
    ondiscard,
    onmodels,
    refresh,
    visible,
    locked,
    modelsPage,
    draft = $bindable(),
    saved,
    defaults,
    profiles = $bindable(),
    savedProfiles,
    toolNames,
    catalog,
    catalogRoot,
    catalogError,
    presets,
    onscan,
    status,
    stateName,
    trace,
    onsetup,
    busy,
    deferrable,
    onapply,
    oncancel,
    onunload,
    onerror,
    initial,
  }: {
    t: T
    chatId: string
    chatTitle: string
    ondiscard: () => void
    onmodels: () => void
    refresh: () => Promise<void>
    visible: boolean
    locked: boolean
    modelsPage: boolean
    draft: Settings
    saved: Settings
    defaults: Settings
    profiles: Profiles
    savedProfiles: Profiles
    toolNames: string[]
    catalog: Model[]
    catalogRoot?: string
    catalogError?: string
    presets: Record<string, Pick<Model, 'recommended' | 'context_train'>>
    onscan: (root: string, models: Model[]) => void
    status: Status
    trace: boolean
    stateName: string
    onsetup: () => void
    busy: boolean
    deferrable: boolean
    onapply: (load: boolean, selection: Settings, action?: 'chat' | 'stay' | 'leave') => void
    oncancel: () => void
    onunload: () => void
    onerror: (msg: string) => void
    initial: string
  } = $props()
  let closed = false
  let visit = 0
  let form: HTMLFormElement
  onMount(() => {
    const unsub = onDrag('drag-drop', (paths) => {
      if (
        closed ||
        !visible ||
        modelsPage ||
        busy ||
        !['model', 'agent'].includes(section) ||
        document.querySelector('dialog[open]')
      )
        return
      if (paths.length !== 1) {
        onerror(t('Перетащите одну папку', 'Drop a single folder'))
        return
      }
      if (section === 'model') update('models_root', paths[0], true)
      else {
        draft.workspace = paths[0]
        draft.policy = 'ask_each'
      }
    })
    return () => {
      closed = true
      unsub()
    }
  })
  let editor = $state<HTMLDetailsElement>()
  let restartDialog = $state<HTMLDialogElement>()
  let section = $state('chat')
  $effect(() => {
    section = visible ? initial : 'chat'
    if (!visible) {
      visit++
      query = ''
      scanError = undefined
      undo = {}
      workspaceCheck = undefined
      common = false
      scanningPath = undefined
      checking = false
      hardware = measured = undefined
      for (const modal of form.querySelectorAll<HTMLDialogElement>('dialog[open]')) modal.close()
    } else {
      for (const panel of form.querySelectorAll('aside, .model-detail')) panel.scrollTo(0, 0)
    }
  })
  $effect(() => {
    if (visible && !modelsPage && section) form.querySelector('.model-detail')?.scrollTo(0, 0)
  })
  let search = $state('')
  let byPreset = $derived(new Map(catalog.map((m) => [m.id, m])))
  let selected = $derived(byPreset.get(draft.preset))
  const metadata = (id: string) => byPreset.get(id) ?? presets[id]
  function presetName(id: string) {
    return modelName(byPreset.get(id), id)
  }
  let loaded = $derived(status.preset && (status.pid || status.state === 'ready') ? status.preset : '')
  let active = $derived(
    status.state === 'ready' &&
      status.preset === draft.preset &&
      status.engine === draft.engine &&
      !profileChanged(saved, draft),
  )
  let common = $state(false)
  let base = $derived({ ...defaults, ...profiles.common })
  let edit = $derived(common ? base : draft)
  let contextLimit = $derived(
    common ? 262144 : Math.min(metadata(draft.preset)?.context_train ?? 262144, 262144),
  )
  let overrides = $derived(profiles.overrides[draft.preset] ?? {})
  let count = $derived(Object.keys(overrides).length)
  function inherited(preset: string, common: Partial<Settings>) {
    return { ...defaults, ...common, ...metadata(preset)?.recommended }
  }
  function effective(preset = draft.preset): Settings {
    const { agent, policy, workspace } = draft
    return {
      ...inherited(preset, profiles.common),
      ...profiles.overrides[preset],
      preset,
      agent,
      policy,
      workspace,
    }
  }
  function update<K extends keyof Settings>(key: K, value: Settings[K], global = common) {
    if (global) profiles.common = { ...profiles.common, [key]: value }
    else profiles.overrides = { ...profiles.overrides, [draft.preset]: { ...overrides, [key]: value } }
    draft = effective()
  }
  function setVision(id: string, key: 'vision_mode' | 'projector_file', value: string) {
    setVisionOverride(profiles, defaults, catalog, id, key, value)
    draft = effective()
  }
  function reset(key?: keyof Settings) {
    const value = key ? { ...overrides } : {}
    if (key) delete value[key]
    if (key === 'threads') delete value.threads_auto
    const all = { ...profiles.overrides }
    if (Object.keys(value).length) all[draft.preset] = value
    else delete all[draft.preset]
    profiles.overrides = all
    draft = effective()
  }
  let undo = $state<Record<string, Partial<Settings>>>({})
  let resetDialog: HTMLDialogElement
  function resetAll() {
    undo[draft.preset] = $state.snapshot(overrides)
    reset()
    resetDialog.close()
  }
  function restoreProfile() {
    profiles.overrides[draft.preset] = { ...undo[draft.preset], ...overrides }
    delete undo[draft.preset]
    draft = effective()
  }
  const appearance = ['theme', 'chat_font_size', 'ui_font_size'] as const
  function restoreAppearance() {
    for (const key of appearance) {
      if (key in savedProfiles.common) Object.assign(profiles.common, { [key]: savedProfiles.common[key] })
      else delete profiles.common[key]
    }
    draft = effective()
  }
  let customTools = $derived(profiles.tools_catalog ?? [])
  function toggleTool(name: string) {
    const enabled = new Set(edit.tools)
    if (enabled.has(name)) enabled.delete(name)
    else enabled.add(name)
    update('tools', [...enabled])
  }
  function changeCatalog(tools: CustomTool[], removed?: string) {
    profiles.tools_catalog = tools
    if (removed) {
      for (const previous of Object.values(undo)) {
        if (previous.tools) previous.tools = previous.tools.filter((name) => name !== removed)
      }
      for (const profile of [profiles.common, ...Object.values(profiles.overrides)]) {
        if (profile.tools?.includes(removed)) profile.tools = profile.tools.filter((name) => name !== removed)
      }
      draft = effective()
    }
  }
  let scanningPath = $state<string>()
  const scanning = $derived(scanningPath === draft.models_root)
  let scanError = $state<{ root: string; message: string }>()
  let scanToken = 0
  let tabs = $derived([
    ['chat', t('Контекст и ответ', 'Context & reply'), MessageSquare],
    ['prompts', t('Инструкции и промпты', 'Instructions & prompts'), BookOpen],
    ['model', t('Папка моделей', 'Model folder'), Database],
    ['memory', t('Движок и память', 'Engine & memory'), Cpu],
    ['agent', t('Права и инструменты', 'Permissions & tools'), ShieldCheck],
    ['skills', t('Скиллы', 'Skills'), Library],
    ['view', t('Язык и оформление', 'Language & appearance'), Palette],
    ['metrics', t('Диагностика', 'Diagnostics'), Activity],
    ['logging', t('Журналы', 'Logs'), FileText],
    ['about', t('О приложении', 'About'), Info],
  ] as const)
  const groups = $derived<[string, string[]][]>([
    [t('Приложение', 'Application'), ['view', 'about']],
    [t('Модели и ответы', 'Models & replies'), ['chat', 'prompts', 'model', 'memory']],
    [t('Агент', 'Agent'), ['agent', 'skills']],
    [t('Поддержка', 'Support'), ['metrics', 'logging']],
  ])
  let query = $state('')
  const settingsKeys = resultKeys('aside button.match')
  const results = $derived.by(() => {
    const term = query.trim().toLowerCase()
    if (!term) return []
    const titles = tabs
      .filter(([id, label]) => {
        const extra =
          id === 'metrics' ? 'отчёт отчет поддержка report support' : id === 'about' ? 'версия version' : ''
        return (label + ' ' + extra).toLowerCase().includes(term)
      })
      .map(([section, label]) => ({ section, label, field: undefined }))
    return [...searchSettings(t, term), ...titles]
  })
  let hardware = $state<Hardware>()
  let measured = $state<Date>()
  let checking = $state(false)
  let estimate = $state<Estimate>()
  const planStates = $derived({
    cached: t('Сохранённый план', 'Cached plan'),
    unavailable: t('Недоступен', 'Unavailable'),
    none: t('Плана нет', 'No plan'),
    unconfirmed: t('Модель не подтверждена', 'Model unconfirmed'),
    busy: t('Сервер занят', 'Server busy'),
  })
  async function inspect() {
    if (closed || !visible || checking) return
    const here = visit
    checking = true
    try {
      const [result] = await Promise.all([
        api<Hardware>('hardware'),
        section === 'metrics' ? refresh() : undefined,
      ])
      if (!closed && here === visit) {
        hardware = result
        measured = new Date()
      }
    } catch (e) {
      if (!closed && here === visit) onerror(String(e))
    } finally {
      if (here === visit) checking = false
    }
  }
  $effect(() => {
    if (visible && (modelsPage || section === 'memory' || section === 'metrics')) {
      void Promise.resolve().then(inspect)
    }
  })
  let threads = $derived(hardware?.logical_cpus ?? defaults.threads)
  let cards = $derived(hardware?.gpus.filter((g) => g.cuda && !g.shared) ?? [])
  function selectedCard(id: string | null) {
    return id ? cards.find((g) => g.id === id) : cards.length === 1 ? cards[0] : undefined
  }
  let gpu = $derived(selectedCard(edit.gpu_id))
  let vramMax = $derived(gpu?.total_mib ?? 1048576)
  $effect(() => {
    estimate = undefined
    if (!visible) return
    const config = $state.snapshot(modelsPage ? draft : edit)
    const include = config.vision_mode !== 'off'
    const bytes = selected?.bytes
    const projector_bytes = include && selected ? projector(selected, config)?.bytes ?? 0 : 0
    const hw = hardware
    if (!hw || !bytes || config.engine === 'demo' || (!modelsPage && section !== 'memory')) return
    let stale = false
    const timer = setTimeout(
      () =>
        api<Estimate>('estimate_memory', { bytes, projector_bytes, settings: config, hardware: hw })
          .then((value) => {
            if (!stale) estimate = value
          })
          .catch((e) => {
            if (!stale) onerror(String(e))
          }),
      150,
    )
    return () => {
      stale = true
      clearTimeout(timer)
    }
  })
  function updateThreads(n: number, automatic = false) {
    update('threads', n)
    update('threads_auto', automatic)
  }
  function validate(value: Settings, preset?: string) {
    const model = preset ? metadata(preset) : undefined
    const issue = (section: string, field: Field, range: string) => ({
      preset,
      section,
      field,
      range,
      scope: preset ? presetName(preset) : t('Значения по умолчанию', 'Defaults'),
      label: info(t, field).label,
    })
    for (const [k, min, max, integer] of sampling) {
      const n = value[k]
      if (n != null && (!Number.isFinite(n) || n < min || n > max || (integer && !Number.isInteger(n))))
        return issue('chat', k, min + '–' + max)
    }
    if (new TextEncoder().encode(value.system).length > 65536)
      return issue('prompts', 'system_prompt', t('до 64 КиБ', 'up to 64 KiB'))

    const valid = (n: number | null, lo: number, hi: number) =>
      n != null && Number.isInteger(n) && n >= lo && n <= hi
    const limit = Math.min(model?.context_train ?? 262144, 262144)
    if (!valid(value.context, 512, limit)) return issue('chat', 'context', '512–' + limit)
    if (!valid(value.max_tokens, 1, value.context - 1))
      return issue('chat', 'max_tokens', '1–' + (value.context - 1))
    if (!valid(value.round_limit, 1, 128)) return issue('agent', 'round_limit', '1–128')
    if (!valid(value.threads, 1, threads)) return issue('memory', 'threads', '1–' + threads)
    const card = selectedCard(value.gpu_id)
    const vram = value.mode === 'hybrid' && value.engine !== 'demo' ? (card?.total_mib ?? 1048576) : 1048576
    if (value.ram_limit_mib != null && !valid(value.ram_limit_mib, 1, 1048576))
      return issue('memory', 'ram_limit_mib', '1–1048576')
    if (
      value.engine === 'bigmoe' &&
      value.ram_limit_mib != null &&
      value.ram_expert_mib != null &&
      value.ram_expert_mib >= value.ram_limit_mib
    )
      return issue('memory', 'bigmoe.ram_expert_mib', '0–' + (value.ram_limit_mib - 1))
    if (!valid(value.vram_target_mib, 1, vram)) return issue('memory', 'vram_target_mib', '1–' + vram)
    if (!valid(value.reserve_mib, 0, value.vram_target_mib - 1))
      return issue('memory', 'reserve_mib', '0–' + (value.vram_target_mib - 1))
    const budget = value.vram_target_mib - value.reserve_mib
    if (value.gpu_expert_mib != null && !valid(value.gpu_expert_mib, 0, budget))
      return issue('memory', 'bigmoe.gpu_expert_mib', '0–' + budget)
    if (value.ram_expert_mib != null && !valid(value.ram_expert_mib, 0, 131072))
      return issue('memory', 'bigmoe.ram_expert_mib', '0–131072')
    if (value.gpu_layers != null && !valid(value.gpu_layers, 0, 1000))
      return issue('memory', 'bigmoe.gpu_layers', '0–1000')
    if (!valid(value.idle_seconds, 0, 86400)) return issue('memory', 'idle_seconds', '0–86400')
    if (!Number.isFinite(value.temperature) || value.temperature < 0 || value.temperature > 2)
      return issue('chat', 'temperature', '0–2')
    if (value.engine !== 'demo' && !value.models_root.trim() && value.models_root !== saved.models_root)
      return issue('model', 'root', t('Выберите папку моделей', 'Choose a model folder'))
  }
  const sampling = [
    ['top_p', 0, 1, false],
    ['top_k', 0, 2147483647, true],
    ['min_p', 0, 1, false],
    ['presence_penalty', -2, 2, false],
    ['repeat_penalty', 0.001, 100, false],
    ['seed', -1, 4294967295, true],
  ] as const
  let problems = $derived.by(() => {
    const log = profiles.logging
    if (log) {
      for (const key of ['size_mib', 'files'] as const) {
        if (validLimit(key, log[key])) continue
        const field = `logging.${key}` as const
        return {
          section: 'logging',
          preset: undefined,
          field,
          scope: t('Журналы', 'Logs'),
          label: info(t, field).label,
          range: '1–' + logLimits[key],
        }
      }
    }
    const general = validate(base)
    if (general) return general
    // A rescan can hide a preset that still has unsaved changes.
    const ids = new Set([
      ...Object.keys(presets),
      ...catalog.map((m) => m.id),
      ...Object.keys(profiles.overrides),
      draft.preset,
    ])
    for (const id of ids) {
      const problem = validate(effective(id), id)
      if (problem) return problem
    }
  })
  // A mode change can hide a previously edited value. Keep its correction
  // available without switching engines or changing unrelated profile fields.
  const inactiveKeys = {
    vram_target_mib: 'vram_target_mib',
    reserve_mib: 'reserve_mib',
    ram_limit_mib: 'ram_limit_mib',
    threads: 'threads',
    'bigmoe.gpu_layers': 'gpu_layers',
    'bigmoe.gpu_expert_mib': 'gpu_expert_mib',
    'bigmoe.ram_expert_mib': 'ram_expert_mib',
  } as const
  let extra = $state<keyof typeof inactiveKeys>()
  const correctionScope = $derived([section, edit.engine, edit.mode, common, draft.preset].join('/'))
  $effect(() => {
    void correctionScope
    extra = undefined
  })
  function errorField(field: Field) {
    return form
      .querySelector<HTMLElement>('.model-detail [data-field="' + field + '"]')
      ?.closest('.field')
      ?.querySelector<HTMLInputElement | HTMLTextAreaElement>('input, textarea')
  }
  $effect(() => {
    if (!problems || !visible || (!modelsPage && problems.section !== section)) return
    if (
      problems.section !== 'logging' &&
      problems.section !== 'model' &&
      (problems.preset ? common || draft.preset !== problems.preset : !common)
    )
      return
    void extra
    const field = errorField(problems.field)
    if (!field) return
    field.setAttribute('aria-invalid', 'true')
    field.setAttribute('aria-errormessage', 'profile-issue')
    return () => {
      field.removeAttribute('aria-invalid')
      field.removeAttribute('aria-errormessage')
    }
  })
  function correct() {
    if (!problems) return
    const { preset, field, section: target } = problems
    if (modelsPage) {
      search = ''
      issuesOnly = false
    }
    return jump(target, field, { preset })
  }
  let selection = $derived(modelsPage ? draft : effective(saved.preset))
  let plan = $derived(
    changePlan(t, saved, selection, savedProfiles, profiles, deferrable, presetName, inherited),
  )
  const changed = $derived(plan.length > 0)
  let blocked = $derived(
    (busy && (!deferrable || !changed)) ||
      !!problems ||
      (modelsPage && draft.engine !== 'demo' && !selected?.available),
  )
  let review: HTMLDialogElement
  let leaving = $state(false)
  const accessChanged = $derived(
    saved.policy !== draft.policy ||
      saved.agent !== draft.agent ||
      saved.workspace !== draft.workspace ||
      (selection.policy !== 'ask_each' && selection.tools.some((name) => !saved.tools.includes(name))),
  )
  function showPlan(exit = false) {
    leaving = exit
    review.showModal()
    review.scrollTop = 0
    review.querySelector('.entries')?.scrollTo(0, 0)
  }
  export function confirmExit() {
    if (!changed) return false
    showPlan(true)
    return true
  }
  export function submit(action: 'chat' | 'stay' | 'leave' = 'chat') {
    if (!visible) return
    review.close()
    if (problems) void correct()
    else if (!blocked && (changed || modelsPage) && form.reportValidity()) onapply(false, selection, action)
  }
  export function applied() {
    undo = {}
    draft = effective()
  }
  let advanced = $state(false)
  onMount(() => {
    try {
      advanced = localStorage.getItem('advanced-generation') === 'true'
    } catch {
      /* Storage can be disabled by the webview. */
    }
  })
  function rememberAdvanced(open: boolean) {
    try {
      localStorage.setItem('advanced-generation', String(open))
    } catch {
      /* Keep the in-memory preference. */
    }
  }
  async function jump(target: string, field?: Field, row?: Pick<Change, 'preset'>) {
    review.close()
    query = ''
    if (row?.preset) {
      draft = effective(row.preset)
      common = false
    } else if (
      row &&
      field &&
      !['agent.enabled', 'agent.policy', 'agent.workspace', 'preset'].includes(field) &&
      ['memory', 'chat', 'prompts', 'agent'].includes(target)
    )
      common = true
    if (!modelsPage) section = target
    else if (editor && field !== 'preset') editor.open = true
    if (sampling.some(([key]) => key === field)) advanced = true
    await tick()
    const find = (key?: Field) => form.querySelector<HTMLElement>('.model-detail [data-field="' + key + '"]')
    if (field && !find(field) && Object.hasOwn(inactiveKeys, field)) {
      extra = field as keyof typeof inactiveKeys
      await tick()
    }
    const help =
      find(field === 'threads_auto' ? 'threads' : field) ??
      (target === 'memory' && field ? (find(field === 'gpu_id' ? 'mode' : 'engine') ?? find('engine')) : null)
    const group = help?.closest('.field, [role=group]')
    const control =
      field === 'skills.roots'
        ? group?.querySelector<HTMLElement>('input')
        : field === 'agent.policy'
          ? form.querySelector<HTMLElement>('.model-detail button.access')
          : field === 'agent.tool'
            ? form.querySelector<HTMLElement>('.manage input')
            : field === 'preset'
              ? form.querySelector<HTMLElement>('.list [aria-current]')
              : !field && target === 'prompts'
                ? form.querySelector<HTMLElement>('.library select')
                : (group?.querySelector<HTMLElement>(
                    '.control input, .control textarea, .control select, .control button:not(.help), input[type=checkbox]',
                  ) ?? help)
    const focus = control ?? form.querySelector<HTMLElement>('.model-detail')
    focus?.focus({ preventScroll: true })
    if (focus?.matches('.model-detail')) focus.scrollTop = 0
    else focus?.scrollIntoView({ block: 'center' })
  }
  let workspaceCheck = $state<{ path: string; ok: boolean }>()
  async function checkWorkspace() {
    const path = draft.workspace
    const here = visit
    if (!path) return
    workspaceCheck = undefined
    try {
      await api('check_workspace', { workspace: path })
      if (!closed && here === visit && draft.workspace === path) workspaceCheck = { path, ok: true }
    } catch {
      if (!closed && here === visit && draft.workspace === path) workspaceCheck = { path, ok: false }
    }
  }
  async function pick(key: 'workspace' | 'models_root') {
    const here = visit
    try {
      const before = draft[key]
      const path = await api<string | null>('pick_folder')
      if (path && !closed && here === visit && draft[key] === before) {
        if (key === 'workspace') {
          draft.workspace = path
          draft.policy = 'ask_each'
        } else update('models_root', path, true)
        if (key === 'models_root') await scan()
      }
    } catch (e) {
      if (!closed && here === visit) onerror(String(e))
    }
  }
  async function scan() {
    if (closed || !visible || !draft.models_root.trim()) return
    const token = ++scanToken
    scanError = undefined
    const here = visit
    const root = draft.models_root
    scanningPath = root
    try {
      const results = await api<Model[]>('scan_models', { root })
      if (closed || here !== visit || token !== scanToken || root !== draft.models_root) return
      onscan(root, results)
      draft = effective()
    } catch (e) {
      if (!closed && here === visit && token === scanToken && root === draft.models_root) {
        if (modelsPage) onerror(String(e))
        else scanError = { root, message: String(e) }
      }
    } finally {
      if (here === visit && token === scanToken) scanningPath = undefined
    }
  }
  function select(model: Model) {
    draft = effective(model.id)
    common = false
    if (modelsPage) form.querySelector('.model-detail')?.scrollTo(0, 0)
  }
  async function configureBigMoe() {
    if (editor) editor.open = true
    update('engine', 'bigmoe')
    await tick()
    const field = document
      .querySelector<HTMLElement>('.model-detail [data-field="engine"]')
      ?.closest('.field')
    field?.scrollIntoView({ block: 'center' })
    field?.querySelector<HTMLButtonElement>('.segment [aria-pressed=true]')?.focus()
  }
  function focusContext() {
    if (editor) editor.open = true
    const input = document
      .querySelector<HTMLInputElement>('.model-detail [data-field="context"]')
      ?.closest('.field')
      ?.querySelector('input')
    input?.scrollIntoView({ block: 'center' })
    input?.focus()
    input?.select()
  }
  let localized = $derived(t('МиБ', 'MiB'))
  let order = $state('default')
  let issuesOnly = $state(false)
  let filtered = $derived.by(() => {
    const term = search.trim().toLowerCase()
    const matches = catalog.filter(
      (m) =>
        (!issuesOnly || !m.available || m.problem) &&
        (modelName(m, m.id) + ' ' + m.name + ' ' + m.id + ' ' + m.path).toLowerCase().includes(term),
    )
    if (order === 'small') matches.sort((a, b) => a.bytes - b.bytes)
    if (order === 'large') matches.sort((a, b) => b.bytes - a.bytes)
    return matches
  })
</script>

{#snippet choices(options: [string, string][], value: string, set: (key: any) => void)}
  <div class="segment">
    {#each options as [key, label]}
      <button type="button" aria-pressed={key === value} onclick={() => set(key)}>{label}</button>
    {/each}
  </div>
{/snippet}
{#snippet pathField(key: 'models_root' | 'workspace')}
  <Row
    {t}
    field={key === 'models_root' ? 'root' : 'agent.workspace'}
    value={draft[key]}
    wide
    description
    details={t(
      'Перетащите папку сюда или вставьте абсолютный путь.',
      'Drop a folder here or paste an absolute path.',
    )}
  >
    <input
      type="text"
      class="grow"
      onkeydown={(e) => {
        if (e.key !== 'Enter' || e.isComposing) return
        e.preventDefault()
        if (!e.repeat && (key === 'workspace' || !scanning))
          void (key === 'models_root' ? scan() : checkWorkspace())
      }}
      placeholder={t('Абсолютный путь', 'Absolute path')}
      value={draft[key] ?? ''}
      oninput={(e) => {
        if (key === 'workspace') {
          workspaceCheck = undefined
          draft.workspace = e.currentTarget.value || null
          draft.policy = 'ask_each'
        } else update('models_root', e.currentTarget.value, true)
      }}
    />
    <button type="button" onclick={() => pick(key)}><FolderOpen />{t('Выбрать', 'Browse')}</button>
    {#if key === 'workspace' && workspaceCheck && workspaceCheck.path === draft.workspace}
      <span role="status" class:error={!workspaceCheck.ok}
        >{workspaceCheck.ok
          ? t('Папка доступна', 'Folder available')
          : t('Укажите доступную папку проекта.', 'Choose an accessible project folder.')}</span
      >
    {/if}
  </Row>
{/snippet}
{#snippet metrics()}
  <button type="button" disabled={checking} onclick={inspect}
    ><RotateCw />{t('Обновить показатели', 'Refresh readings')}</button
  >
  {#if measured}
    <time class="sub" datetime={measured.toISOString()}
      >{t('Замер', 'Measured')} · {measured.toLocaleTimeString(t('ru', 'en'))}</time
    >
  {/if}
  {#if status.state === 'empty' || status.state === 'stopped'}
    <div class="metric">
      {stateName}
      <button type="button" onclick={onmodels}
        >{t('Выбрать и загрузить модель', 'Choose and load a model')}</button
      >
    </div>
  {/if}
  <HardwareInfo {t} hw={hardware} />
  {#if status.state !== 'empty' && status.state !== 'stopped'}
    {#each [[t('Состояние', 'State'), stateName], [t('Движок', 'Engine'), status.engine ? engineName(status.engine, t) : '—'], [t('Версия', 'Version'), status.version], ['PID', status.pid], [t('Порт', 'Port'), status.port], [t('Модель', 'Model'), status.preset], [t('Контекст', 'Context'), status.n_ctx], ['RAM · RSS', memory(status.ram_mib, t)], ...(status.ram_limit_mib ? [[t('RAM группы сервера', 'Server group RAM'), memory(status.ram_charged_mib, t) + ' / ' + memory(status.ram_limit_mib, t)]] : []), ['VRAM', memory(status.vram_mib, t)], [t('Пик VRAM', 'VRAM peak'), memory(status.peak_vram_mib, t)]] as pair}
      <div class="metric"><span class="sub">{pair[0]}</span><span class="mono">{pair[1] ?? '—'}</span></div>
    {/each}
    <details class="sub">
      <summary>{t('Код состояния', 'State code')}</summary><code>{status.state}</code>
    </details>
  {/if}
  {#if status.engine === 'bigmoe'}
    <div class="metric">
      <span class="sub">{t('Подгрузка экспертов', 'Expert streaming')}</span>
      <strong
        >{status.streaming == null
          ? '—'
          : status.streaming
            ? t('Включена', 'Enabled')
            : t('Выключена', 'Disabled')}</strong
      >
    </div>
    <p class="sub">
      {t(
        'Фактический режим загрузки весов. SSE передаёт части ответа в чат независимо от этого режима.',
        'This is the actual weight loading mode. SSE delivers the reply to chat independently of this setting.',
      )}
    </p>
    {#if status.mode === 'auto' && status.plan}
      {@const plan = status.plan}
      <div class="metric">
        <span class="sub">{t('План «Авто»', 'Auto plan')}</span>
        <strong>{planStates[plan.state] ?? '—'}</strong>
      </div>
      {#if plan.state === 'cached'}
        {#each [[t('Режим по плану', 'Planned regime'), plan.regime], [t('Слои GPU', 'GPU layers'), plan.gpu_layers], [t('Кэш экспертов в RAM', 'RAM expert cache'), plan.ram_expert_mib == null ? null : memory(plan.ram_expert_mib, t)], [t('Кэш экспертов на GPU', 'GPU expert cache'), plan.gpu_expert_mib == null ? null : memory(plan.gpu_expert_mib, t)]] as pair}
          {#if pair[1] != null}
            <div class="metric"><span class="sub">{pair[0]}</span><span class="mono">{pair[1]}</span></div>
          {/if}
        {/each}
        {#if plan.streaming_declined}
          <p class="sub">
            {t('Планировщик отклонил подгрузку экспертов.', 'The planner declined expert streaming.')}
            {plan.decline_reason ?? ''}
          </p>
        {/if}
      {/if}
    {/if}
  {/if}
{/snippet}

{#snippet scope()}
  <div class="scope panel">
    <div class="row scope-controls" role="group" aria-label={t('Профиль', 'Profile')}>
      {@render choices(
        [
          ['model', t('Профиль модели', 'Model profile')],
          ['common', t('Значения по умолчанию', 'Defaults')],
        ],
        common ? 'common' : 'model',
        (v) => (common = v === 'common'),
      )}
      {#if !modelsPage && !common}
        <select
          class="grow"
          aria-label={t('Модель', 'Model')}
          value={draft.preset}
          onchange={(e) => {
            const model = catalog.find((m) => m.id === e.currentTarget.value)
            if (model) select(model)
          }}
        >
          {#if !selected}<option value={draft.preset}>{presetName(draft.preset)}</option>{/if}
          {#each catalog as m}<option value={m.id} disabled={!m.available}>{modelName(m, m.id)}</option
            >{/each}
        </select>
        <Help {t} field="preset" current={draft.preset} />
      {/if}
      {#if !common && count}
        <button
          type="button"
          class="plain"
          onclick={() => resetDialog.showModal()}
          title={t('Убрать все индивидуальные настройки модели', 'Clear all overrides for this model')}
          ><RotateCw />{t('Сбросить весь профиль', 'Reset entire profile')} · {count}</button
        >
      {/if}
      {#if !common && undo[draft.preset]}
        <button type="button" class="plain" onclick={restoreProfile}
          >{t('Вернуть профиль', 'Restore profile')}</button
        >
      {/if}
    </div>
    <p class="sub">
      {#if common}
        {t(
          'Действуют для полей без собственных настроек модели.',
          'Used when the model has no recommendation or override.',
        )}
      {:else}
        {t('Во всех чатах с этой моделью', 'All chats using this model')}
        {#if !modelsPage && draft.preset !== saved.preset}
          · {t('В этом чате останется', 'This chat keeps')} {presetName(saved.preset)}
        {/if}
      {/if}
    </p>
  </div>
{/snippet}
{#snippet source(setting: keyof Settings, field: Field)}
  <ProfileSource
    {t}
    {profiles}
    {base}
    model={metadata(draft.preset)}
    preset={draft.preset}
    {common}
    {setting}
    {field}
    reset={() => reset(setting)}
  />
{/snippet}
{#snippet tools()}
  <Row {t} field="round_limit" value={edit.round_limit} description>
    <input
      type="number"
      min="1"
      max="128"
      required
      value={edit.round_limit}
      oninput={(e) => update('round_limit', e.currentTarget.valueAsNumber)}
    />
    {@render source('round_limit', 'round_limit')}
  </Row>
  <h3>
    {t('Инструменты агента', 'Agent tools')} · {edit.tools.length} / {toolNames.length + customTools.length}
  </h3>
  {@render source('tools', 'agent.tool')}
  <ToolManager
    {t}
    settings={{ ...edit, workspace: draft.workspace, policy: draft.policy, agent: draft.agent }}
    builtins={toolNames}
    catalog={customTools}
    toggle={toggleTool}
    change={changeCatalog}
  />
{/snippet}
{#snippet prompts()}
  <Row {t} field="system_prompt" value={edit.system} wide>
    <textarea
      rows="5"
      value={edit.system}
      oninput={(e) => update('system', e.currentTarget.value)}
      placeholder={t(
        'Например, отвечай кратко и приводи примеры.',
        'For example, be concise and include examples.',
      )}
    ></textarea>
    {@render source('system', 'system_prompt')}
  </Row>
  <PromptLibrary
    {t}
    saved={savedProfiles.prompts}
    bind:profiles
    text={edit.system}
    apply={(v) => update('system', v)}
  />
{/snippet}
{#snippet contextFields()}
  <Row
    {t}
    field="context"
    value={edit.context}
    details={t('В токенах. Применяется при загрузке модели.', 'In tokens. Applies on model load.')}
  >
    <input
      type="number"
      min="512"
      max={contextLimit}
      required
      value={edit.context}
      oninput={(e) => update('context', e.currentTarget.valueAsNumber)}
    />
    {t('токенов', 'tokens')}
    <div class="quick">
      {#each [4, 8, 16, 32, 64, 128] as k}
        <button
          type="button"
          class="plain"
          class:current={edit.context === k * 1024}
          disabled={k * 1024 > contextLimit}
          title={k * 1024 > contextLimit
            ? t('Больше доступного контекста', 'Exceeds available context')
            : String(k * 1024)}
          onclick={() => update('context', k * 1024)}>{k}K</button
        >
      {/each}
    </div>
    {@render source('context', 'context')}
    {#if common}
      {@const id = selection.preset}
      {@const custom = profiles.overrides[id]?.context != null}
      {@const recommended = metadata(id)?.recommended?.context != null}
      <div class="outcome sub">
        {t('Для', 'For')}
        {presetName(id)} · <strong>{selection.context || '—'}</strong>
        · {custom
          ? t('Своё значение', 'Custom')
          : recommended
            ? t('Из настроек модели', 'Model recommendation')
            : t('По умолчанию', 'Default')}
        <button
          type="button"
          class="plain"
          onclick={() => {
            draft = effective(id)
            common = false
            tick().then(focusContext)
          }}>{t('Изменить для', 'Edit for')} {presetName(id)}</button
        >
      </div>
    {/if}
  </Row>
  <Row {t} field="max_tokens" value={edit.max_tokens}>
    <input
      type="number"
      min="1"
      max={edit.context - 1}
      required
      value={edit.max_tokens}
      oninput={(e) => update('max_tokens', e.currentTarget.valueAsNumber)}
    />
    {t('токенов', 'tokens')}
    {@render source('max_tokens', 'max_tokens')}
  </Row>
  {#if edit.context > edit.max_tokens}
    <div class="note sub">
      {t(
        'Чем длиннее ответ, тем меньше места для истории и запроса.',
        'Longer replies leave less space for history and input.',
      )}
      <div class="split"><span></span><i style:width={(100 * edit.max_tokens) / edit.context + '%'}></i></div>
      {t('История, запрос и инструменты', 'History, input & tools')} ≤ {edit.context - edit.max_tokens} · {t(
        'Резерв ответа',
        'Response reserve',
      )}
      {edit.max_tokens}
      {#if !common && selected?.context_train}<br />{t('Контекст обучения', 'Training context')}
        {selected.context_train}{/if}
      {#if !common && status.preset === draft.preset && status.n_ctx}
        · {t('Загружено', 'Loaded')} {status.n_ctx}{/if}
      {#if !common && selected?.context_train && edit.context > selected.context_train}<p class="error">
          {t(
            'Уменьшите окно до размера контекста обучения.',
            'Reduce this window to the training context limit.',
          )}
        </p>{/if}
    </div>
  {/if}
{/snippet}
{#snippet samplingFields()}
  <h3>{t('Генерация ответа', 'Response generation')}</h3>
  <Row {t} field="temperature" value={edit.temperature}>
    <input
      type="number"
      min="0"
      max="2"
      step="any"
      required
      value={edit.temperature}
      oninput={(e) => update('temperature', e.currentTarget.valueAsNumber)}
    />
    <input
      type="range"
      min="0"
      max="2"
      step="0.01"
      value={edit.temperature}
      oninput={(e) => update('temperature', e.currentTarget.valueAsNumber)}
    />
    {@render source('temperature', 'temperature')}
  </Row>
  <Row {t} field="reasoning" value={edit.thinking}>
    {@render choices(
      [
        ['false', t('Выкл.', 'Off')],
        ['true', t('Вкл.', 'On')],
      ],
      String(edit.thinking),
      (v) => update('thinking', v === 'true'),
    )}
    {@render source('thinking', 'reasoning')}
  </Row>
  <details class="advanced" bind:open={advanced} ontoggle={(e) => rememberAdvanced(e.currentTarget.open)}>
    <summary>{t('Дополнительные параметры генерации', 'Advanced generation settings')}</summary>
    <p class="note sub">
      {t(
        'Пустое поле оставляет выбор движку. Ноль передаётся явно.',
        'An empty field leaves the choice to the engine. Zero is passed explicitly.',
      )}
    </p>
    {#each sampling as [k, min, max, integer]}
      <Row {t} field={k} value={edit[k]}>
        <input
          type="number"
          {min}
          {max}
          step={integer ? 1 : 'any'}
          placeholder={t('Авто', 'Auto')}
          value={edit[k] ?? ''}
          oninput={(e) => update(k, e.currentTarget.value === '' ? null : e.currentTarget.valueAsNumber)}
        />
        <code class="sub">{k}</code>
        {@render source(k, k)}
      </Row>
    {/each}
  </details>
{/snippet}
{#snippet limitHint(value: number | null, expected: number | null | undefined)}
  {#if value != null && Number.isFinite(value)}
    <span class="sub"
      >≈ {(value / 1024).toLocaleString(t('ru', 'en'), { maximumFractionDigits: 4 })} {t('ГиБ', 'GiB')}</span
    >
  {/if}
  {#if expected != null}
    <span class="sub">{t('Оценка', 'Estimate')} · {memory(expected, t)}</span>
  {/if}
  {#if value && value > 0 && (value < 1024 || (expected != null && value < expected))}
    <span class="error" role="status">
      {value < 1024
        ? t('Проверьте единицы. Введено меньше 1 ГиБ.', 'Check units. The limit is below 1 GiB.')
        : t('Лимит ниже оценки расхода памяти.', 'Limit is below estimated usage.')}
    </span>
  {/if}
{/snippet}
{#snippet engineFields()}
  {#if extra}
    {@const key = inactiveKeys[extra]}
    <Row
      {t}
      field={extra}
      value={edit[key]}
      description
      details={key === 'vram_target_mib'
        ? t('Цель в МиБ действует в режиме «Гибрид».', 'Target in MiB applies in Hybrid mode.')
        : t('Сохранённое значение для другого режима.', 'Stored value for another mode.')}
    >
      <input
        type="number"
        value={edit[key] ?? ''}
        oninput={(event) => {
          const input = event.currentTarget
          if (key === 'threads') updateThreads(input.valueAsNumber)
          else if (key === 'vram_target_mib' || key === 'reserve_mib') update(key, input.valueAsNumber)
          else update(key, input.value === '' ? null : input.valueAsNumber)
        }}
      />
      {#if key.endsWith('_mib')}{localized}{/if}
      {@render source(key, extra)}
    </Row>
  {/if}
  <Row {t} field="engine" value={engineName(edit.engine, t)}>
    {@render choices(
      ['native', 'bigmoe', 'demo'].map((id) => [id, engineName(id, t)]),
      edit.engine,
      (v) => update('engine', v),
    )}
    {@render source('engine', 'engine')}
  </Row>
  {#if edit.engine === 'demo'}
    <p class="note sub">
      {t(
        'Демо отвечает по сценарию. Без папки проекта используется виртуальный пример.txt. При выборе папки агент работает с реальным файлом.',
        'Demo uses scripted replies. With no project folder, пример.txt is virtual. Choosing a folder enables real file operations.',
      )}
    </p>
  {:else}
    <Row {t} field="mode" value={modeName(edit.mode, t)}>
      {@render choices(
        ['cpu', 'hybrid', 'auto'].map((id) => [id, modeName(id, t)]),
        edit.mode,
        (v) => update('mode', v),
      )}
      {@render source('mode', 'mode')}
    </Row>
    {#if edit.mode !== 'cpu'}
      <Row {t} field="gpu_id" value={gpu?.name ?? edit.gpu_id}>
        <select
          class="grow"
          value={edit.gpu_id ?? ''}
          onchange={(e) => update('gpu_id', e.currentTarget.value || null)}
        >
          <option value=""
            >{cards.length === 1
              ? cards[0].name + ' · ' + t('Авто', 'Auto')
              : t('Выберите GPU', 'Choose GPU')}</option
          >
          {#each cards as card, index}
            <option value={card.id}
              >{index + 1} · {card.name} · {memory(card.free_mib, t)} / {memory(card.total_mib, t)}</option
            >
          {/each}
          {#if edit.gpu_id && !gpu}<option value={edit.gpu_id}
              >{t('Недоступна', 'Unavailable')} · {edit.gpu_id}</option
            >{/if}
        </select>
        {@render source('gpu_id', 'gpu_id')}
      </Row>
    {/if}
    <Row {t} field="ram_limit_mib" value={edit.ram_limit_mib ?? t('Без лимита', 'Unlimited')} description>
      <input
        type="number"
        min="1"
        max="1048576"
        placeholder={t('Без лимита', 'Unlimited')}
        value={edit.ram_limit_mib ?? ''}
        oninput={(e) =>
          update('ram_limit_mib', e.currentTarget.value === '' ? null : e.currentTarget.valueAsNumber)}
      />
      {localized}
      {@render limitHint(edit.ram_limit_mib, estimate?.ram_mib)}
      <div class="quick">
        {#each [4, 8, 16, 24, 32, 48, 64] as gib}
          {#if !hardware?.ram_total_mib || gib * 1024 <= hardware.ram_total_mib}
            <button
              type="button"
              class="plain"
              class:current={edit.ram_limit_mib === gib * 1024}
              onclick={() => update('ram_limit_mib', gib * 1024)}>{gib} {t('ГиБ', 'GiB')}</button
            >
          {/if}
        {/each}
      </div>
      {@render source('ram_limit_mib', 'ram_limit_mib')}
    </Row>
    {#if edit.ram_limit_mib != null}
      <p class="note sub">
        {t(
          'Swap сервера отключён. Для чтения экспертов с SSD выберите BigMoeOnEdge и режим «Авто» или «Поток экспертов». Слишком низкий лимит может остановить сервер.',
          'Server swap is disabled. To stream experts from SSD, use BigMoeOnEdge with Auto or Stream experts. Too low a limit can stop the server.',
        )}
      </p>
    {/if}
    {#if edit.mode === 'hybrid'}
      <Row
        {t}
        field="vram_target_mib"
        value={memory(edit.vram_target_mib, t)}
        details={t(
          'Цель для всего процесса. Проверьте пик после загрузки.',
          'Target for the whole process. Check peak allocation after loading.',
        )}
      >
        <input
          type="number"
          min="1"
          max={vramMax}
          required
          value={edit.vram_target_mib}
          oninput={(e) => update('vram_target_mib', e.currentTarget.valueAsNumber)}
        />
        {localized}
        {@render limitHint(edit.vram_target_mib, estimate?.vram_mib)}
        <div class="quick">
          {#each [4, 8, 10, 12, 16] as gib}
            <button
              type="button"
              class="plain"
              disabled={gib * 1024 > vramMax}
              class:current={edit.vram_target_mib === gib * 1024}
              onclick={() => update('vram_target_mib', gib * 1024)}>{gib} {t('ГиБ', 'GiB')}</button
            >
          {/each}
        </div>
        {@render source('vram_target_mib', 'vram_target_mib')}
      </Row>
    {:else if edit.mode === 'auto'}
      <p class="note sub">
        {t(
          'Автоматическое размещение может занять больше памяти, чем задано для гибрида.',
          'Automatic placement may exceed the hybrid memory target.',
        )}
      </p>
    {/if}
    {#if edit.mode !== 'cpu'}
      <Row {t} field="reserve_mib" value={edit.reserve_mib}>
        <input
          type="number"
          min="0"
          max={edit.vram_target_mib - 1}
          required
          value={edit.reserve_mib}
          oninput={(e) => update('reserve_mib', e.currentTarget.valueAsNumber)}
        />{localized}
        {@render source('reserve_mib', 'reserve_mib')}
      </Row>
    {/if}
    <Row {t} field="threads" value={edit.threads}>
      <input
        type="number"
        min="1"
        max={threads}
        required
        value={edit.threads}
        oninput={(e) => updateThreads(e.currentTarget.valueAsNumber)}
      /><span class="sub">1–{threads}</span>
      <button
        type="button"
        class:primary={!!edit.threads_auto}
        aria-pressed={!!edit.threads_auto}
        onclick={() => updateThreads(threads, true)}>{t('Авто', 'Auto')} · {threads}</button
      >
      <Help {t} field="threads_auto" current={String(threads)} />
      {@render source('threads', 'threads')}
    </Row>
    {#if !modelsPage}<HardwareInfo {t} {estimate} />{/if}
    {#if edit.engine === 'bigmoe'}
      {#if edit.mode === 'auto'}
        <p class="note sub">
          {t(
            'Число слоёв на GPU и поток экспертов определяет планировщик.',
            'The planner chooses GPU layers and expert streaming.',
          )}
        </p>
      {:else}
        <Row {t} field="bigmoe.expert_streaming" value={edit.moe_stream}>
          {@render choices(
            [
              ['false', t('Обычный режим', 'Standard')],
              ['true', t('Поток экспертов', 'Stream experts')],
            ],
            String(edit.moe_stream),
            (v) => update('moe_stream', v === 'true'),
          )}
          {@render source('moe_stream', 'bigmoe.expert_streaming')}
        </Row>
      {/if}
      {#each edit.mode === 'hybrid' ? ['gpu_layers', 'gpu_expert_mib', 'ram_expert_mib'] : edit.mode === 'cpu' ? ['ram_expert_mib'] : ['gpu_expert_mib', 'ram_expert_mib'] as key}
        {@const k = key as 'gpu_layers' | 'gpu_expert_mib' | 'ram_expert_mib'}
        {@const max =
          k === 'gpu_layers'
            ? 1000
            : k === 'gpu_expert_mib'
              ? edit.vram_target_mib - edit.reserve_mib
              : 131072}
        {@const field = ('bigmoe.' + k) as Field}
        <Row {t} {field} value={edit[k]}>
          <input
            type="number"
            min="0"
            {max}
            placeholder={k === 'gpu_layers' ? '1' : t('Авто', 'Auto')}
            value={edit[k] ?? ''}
            oninput={(e) => update(k, e.currentTarget.value === '' ? null : e.currentTarget.valueAsNumber)}
          />
          {k === 'gpu_layers' ? '' : localized}
          {@render source(k, field)}
        </Row>
      {/each}
    {/if}
    {#if modelsPage && edit.mode === 'hybrid'}
      <div class="panel stats">
        <div><span class="sub">{t('Цель VRAM', 'VRAM target')}</span>{memory(edit.vram_target_mib, t)}</div>
        <div>
          <span class="sub">{t('За вычетом резерва', 'Target less reserve')}</span>{memory(
            edit.vram_target_mib - edit.reserve_mib,
            t,
          )}
        </div>
        <div>
          <span class="sub">{t('Пик процесса', 'Process peak')}</span>{active
            ? memory(status.peak_vram_mib, t)
            : '—'}
        </div>
      </div>
    {/if}
  {/if}
{/snippet}
{#snippet permissions()}
  <button
    type="button"
    class="permissions"
    onclick={() => jump('agent', modelsPage ? 'agent.tool' : 'agent.policy')}
  >
    <ShieldCheck />
    <span class="grow">
      <b title={(chatTitle || chatId) + ' · ' + (draft.workspace || t('Без папки', 'No folder'))}
        >{chatTitle || chatId} · {draft.workspace || t('Без папки', 'No folder')}</b
      >
      {draft.agent ? t('Агент включён', 'Agent on') : t('Агент выключен', 'Agent off')}
      · {policyName(t, saved.policy)}{saved.policy !== draft.policy
        ? ' → ' + policyName(t, draft.policy)
        : ''}
      {#if draft.workspace !== saved.workspace}
        · {t('Сохранённые разрешения сбросятся', 'Saved grants will be cleared')}{/if}
      {#if draft.policy === 'host'}
        · {t('Файлы компьютера и сеть. Рискованные действия требуют подтверждения.', 'Computer files and network. Risky actions need confirmation.')}
      {:else if draft.policy === 'full'}
        · {t('Все включённые инструменты без подтверждения', 'All enabled tools without confirmation')}{/if}
    </span>
  </button>
{/snippet}
<form
  id="profile-form"
  novalidate
  bind:this={form}
  hidden={!visible}
  inert={!visible || locked}
  onsubmit={(e) => e.preventDefault()}
>
  <div class="profile" class:models={modelsPage}>
    <aside>
      {#if modelsPage}
        <div class="row find">
          <label class="search grow"
            ><Search /><input
              placeholder={t('Поиск модели', 'Search models')}
              type="search"
              bind:value={search}
              aria-label={t('Поиск модели', 'Search models')}
              onkeydown={searchKeys}
            /></label
          >
          <button
            type="button"
            class="icon"
            title={t('Обновить', 'Refresh')}
            aria-label={t('Обновить', 'Refresh')}
            disabled={scanning}
            onclick={scan}><RotateCw class={scanning ? 'spin' : ''} /></button
          >
        </div>
        <details class="filters sub">
          <summary
            >{t('Сортировка и фильтр', 'Sort and filter')}{issuesOnly || order !== 'default'
              ? ' ✓'
              : ''}</summary
          >
          <select aria-label={t('Сортировка моделей', 'Model order')} bind:value={order}>
            <option value="default">{t('Как в каталоге', 'Catalog order')}</option>
            <option value="small">{t('Сначала маленькие', 'Smallest first')}</option>
            <option value="large">{t('Сначала большие', 'Largest first')}</option>
          </select>
          <label class="row"
            ><input type="checkbox" bind:checked={issuesOnly} />{t(
              'Только с ошибками',
              'With issues only',
            )}</label
          >
        </details>
        <div class="list">
          <div class="eyebrow">{t('Пресеты', 'Presets')} · {filtered.length}</div>
          {#each filtered as model}
            <button
              type="button"
              title={model.path}
              data-result
              onkeydown={searchKeys}
              aria-current={draft.preset === model.id ? 'true' : undefined}
              class:chosen={draft.preset === model.id}
              onclick={() => select(model)}
            >
              {#if model.available}<Box />{:else}<TriangleAlert />{/if}
              <span class="grow">
                <strong>{modelName(model, model.id)}</strong>
                {#if model.projector}<small>{t('Изображения · Кадры видео','Images · Video frames')}</small>{/if}
                {#if saved.preset === model.id}<small>{t('В этом чате', 'In this chat')}</small>{/if}
                {#if status.state === 'ready' && loaded === model.id}<small>{t('Загружена', 'Loaded')}</small
                  >{/if}
                <span class="sub"
                  >{memory(model.bytes / 1048576, t)} · {t('Контекст', 'Context')}
                  {effective(model.id).context || '—'}</span
                >
                {#if Object.keys(profiles.overrides[model.id] ?? {}).length}<small
                    >{t('Свой профиль', 'Customized')}</small
                  >{/if}
              </span>
            </button>
          {:else}
            {#if catalog.length}
              <p role="status">{t('Совпадений нет', 'No matches')}</p>
              <button
                type="button"
                onclick={() => {
                  search = ''
                  issuesOnly = false
                  form.querySelector<HTMLInputElement>('.find input')?.focus()
                }}>{t('Очистить поиск', 'Clear search')}</button
              >
            {:else}
              <p class="sub">
                {t(
                  'Модели не найдены. Проверьте папку в настройках.',
                  'No models found. Check the folder in Settings.',
                )}
              </p>
            {/if}
          {/each}
        </div>
      {:else}
        <label class="search settings-search">
          <Search />
          <input
            type="search"
            aria-label={t('Поиск настроек', 'Search settings')}
            placeholder={t('Поиск настроек', 'Search settings')}
            bind:value={query}
            onkeydown={(e) => {
              if (e.key === 'Escape' && query) {
                e.preventDefault()
                query = ''
              } else settingsKeys(e)
            }}
          />
        </label>
        {#if query.trim()}
          {#each results as result}
            <button
              type="button"
              class="match"
              onkeydown={settingsKeys}
              onclick={() => {
                query = ''
                void jump(result.section, result.field)
              }}
            >
              <span
                >{result.label}
                {#if result.field}<small>{tabs.find(([id]) => id === result.section)?.[1]}</small>{/if}
              </span>
            </button>
          {:else}
            <p class="sub" role="status">{t('Совпадений нет', 'No matches')}</p>
          {/each}
        {:else}
          {#each groups as [title, ids]}
            <div class="group-title">{title}</div>
            {#each tabs.filter(([id]) => ids.includes(id)) as [key, label, Icon]}
              <button
                type="button"
                aria-current={section === key ? 'page' : undefined}
                class:chosen={section === key}
                onclick={() => (section = key)}><Icon />{label}</button
              >
            {/each}
          {/each}
        {/if}
      {/if}
    </aside>
    <div class="body">
      <div class="model-detail" tabindex="-1" class:appearance={section === 'view' && !modelsPage}>
        {#if modelsPage}
          <h1>{modelName(selected, draft.preset)}</h1>
          {#if selected}
            <div class="sub">
              {selected.architecture} · {t('Файлов', 'Files')}
              {selected.parts} · {memory(selected.bytes / 1048576, t)}
              · {selected.projector ? t('Текст · Изображения · Кадры видео','Text · Images · Video frames') : t('Текст','Text')}
              {selected.experts ? ' · ' + selected.experts + ' ' + t('экспертов', 'experts') : ''}
            </div>
            <details class="file-path sub">
              <summary>{t('Путь к файлу', 'File path')}</summary>
              <div class="row path sub">
                <code class="grow">{selected.path}</code>
                <button
                  type="button"
                  class="icon"
                  title={t('Скопировать путь', 'Copy path')}
                  aria-label={t('Скопировать путь', 'Copy path')}
                  onclick={() => copy(selected?.path ?? '')}><Copy /></button
                >
              </div>
            </details>
            {#if selected.projector || draft.projector_file}
              <Projector {t} model={selected} config={draft} {status} change={(key,value) => setVision(draft.preset,key,value)} />
            {/if}
            {#if selected.problem}<p class="error">{selected.problem}</p>{/if}
          {:else}
            <p class="sub">{t('Выберите доступный пресет', 'Select an available preset')}</p>
          {/if}
          <div class="model-summary">
            <strong
              >{engineName(draft.engine, t)} · {modeName(draft.mode, t)} · {t('Контекст', 'Context')}
              {draft.context || '—'}</strong
            >
            {#if draft.engine !== 'demo'}
              <div class="sub">
                {t('Свободно', 'Available')} · RAM {memory(hardware?.ram_available_mib, t)} · VRAM {memory(
                  selectedCard(draft.gpu_id)?.free_mib,
                  t,
                )}
                {#if measured && hardware}
                  · {t('Замер системы', 'System reading')} {measured.toLocaleTimeString(t('ru', 'en'))}{/if}
              </div>
              <HardwareInfo {t} {estimate} />
              {#if modelsPage && !common && selected?.available && estimate && (estimate.warnings.includes('ram_low') || estimate.budget_mib == null)}
                <div class="memory-options">
                  {#if estimate.warnings.includes('ram_low')}
                    <span class="sub">
                      {selected.experts
                        ? t(
                            'Для MoE проверьте поддержку потока экспертов в BigMoeOnEdge.',
                            'For MoE, check expert streaming support in BigMoeOnEdge.',
                          )
                        : t(
                            'Перед загрузкой проверьте совместимость модели с BigMoeOnEdge.',
                            'Check model compatibility with BigMoeOnEdge before loading.',
                          )}
                    </span>
                    {#if edit.engine !== 'bigmoe'}
                      <button type="button" onclick={configureBigMoe}
                        >{t('Настроить BigMoeOnEdge', 'Configure BigMoeOnEdge')}</button
                      >
                    {/if}
                    <button type="button" onclick={focusContext}
                      >{t('Уменьшить контекст', 'Reduce context')}</button
                    >
                    <button
                      type="button"
                      onclick={() => document.querySelector<HTMLInputElement>('.find input')?.focus()}
                      >{t('Выбрать другую модель', 'Choose another model')}</button
                    >
                  {/if}
                  <button type="button" disabled={checking} onclick={inspect}
                    >{t('Повторить замер', 'Measure again')}</button
                  >
                </div>
              {/if}
            {/if}
          </div>
          <details class="editor" bind:this={editor}>
            <summary>{t('Изменить профиль модели', 'Edit model profile')}</summary>
            {@render scope()}
            {@render engineFields()}
            {@render contextFields()}
            {@render samplingFields()}
            {@render prompts()}
            {@render tools()}
          </details>
        {:else}
          <h1>{tabs.find((tab) => tab[0] === section)?.[1]}</h1>
          {#if visible}<HelpMe
              {t}
              {status}
              {busy}
              {section}
              {draft}
              {trace}
              onlogs={() => (section = 'logging')}
            />{/if}
          {#if ['chat', 'memory', 'prompts'].includes(section)}{@render scope()}{/if}
          {#if section === 'memory'}
            {@render engineFields()}
            <Row {t} field="idle_seconds" value={draft.idle_seconds}>
              <input
                type="number"
                value={draft.idle_seconds}
                oninput={(e) => update('idle_seconds', e.currentTarget.valueAsNumber, true)}
                min="0"
                max="86400"
                required
              />
              {t('с · общий таймер для всех моделей', 's · shared by all models')}
            </Row>
            <button
              type="button"
              disabled={busy || changed || status.state === 'loading'}
              onclick={() => restartDialog?.showModal()}
            >
              <RotateCw />{t('Повторить настройку сервера', 'Repeat server setup')}
            </button>
            {#if busy || changed || status.state === 'loading'}
              <p class="sub">
                {t(
                  'Сначала завершите текущую задачу и сохраните изменения.',
                  'Finish the current task and save pending changes first.',
                )}
              </p>
            {/if}
            <dialog bind:this={restartDialog} aria-labelledby="setup-confirm">
              <h2 id="setup-confirm">{t('Открыть мастер настройки?', 'Open the setup wizard?')}</h2>
              <p>
                {t(
                  'Для возврата в чат понадобится пройти все шаги. Загруженная модель выгрузится. Подготовьте сервер и папку с моделью GGUF. Мастер запускает выбранный файл при проверке.',
                  'Complete every step before returning to chat. This unloads the current model. Have a server and GGUF folder ready. The wizard runs the selected file during verification.',
                )}
              </p>
              <div class="row">
                <button type="button" onclick={() => restartDialog?.close()}>{t('Отмена', 'Cancel')}</button>
                <button
                  type="button"
                  class="primary"
                  disabled={busy || changed || status.state === 'loading'}
                  onclick={() => {
                    restartDialog?.close()
                    onsetup()
                  }}>{t('Открыть мастер', 'Open wizard')}</button
                >
              </div>
            </dialog>
          {:else if section === 'chat'}
            {@render contextFields()}
            {@render samplingFields()}
          {:else if section === 'prompts'}
            {@render prompts()}
          {:else if section === 'model'}
            {@render pathField('models_root')}
            <button type="button" disabled={scanning || !draft.models_root.trim()} onclick={scan}
              ><RotateCw class={scanning ? 'spin' : ''} />{t('Сканировать', 'Scan')}</button
            >
            {@const failure =
              scanError?.root === draft.models_root
                ? scanError.message
                : catalogRoot === draft.models_root
                  ? catalogError
                  : undefined}
            <div class="note sub" role="status">
              {#if scanning}
                {t('Проверяем папку…', 'Checking folder…')}
              {:else if failure}
                <p class="error">
                  {t(
                    'Не удалось прочитать папку. Проверьте путь и права доступа.',
                    'Cannot read folder. Check the path and permissions.',
                  )}
                  {failure}
                </p>
              {:else if !draft.models_root || catalogRoot !== draft.models_root}
                {t('Папка ещё не проверена', 'Folder not checked yet')}
              {:else if !catalog.length}
                {t(
                  'В этой папке модели не найдены. Проверьте наличие файлов GGUF.',
                  'No models found in this folder. Check for GGUF files.',
                )}
              {:else}
                {t('Доступные модели', 'Available models')} · {catalog.filter((m) => m.available).length} / {catalog.length}
                <p>{t('Текст доступен всем моделям. Для изображений и кадров видео нужен проектор. Аудиовход недоступен.', 'All models accept text. Images and video frames require a projector. Audio input is unavailable.')}</p>
                <ul class="vision-list">
                  {#each catalog as model (model.id)}
                    <li>
                      <strong>{modelName(model, model.id)}</strong> · {model.path.split(/[\\/]/).pop()}
                      {#if model.projector || effective(model.id).projector_file}
                        <Projector {t} {model} config={effective(model.id)} {status} change={(key,value) => setVision(model.id,key,value)} />
                      {:else if model.vision_capable}
                        · {t('Текст · Для изображений нужен файл mmproj', 'Text · Images require an mmproj file')}
                      {:else}
                        · {t('Текст', 'Text')}
                      {/if}
                      {#if !model.available}
                        · {model.problem || t('Недоступна', 'Unavailable')}{/if}
                    </li>
                  {/each}
                </ul>
              {/if}
            </div>
          {:else if section === 'agent'}
            <h3>{t('Этот диалог', 'This chat')}</h3>
            <div class="row" role="group" aria-label={info(t, 'agent.enabled').label} data-help-trigger>
              <label class="agent-check row">
                <input type="checkbox" bind:checked={draft.agent} />
                {t('Агент в этом чате', 'Agent in this chat')}
              </label>
              <Help {t} field="agent.enabled" current={draft.agent ? t('Да', 'Yes') : t('Нет', 'No')} />
            </div>
            {@render pathField('workspace')}
            <Row {t} field="agent.policy" value={draft.policy} wide description>
              <AccessMode
                {t}
                {chatId}
                {busy}
                workspace={saved.workspace}
                workspaceChanged={draft.workspace !== saved.workspace}
                draft
                policy={draft.policy}
                disabled={false}
                change={(policy) => (draft.policy = policy)}
              />
            </Row>
            <h3>
              {common
                ? t('Инструменты по умолчанию', 'Default tools')
                : t('Инструменты для ', 'Tools for ') + presetName(draft.preset)}
            </h3>
            {@render scope()}
            {@render tools()}
          {:else if section === 'skills'}
            <Skills {t} bind:profiles />
          {:else if section === 'view'}
            <Row {t} field="locale" value={draft.locale}>
              {@render choices(
                [
                  ['system', t('Системный', 'System')],
                  ['en', 'English'],
                  ['ru', 'Русский'],
                ],
                draft.locale,
                (v) => update('locale', v, true),
              )}
            </Row>
            <Row {t} field="theme" value={draft.theme}>
              {@render choices(
                [
                  ['system', t('Системная', 'System')],
                  ['light', t('Светлая', 'Light')],
                  ['dark', t('Тёмная', 'Dark')],
                ],
                draft.theme,
                (v) => update('theme', v, true),
              )}
            </Row>
            <button
              type="button"
              class="plain"
              disabled={!appearance.some((key) => draft[key] !== saved[key])}
              onclick={restoreAppearance}
              ><RotateCw />{t('Вернуть тему и шрифты', 'Restore theme and fonts')}</button
            >
            <FontSettings {t} {draft} change={(field, value) => update(field, value, true)} />
          {:else if section === 'logging'}<Logging {t} bind:profiles />
          {:else if section === 'about'}
            <About {t} />
          {:else}
            <About {t} reportOnly />
            {@render metrics()}
          {/if}
        {/if}
      </div>
      <footer>
        {#if modelsPage}
          <div class="target sub">
            {t('В этом чате', 'In this chat')} · <strong>{presetName(saved.preset)}</strong>
            · {t('Просмотр', 'Preview')} · <strong>{presetName(draft.preset)}</strong>
          </div>
        {/if}
        {#if accessChanged}{@render permissions()}{/if}
        {#if problems}
          <div class="grow sub error" role="alert">
            <button type="button" id="profile-issue" onclick={correct}>
              {t('Исправить', 'Fix')} · {problems.scope} · {problems.label} · {problems.range}
            </button>
          </div>
        {/if}
        {#if changed}
          <button type="button" class="plain review" aria-haspopup="dialog" onclick={() => showPlan()}>
            {t('Изменения', 'Changes')} · {plan.length}
          </button>
        {/if}
        {#if changed || modelsPage}
          <button type="button" onclick={oncancel}
            >{changed ? t('Отменить все изменения', 'Cancel all changes') : t('Отмена', 'Cancel')}</button
          >
        {/if}
        {#if modelsPage}
          {#if status.pid || status.state === 'ready'}
            <button type="button" onclick={onunload} disabled={busy}
              ><Unplug />{t('Выгрузить', 'Unload')} {presetName(loaded)}</button
            >
          {/if}
          {#if !active && draft.engine !== 'demo'}
            <button
              type="button"
              disabled={busy || !selected?.available || !!problems}
              onclick={() => form.reportValidity() && onapply(true, draft)}
              ><Play />{t('Выбрать и загрузить', 'Choose and load')}</button
            >
          {/if}
        {/if}
        {#if !modelsPage && !changed}
          <button type="button" class="primary" onclick={oncancel}
            >{t('Вернуться в чат', 'Back to chat')}</button
          >
        {:else}
          <button type="button" class="primary" title="Ctrl+S" disabled={blocked} onclick={() => submit()}>
            <Check />{deferrable
              ? t('Применить после ответа', 'Apply after reply')
              : modelsPage
                ? t('Выбрать для чата', 'Use for chat')
                : t('Сохранить', 'Save')}
          </button>
        {/if}
      </footer>
    </div>
  </div>
  <dialog class="plan" bind:this={review} data-leave={leaving ? '' : undefined} aria-labelledby="plan-title">
    <h2 id="plan-title">
      {leaving ? t('Сохранить изменения?', 'Save changes?') : t('Изменения', 'Changes')}
    </h2>
    {#if leaving}
      <p>
        {t(
          'Если отбросить изменения, все перечисленные правки исчезнут.',
          'Discarding will remove all changes listed here.',
        )}
      </p>
    {/if}
    {#if accessChanged}{@render permissions()}{/if}
    <div class="entries">
      {#each plan as row}
        <button type="button" onclick={() => jump(row.section, row.field, row)}>
          <span class="sub">{row.scope} · {tabs.find(([id]) => id === row.section)?.[1]}</span>
          <strong>{row.label}{row.value ? ' · ' + row.value : ''}</strong>
          <span class="sub">{row.when}</span>
        </button>
      {/each}
    </div>
    <div class="actions row">
      <button type="button" onclick={() => review.close()}
        >{leaving ? t('Остаться', 'Stay') : t('Закрыть', 'Close')}</button
      >
      {#if leaving}
        <button
          type="button"
          class="danger"
          onclick={() => {
            review.close()
            ondiscard()
          }}
        >
          {t('Отбросить изменения', 'Discard changes')}
        </button>
      {:else if !modelsPage && !deferrable}
        <button type="button" disabled={blocked} onclick={() => submit('stay')}>
          {t('Применить и остаться', 'Apply and stay')}
        </button>
      {/if}
      {#if problems}
        <button
          type="button"
          onclick={() => {
            review.close()
            void correct()
          }}>{t('Исправить', 'Fix')} · {problems.label}</button
        >
      {:else}
        <button
          type="button"
          class="primary"
          disabled={blocked}
          onclick={() => submit(leaving ? 'leave' : 'chat')}
        >
          {deferrable
            ? t('Применить после ответа', 'Apply after reply')
            : leaving
              ? t('Сохранить', 'Save')
              : modelsPage
                ? t('Выбрать для чата', 'Use for chat')
                : t('Сохранить и вернуться в чат', 'Save and return to chat')}
        </button>
      {/if}
    </div>
  </dialog>
  <dialog bind:this={resetDialog} aria-labelledby="reset-title">
    <h2 id="reset-title">{t('Сбросить весь профиль?', 'Reset entire profile?')}</h2>
    <p>
      {presetName(draft.preset)} · {t(
        'Эти поля вернутся к унаследованным значениям во всех чатах с моделью.',
        'These fields will inherit values in all chats using this model.',
      )}
    </p>
    {#each tabs as [id, title]}
      {@const fields = (Object.keys(overrides) as (keyof Settings)[])
        .map(setting)
        .filter((item) => item.section === id)}
      {#if fields.length}
        <h3>{title}</h3>
        <p>{fields.map(({ field }) => info(t, field).label).join(', ')}</p>
      {/if}
    {/each}
    <div class="actions row">
      <button type="button" onclick={() => resetDialog.close()}>{t('Отмена', 'Cancel')}</button>
      <button type="button" class="danger" onclick={resetAll}
        >{t('Сбросить весь профиль', 'Reset entire profile')}</button
      >
    </div>
  </dialog>
</form>

<style>
  .vision-list { list-style: none; padding: 0; overflow-wrap: anywhere }
  .vision-list li { padding: 8px 0; border-top: 1px solid var(--border-1) }
  .memory-options {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-bottom: 12px;
  }
  .memory-options span {
    flex-basis: 100%;
  }
  .memory-options button {
    white-space: normal;
    font-size: 0.9286rem;
  }
  .filters,
  .file-path {
    margin: 4px 6px 12px;
  }
  .filters select {
    width: 100%;
    margin-top: 6px;
  }
  .filters input {
    min-height: 0;
  }
  .scope {
    padding: 6px 8px;
    background: var(--surface-1);
    margin-block: 6px;
  }
  .scope p {
    margin: 8px 0 0;
    font-size: 0.8571rem;
  }
  .scope-controls {
    flex-wrap: wrap;
  }
  .outcome {
    flex-basis: 100%;
  }
  .outcome button {
    color: var(--accent-text);
    font-size: inherit;
  }
  .scope select {
    min-width: 145px;
    font-size: 0.9286rem;
  }
  .scope .plain {
    font-size: 0.8571rem;
  }
  h3 {
    margin: 20px 0 2px;
  }
  .split {
    display: flex;
    overflow: hidden;
    height: 6px;
    border-radius: 4px;
    margin-block: 6px;
  }
  .split span {
    flex: 1;
    background: var(--surface-5);
  }
  .split i {
    background: var(--accent);
  }
  .agent-check {
    cursor: pointer;
    font-weight: 600;
  }
  .agent-check input {
    accent-color: var(--accent-text);
    min-height: 0;
    width: 16px;
    height: 16px;
  }
  small {
    color: var(--accent-text);
  }

  form,
  .profile,
  .body,
  aside {
    height: 100%;
    min-height: 0;
  }
  .profile {
    display: grid;
    grid-template-columns: max(var(--settings-nav), 12.5rem) minmax(0, 1fr);
    max-width: 1140px;
    margin: auto;
    background: var(--surface-3);
    border-inline: 1px solid var(--border-1);
  }
  .models {
    max-width: none;
    grid-template-columns: var(--sidebar) minmax(0, 1fr);
    border: 0;
  }
  aside {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 12px 10px;
    border-right: 1px solid var(--border-1);
    background: var(--surface-1);
    overflow: auto;
  }
  .settings-search {
    position: sticky;
    top: 0;
    z-index: 1;
    flex-shrink: 0;
    min-width: 0;
    background: var(--surface-3);
  }
  .group-title {
    color: var(--text-3);
    margin: 10px 8px 0;
    font-size: 0.8571rem;
    font-weight: 600;
  }
  .match small {
    display: block;
    margin-top: 3px;
  }
  .find {
    margin: 0 6px 12px;
  }
  .eyebrow {
    margin: 0 10px 10px;
  }
  aside button {
    flex: none;
    justify-content: flex-start;
    background: transparent;
    border-color: transparent;
    overflow-wrap: anywhere;
    text-align: left;
    padding: 7px 8px;
    gap: 10px;
    font-size: 0.9286rem;
    font-weight: 510;
  }
  aside button.chosen,
  aside button.chosen:hover {
    background: var(--accent-bg);
    color: var(--accent-text);
    border-color: transparent;
  }
  .list small {
    display: inline-block;
    margin-right: 8px;
  }
  .list {
    overflow: auto;
  }
  .list button {
    width: 100%;
    margin-bottom: 3px;
  }
  .list strong,
  .list .sub {
    display: block;
    overflow-wrap: anywhere;
    line-height: 1.45;
  }
  .list .sub {
    font-size: 0.8571rem;
  }
  .body {
    display: flex;
    flex-direction: column;
  }
  .editor > summary {
    font-weight: 600;
    color: var(--accent-text);
    margin-block: 14px;
  }
  .model-detail {
    min-height: 0;
    overflow: auto;
    flex: 1;
    padding: 26px clamp(18px, 4vw, 48px);
  }
  .models .model-detail {
    padding-inline: max(22px, calc((100% - 760px) / 2));
  }
  .path {
    margin: 6px 0 16px;
    overflow-wrap: anywhere;
  }
  .path code {
    font-size: 0.8571rem;
  }
  .stats {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 10px;
    padding: 14px 18px;
    background: var(--surface-1);
    margin-bottom: 12px;
    font-size: 1.2143rem;
    font-weight: 610;
  }
  .stats .sub {
    display: block;
    font-weight: 400;
    margin-bottom: 4px;
  }
  .quick {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 3px;
  }
  .quick button {
    font-size: 0.8571rem;
    padding: 4px 8px;
    min-height: 26px;
  }
  .quick .current {
    color: var(--accent-text);
    background: var(--accent-bg);
  }
  .note {
    margin: 15px 0;
    line-height: 1.6;
  }
  textarea {
    width: 100%;
    resize: vertical;
    min-height: 100px;
  }
  time {
    display: inline-block;
    margin: 6px;
  }
  .metric {
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
    overflow-wrap: anywhere;
    align-items: center;
    justify-content: space-between;
    border-top: 1px solid var(--border-1);
    padding: 10px 0;
  }
  .plan {
    width: min(94vw, 42rem);
    overflow-wrap: anywhere;
  }
  .plan[open] {
    display: flex;
    flex-direction: column;
  }
  .entries {
    min-height: 5rem;
    overflow: auto;
    padding: 3px;
  }
  .entries button {
    display: grid;
    gap: 4px;
    justify-content: stretch;
    text-align: left;
    width: 100%;
    margin: 8px 0;
    padding: 10px 12px;
    overflow-wrap: anywhere;
  }
  .permissions {
    flex-basis: 100%;
    width: 100%;
    color: var(--warn-text);
    background: var(--warn-bg);
    text-align: left;
    justify-content: flex-start;
    font-size: 0.8571rem;
    overflow-wrap: anywhere;
  }
  footer .permissions b {
    display: block;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .actions {
    flex-wrap: wrap;
    justify-content: flex-end;
    margin-top: 16px;
  }
  .advanced {
    margin-top: 14px;
  }
  .review {
    color: var(--accent-text);
    margin-right: auto;
  }
  footer .target {
    flex: 100%;
    overflow-wrap: anywhere;
    max-height: 3em;
    overflow: auto;
  }
  footer button {
    overflow-wrap: anywhere;
    max-width: 100%;
  }
  footer .error {
    flex-basis: 100%;
    padding: 0;
  }
  footer .error button {
    background: transparent;
    border: 0;
    color: inherit;
    text-align: left;
    text-decoration: underline;
  }
  footer {
    justify-content: flex-end;
    max-height: 48%;
    overflow: auto;
    border-top: 1px solid var(--border-1);
    padding: 13px 18px;
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    background: var(--surface-1);
  }
  footer span {
    min-width: 80px;
    font-size: 0.8571rem;
  }

  .error {
    padding: 6px 8px;
    border-radius: 4px;
    overflow-wrap: anywhere;
  }
  @media (max-width: 980px) {
    .models {
      grid-template-columns: 228px minmax(0, 1fr);
    }
    footer span {
      min-width: 100%;
    }
  }

  .model-detail {
    overflow-wrap: anywhere;
  }
  .appearance {
    container-type: inline-size;
  }
  @container (min-width: 470px) {
    .appearance :global(.field) {
      grid-template-columns: minmax(155px, 32%) minmax(0, 1fr);
    }
  }
  @media (max-height: 640px) {
    aside {
      padding-top: 10px;
    }
    aside button {
      padding-block: 6px;
    }
    footer {
      gap: 5px;
      padding: 7px 10px;
    }
    footer button {
      padding: 4px 7px;
      font-size: 0.8571rem;
    }
    .model-detail {
      padding: 10px 16px;
    }
    .model-detail h1 {
      font-size: 1.25rem;
      margin-bottom: 2px;
    }
    .appearance {
      padding-top: 12px;
    }
    .appearance h1 {
      margin-bottom: 6px;
    }
    .appearance :global(.field) {
      row-gap: 2px;
      padding-block: 5px;
    }
    .appearance :global(.segment button) {
      padding-inline: 6px;
    }
  }
  @media (max-width: 750px) {
    .scope-controls :global(.segment),
    .model-detail :global(.field .segment) {
      flex-wrap: wrap;
    }
    .profile {
      grid-template-columns: 158px minmax(0, 1fr);
    }
    .models {
      grid-template-columns: 175px minmax(0, 1fr);
    }
    .models .model-detail,
    .model-detail {
      padding: 14px;
    }
    .stats {
      grid-template-columns: repeat(auto-fit, minmax(110px, 1fr));
    }
    aside button {
      padding-inline: 6px;
      gap: 6px;
    }
    footer {
      padding: 8px;
      gap: 4px;
    }
    footer button {
      font-size: 0.8571rem;
      padding: 4px 8px;
    }
    .scope {
      padding: 6px;
    }
  }
  @media (max-width: 520px) {
    .models,
    .profile {
      grid-template-columns: 1fr;
      grid-template-rows: auto minmax(0, 1fr);
    }
    aside {
      flex-direction: row;
      padding: 6px;
      align-items: center;
    }
    .settings-search {
      width: 150px;
      position: static;
    }
    .group-title,
    .list .eyebrow,
    .list .sub,
    .list small {
      display: none;
    }
    .models aside {
      flex-direction: column;
      align-items: stretch;
    }
    .filters {
      margin-block: 0;
    }
    .list {
      display: flex;
      gap: 8px;
    }
    .list button {
      width: auto;
      margin: 0;
      padding: 4px 6px;
    }
    .find {
      margin: 0;
    }
    .models .model-detail,
    .model-detail {
      padding: 10px;
    }
  }
</style>
