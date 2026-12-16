<script lang="ts">
  import { changePlan } from './changes'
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
  import { api, engineName, modeName, modelName, memory, profileChanged } from './backend'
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
  import ToolManager from './ToolManager.svelte'
  import ProfileSource from './ProfileSource.svelte'
  import PromptLibrary from './PromptLibrary.svelte'
  import { copy } from './markdown'

  let {
    t,
    visible,
    modelsPage,
    draft = $bindable(),
    saved,
    defaults,
    profiles = $bindable(),
    savedProfiles,
    toolNames,
    catalog,
    onscan,
    status,
    busy,
    deferrable,
    onapply,
    oncancel,
    onunload,
    onerror,
    initial,
  }: {
    t: T
    visible: boolean
    modelsPage: boolean
    draft: Settings
    saved: Settings
    defaults: Settings
    profiles: Profiles
    savedProfiles: Profiles
    toolNames: string[]
    catalog: Model[]
    onscan: (root: string, models: Model[]) => void
    status: Status
    busy: boolean
    deferrable: boolean
    onapply: (load: boolean, selection: Settings) => void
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
  let section = $state('chat')
  $effect(() => {
    section = visible ? initial : 'chat'
    if (!visible) {
      visit++
      common = false
      scanning = checking = false
      hardware = undefined
      for (const modal of form.querySelectorAll<HTMLDialogElement>('dialog[open]')) modal.close()
    } else {
      for (const panel of form.querySelectorAll('aside, .model-detail')) panel.scrollTo(0, 0)
    }
  })
  let search = $state('')
  let selected = $derived(catalog.find((m) => m.id === draft.preset))
  let active = $derived(
    status.state === 'ready' &&
      status.preset === draft.preset &&
      status.engine === draft.engine &&
      !profileChanged(saved, draft),
  )
  let changed = $derived(
    (modelsPage && saved.preset !== draft.preset) ||
      saved.workspace !== draft.workspace ||
      saved.policy !== draft.policy ||
      saved.agent !== draft.agent ||
      JSON.stringify(profiles) !== JSON.stringify(savedProfiles),
  )
  let common = $state(false)
  let base = $derived({ ...defaults, ...profiles.common })
  let edit = $derived(common ? base : draft)
  let contextLimit = $derived(common ? 262144 : Math.min(selected?.context_train ?? 262144, 262144))
  let overrides = $derived(profiles.overrides[draft.preset] ?? {})
  let count = $derived(Object.keys(overrides).length)
  function effective(preset = draft.preset): Settings {
    const { agent, policy, workspace } = draft
    return {
      ...defaults,
      ...profiles.common,
      ...catalog.find((m) => m.id === preset)?.recommended,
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
      for (const profile of [profiles.common, ...Object.values(profiles.overrides)]) {
        if (profile.tools?.includes(removed)) profile.tools = profile.tools.filter((name) => name !== removed)
      }
      draft = effective()
    }
  }
  let scanning = $state(false)
  let tabs = $derived([
    ['chat', t('Контекст и ответ', 'Context & reply'), MessageSquare],
    ['prompts', t('Промпты', 'Prompts'), BookOpen],
    ['model', t('Папка моделей', 'Model folder'), Database],
    ['memory', t('Движок и память', 'Engine & memory'), Cpu],
    ['agent', t('Агент и доступ', 'Agent & access'), ShieldCheck],
    ['skills', t('Скиллы', 'Skills'), Library],
    ['view', t('Внешний вид', 'Appearance'), Palette],
    ['metrics', t('Диагностика', 'Diagnostics'), Activity],
    ['logging', t('Журналы', 'Logs'), FileText],
    ['about', t('О приложении', 'About'), Info],
  ] as const)
  let hardware = $state<Hardware>()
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
      const result = await api<Hardware>('hardware')
      if (!closed && here === visit) hardware = result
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
  let gpu = $derived(
    edit.gpu_id ? cards.find((g) => g.id === edit.gpu_id) : cards.length === 1 ? cards[0] : undefined,
  )
  let vramMax = $derived(gpu?.total_mib ?? 1048576)
  $effect(() => {
    estimate = undefined
    if (!visible) return
    const bytes = selected?.bytes
    const config = $state.snapshot(edit)
    const hw = hardware
    if (!hw || !bytes || config.engine === 'demo' || (!modelsPage && section !== 'memory')) return
    let stale = false
    const timer = setTimeout(
      () =>
        api<Estimate>('estimate_memory', { bytes, settings: config, hardware: hw })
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
  function validate(draft: Settings) {
    for (const [k, min, max, integer] of sampling) {
      const n = draft[k]
      if (n != null && (!Number.isFinite(n) || n < min || n > max || (integer && !Number.isInteger(n))))
        return info(t, k).label + ' · ' + min + '–' + max
    }
    if (new TextEncoder().encode(draft.system).length > 65536)
      return t('Промпт превышает 64 КиБ', 'Prompt exceeds 64 KiB')

    const valid = (n: number | null, lo: number, hi: number) =>
      n != null && Number.isInteger(n) && n >= lo && n <= hi
    if (!valid(draft.context, 512, 262144)) return t('Контекст', 'Context') + ' · 512–262144'
    if (!valid(draft.max_tokens, 1, draft.context - 1))
      return t('Ответ', 'Response') + ' · 1–' + (draft.context - 1)
    if (!valid(draft.threads, 1, threads)) return 'CPU · 1–' + threads
    const card = draft.gpu_id
      ? cards.find((g) => g.id === draft.gpu_id)
      : cards.length === 1
        ? cards[0]
        : undefined
    const limit = draft.mode === 'hybrid' && draft.engine !== 'demo' ? (card?.total_mib ?? 1048576) : 1048576
    if (!valid(draft.vram_target_mib, 1, limit)) return 'VRAM · 1–' + limit
    if (!valid(draft.reserve_mib, 0, draft.vram_target_mib - 1))
      return t('Резерв', 'Reserve') + ' · 0–' + (draft.vram_target_mib - 1)
    if (
      draft.gpu_expert_mib != null &&
      !valid(draft.gpu_expert_mib, 0, draft.vram_target_mib - draft.reserve_mib)
    )
      return t('Кэш GPU превышает бюджет', 'GPU cache exceeds budget')
    if (draft.ram_expert_mib != null && !valid(draft.ram_expert_mib, 0, 131072)) return 'RAM · 0–131072'
    if (draft.gpu_layers != null && !valid(draft.gpu_layers, 0, 1000))
      return t('Слои GPU', 'GPU layers') + ' · 0–1000'
    if (!valid(draft.idle_seconds, 0, 86400)) return t('Простой', 'Idle') + ' · 0–86400'
    if (!Number.isFinite(draft.temperature) || draft.temperature < 0 || draft.temperature > 2)
      return t('Температура', 'Temperature') + ' · 0–2'
    if (draft.engine !== 'demo' && !draft.models_root.trim() && draft.models_root !== saved.models_root)
      return t('Выберите папку моделей', 'Choose a model folder')
    return ''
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
    const general = validate(base)
    if (general) return t('Общие', 'Global') + ' · ' + general
    for (const m of catalog) {
      const values = effective(m.id)
      if (m.context_train && values.context > m.context_train)
        return modelName(m, m.id) + ' · ' + t('Контекст до ', 'Maximum context ') + m.context_train
      const problem = validate(values)
      if (problem) return modelName(m, m.id) + ' · ' + problem
    }
    return validate(draft)
  })
  let selection = $derived(modelsPage ? draft : effective(saved.preset))
  let plan = $derived(changePlan(t, saved, selection, savedProfiles, profiles, deferrable))
  let blocked = $derived(
    (busy && (!deferrable || !changed)) ||
      !!problems ||
      (modelsPage && draft.engine !== 'demo' && !selected?.available),
  )
  let effectText = $derived(
    plan.length
      ? plan[0].when + ' · ' + plan[0].fields
      : changed
        ? t('Профиль обновится', 'Profile will be updated')
        : t('Изменений нет', 'No changes'),
  )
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
    if (scanning || closed || !visible) return
    const here = visit
    const root = draft.models_root
    scanning = true
    try {
      const results = await api<Model[]>('scan_models', { root })
      if (closed || here !== visit || root !== draft.models_root) return
      onscan(root, results)
      draft = effective()
    } catch (e) {
      if (!closed && here === visit) onerror(String(e))
    } finally {
      if (here === visit) scanning = false
    }
  }
  function select(model: Model) {
    draft = effective(model.id)
    common = false
    document.querySelector('.model-detail')?.scrollTo(0, 0)
  }
  async function configureBigMoe() {
    update('engine', 'bigmoe')
    await tick()
    const field = document
      .querySelector<HTMLElement>('.model-detail [data-field="engine"]')
      ?.closest('.field')
    field?.scrollIntoView({ block: 'center' })
    field?.querySelector<HTMLButtonElement>('.segment [aria-pressed=true]')?.focus()
  }
  function focusContext() {
    const input = document
      .querySelector<HTMLInputElement>('.model-detail [data-field="context"]')
      ?.closest('.field')
      ?.querySelector('input')
    input?.scrollIntoView({ block: 'center' })
    input?.focus()
    input?.select()
  }
  let localized = $derived(t('МиБ', 'MiB'))
  let filtered = $derived(
    catalog.filter((m) =>
      (m.name + ' ' + m.id + ' ' + m.path).toLowerCase().includes(search.trim().toLowerCase()),
    ),
  )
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
      placeholder={t('Абсолютный путь', 'Absolute path')}
      value={draft[key] ?? ''}
      oninput={(e) => {
        if (key === 'workspace') {
          draft.workspace = e.currentTarget.value || null
          draft.policy = 'ask_each'
        } else update('models_root', e.currentTarget.value, true)
      }}
    />
    <button type="button" onclick={() => pick(key)}><FolderOpen />{t('Выбрать', 'Browse')}</button>
  </Row>
{/snippet}
{#snippet metrics()}
  <button type="button" disabled={checking} onclick={inspect}
    ><RotateCw />{t('Обновить оборудование', 'Refresh hardware')}</button
  >
  <HardwareInfo {t} hw={hardware} />
  {#each [[t('Состояние', 'State'), status.state], [t('Движок', 'Engine'), status.engine ? engineName(status.engine, t) : '—'], [t('Версия', 'Version'), status.version], ['PID', status.pid], [t('Порт', 'Port'), status.port], [t('Модель', 'Model'), status.preset], [t('Контекст', 'Context'), status.n_ctx], ['RAM', memory(status.ram_mib, t)], ['VRAM', memory(status.vram_mib, t)], [t('Пик VRAM', 'VRAM peak'), memory(status.peak_vram_mib, t)]] as pair}
    <div class="metric"><span class="sub">{pair[0]}</span><span class="mono">{pair[1] ?? '—'}</span></div>
  {/each}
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
          ['model', t('Для модели', 'This model')],
          ['common', t('Общие', 'Global')],
        ],
        common ? 'common' : 'model',
        (v) => (common = v === 'common'),
      )}
      {#if !modelsPage}
        <select
          class="grow"
          aria-label={t('Модель', 'Model')}
          value={draft.preset}
          disabled={common}
          onchange={(e) => {
            const model = catalog.find((m) => m.id === e.currentTarget.value)
            if (model) select(model)
          }}
        >
          {#each catalog as m}<option value={m.id} disabled={!m.available}>{modelName(m, m.id)}</option
            >{/each}
        </select>
        <Help {t} field="preset" current={draft.preset} />
      {/if}
      {#if !common && count}
        <button
          type="button"
          class="plain"
          onclick={() => reset()}
          title={t('Убрать все индивидуальные настройки модели', 'Clear all overrides for this model')}
          ><RotateCw />{t('Сбросить профиль', 'Reset profile')} · {count}</button
        >
      {/if}
    </div>
    <p class="sub">
      {common
        ? t(
            'Общие значения действуют для всех моделей. Настройки из конфига и индивидуальные значения имеют приоритет.',
            'Global settings apply across models. Preset recommendations and model overrides take precedence.',
          )
        : t(
            'Модель получает общие значения и рекомендации из конфига. Ваши правки для этого пресета действуют во всех диалогах.',
            'Models inherit global defaults and preset recommendations. Your changes apply to this preset across conversations.',
          )}
    </p>
  </div>
{/snippet}
{#snippet source(setting: keyof Settings, field: Field)}
  <ProfileSource
    {t}
    {profiles}
    {base}
    model={selected}
    preset={draft.preset}
    {common}
    {setting}
    {field}
    reset={() => reset(setting)}
  />
{/snippet}
{#snippet tools()}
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
  <PromptLibrary {t} bind:profiles text={edit.system} apply={(v) => update('system', v)} />
{/snippet}
{#snippet contextFields()}
  <h3>{t('Контекстное окно', 'Context window')}</h3>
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
{/snippet}
{#snippet engineFields()}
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
        <div class="quick">
          {#each [4, 8, 10, 12, 16] as gib}
            <button
              type="button"
              class="plain"
              disabled={gib * 1024 > vramMax}
              class:current={edit.vram_target_mib === gib * 1024}
              onclick={() => update('vram_target_mib', gib * 1024)}>{gib}</button
            >
          {/each}
          <span class="sub">{t('ГиБ', 'GiB')}</span>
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
          <button type="button" onclick={focusContext}>{t('Уменьшить контекст', 'Reduce context')}</button>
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
<form
  id="profile-form"
  bind:this={form}
  hidden={!visible}
  inert={!visible}
  onsubmit={(e) => {
    e.preventDefault()
    if (!visible) return
    if (!blocked) onapply(false, selection)
    else if (problems) document.querySelector<HTMLElement>('.profile .error')?.focus()
  }}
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
        <div class="list">
          <div class="eyebrow">{t('Пресеты', 'Presets')} · {filtered.length}</div>
          {#each filtered as model}
            <button
              type="button"
              title={model.path}
              class:chosen={draft.preset === model.id}
              onclick={() => select(model)}
            >
              {#if model.available}<Box />{:else}<TriangleAlert />{/if}
              <span class="grow">
                <strong>{modelName(model, model.id)}</strong>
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
            <p class="sub">
              {t(
                'Модели не найдены. Проверьте папку в настройках.',
                'No models found. Check the folder in Settings.',
              )}
            </p>
          {/each}
        </div>
      {:else}
        <h2>{t('Настройки', 'Settings')}</h2>
        {#each tabs as [key, label, Icon]}
          <button type="button" class:chosen={section === key} onclick={() => (section = key)}
            ><Icon />{label}</button
          >
        {/each}
      {/if}
    </aside>
    <div class="body">
      <div class="model-detail" class:appearance={section === 'view' && !modelsPage}>
        {#if modelsPage}
          <h1>{modelName(selected, draft.preset)}</h1>
          {#if selected}
            <div class="sub">
              {selected.architecture} · {t('Файлов', 'Files')}
              {selected.parts} · {memory(selected.bytes / 1048576, t)}
              {selected.projector ? ' · mmproj' : ''}
              {selected.experts ? ' · ' + selected.experts + ' ' + t('экспертов', 'experts') : ''}
            </div>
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
            {#if selected.problem}<p class="error">{selected.problem}</p>{/if}
          {:else}
            <p class="sub">{t('Выберите доступный пресет', 'Select an available preset')}</p>
          {/if}
          {@render scope()}
          {@render engineFields()}
          {@render contextFields()}
          {@render samplingFields()}
          {@render prompts()}
          {@render tools()}
        {:else}
          <h1>{tabs.find((tab) => tab[0] === section)?.[1]}</h1>
          {#if visible}<HelpMe {t} {status} {busy} {section} {draft} />{/if}
          {#if ['chat', 'memory', 'prompts', 'agent'].includes(section)}{@render scope()}{/if}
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
          {:else if section === 'chat'}
            {@render contextFields()}
            {@render samplingFields()}
          {:else if section === 'prompts'}
            {@render prompts()}
          {:else if section === 'model'}
            {@render pathField('models_root')}
            <button type="button" disabled={scanning} onclick={scan}
              ><RotateCw class={scanning ? 'spin' : ''} />{t('Сканировать', 'Scan')}</button
            >
            <p class="sub note">
              {t('Доступные пресеты', 'Available presets')} · {catalog.filter((m) => m.available).length} / {catalog.length}
            </p>
          {:else if section === 'agent'}
            <div class="row" role="group" aria-label={info(t, 'agent.enabled').label} data-help-trigger>
              <label class="agent-check row">
                <input type="checkbox" bind:checked={draft.agent} />
                {t('Агент в этом чате', 'Agent in this chat')}
              </label>
              <Help {t} field="agent.enabled" current={draft.agent ? t('Да', 'Yes') : t('Нет', 'No')} />
            </div>
            {@render pathField('workspace')}
            <Row {t} field="agent.policy" value={draft.policy} wide description>
              {@render choices(
                [
                  ['ask_each', t('Спрашивать каждый раз', 'Ask every time')],
                  ['read', t('Чтение в папке', 'Read in folder')],
                ],
                draft.policy,
                (v) => (draft.policy = v),
              )}
            </Row>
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
            <FontSettings {t} {draft} change={(field, value) => update(field, value, true)} />
          {:else if section === 'logging'}<Logging {t} bind:profiles />
          {:else if section === 'about'}
            <About {t} />
          {:else}
            {@render metrics()}
          {/if}
        {/if}
      </div>
      <footer>
        {#if problems}<span class="grow sub error" role="alert" tabindex="-1">{problems}</span>
        {:else if plan.length > 1}
          <details class="grow sub plan">
            <summary>{effectText} · +{plan.length - 1}</summary>
            {#each plan.slice(1) as row}<div>{row.when} · {row.fields}</div>{/each}
          </details>
        {:else}<span class="grow sub">{effectText}</span>{/if}
        <button type="button" onclick={oncancel}>{t('Отмена', 'Cancel')}</button>
        {#if modelsPage}
          {#if status.pid || status.state === 'ready'}
            <button type="button" onclick={onunload} disabled={busy}
              ><Unplug />{t('Выгрузить', 'Unload')}</button
            >
          {/if}
          {#if !active && draft.engine !== 'demo'}
            <button
              type="button"
              disabled={busy || !selected?.available || !!problems}
              onclick={() => onapply(true, draft)}><Play />{t('Загрузить', 'Load')}</button
            >
          {/if}
        {/if}
        <button type="submit" class="primary" disabled={blocked}>
          <Check />{deferrable
            ? t('Применить после ответа', 'Apply after reply')
            : modelsPage
              ? t('Выбрать для чата', 'Use for chat')
              : t('Сохранить', 'Save')}
        </button>
      </footer>
    </div>
  </div>
</form>

<style>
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
  .scope {
    padding: 10px 12px;
    background: var(--surface-1);
    margin-bottom: 14px;
  }
  .scope p {
    margin: 8px 0 0;
    font-size: 0.8571rem;
  }
  .scope-controls {
    flex-wrap: wrap;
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
    margin-bottom: 8px;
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
    padding: 20px 10px 12px;
    border-right: 1px solid var(--border-1);
    background: var(--surface-1);
    overflow: auto;
  }
  aside h2,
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
    padding: 9px 10px;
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
  .model-detail {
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
  .metric {
    display: flex;
    gap: 12px;
    overflow-wrap: anywhere;
    align-items: center;
    justify-content: space-between;
    border-top: 1px solid var(--border-1);
    padding: 10px 0;
  }
  .plan {
    min-width: min(150px, 100%);
    max-height: 23vh;
    overflow: auto;
    overflow-wrap: anywhere;
  }
  .plan div {
    margin-top: 5px;
  }
  .plan summary {
    color: var(--accent-text);
  }
  footer {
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
    aside h2 {
      font-size: min(1.2857rem, 20px);
    }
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
    aside h2,
    .list .eyebrow,
    .list .sub,
    .list small {
      display: none;
    }
    .models aside {
      flex-direction: column;
      align-items: stretch;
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
