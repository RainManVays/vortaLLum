<script lang="ts">
  import { onMount, tick, untrack } from 'svelte'
  import { ArrowLeft, ArrowRight, Check, FileSearch, FolderOpen, Play, RotateCw } from 'lucide-svelte'
  import logo from '../src-tauri/icons/icon.png'
  import { api, engineName, errorHint, memory, modeName, modelName } from './backend'
  import type { Settings, Model, Hardware, Estimate } from './contract'
  import { locale, type T } from './help'
  import HardwareInfo from './HardwareInfo.svelte'
  import Row from './Row.svelte'

  type Mode = Settings['mode']
  type Draft = {
    settings: Settings
    checked: number
    complete: boolean
    server: string | null
    found?: { server: string | null; folder: string | null }
    paths: Record<string, Record<Mode, string>>
    probe: (Record<Mode, boolean> & { version: string; gpu_ids: string[] }) | null
    hw: Hardware | null
    estimate: (Estimate & { reserve_mib?: number; ram_reserve_mib?: number; vram_budget_mib?: number }) | null
    models: (Model & { problems?: string[] })[]
    error: string | null
  }
  let {
    t: translate,
    initial,
    oncomplete,
  }: { t: T; initial: Draft; oncomplete: () => Promise<void> } = $props()
  let draft = $state<Draft>($state.snapshot(untrack(() => initial)))
  let s = $derived(draft.settings)
  let t = $derived(s.locale && s.locale !== 'system' ? locale(s.locale) : translate)
  const modes: Mode[] = ['cpu', 'auto', 'hybrid']
  const engines: Settings['engine'][] = ['native', 'bigmoe']
  let titles = $derived([
    t('Оборудование', 'Hardware'),
    t('Движок', 'Engine'),
    t('Папка моделей', 'Models folder'),
    t('Модель и запуск', 'Model and launch'),
  ])
  let modal: HTMLDialogElement
  let panel: HTMLElement
  let heading: HTMLHeadingElement
  let fields: HTMLFormElement
  let pending = $state('')
  let issue = $state(untrack(() => initial.error) ?? '')
  let saving = $state(false)
  let writes = Promise.resolve()
  let revision = 0

  function progress(value: Draft) {
    const { checked, probe, settings } = value
    if (checked < 2) return checked
    if (!engines.includes(settings.engine) || !value.server) return 1
    if (!probe?.[settings.mode]) return 1
    if (
      settings.mode !== 'cpu' &&
      !(settings.gpu_id ? probe.gpu_ids.includes(settings.gpu_id) : probe.gpu_ids.length === 1)
    )
      return 1
    if (checked >= 3 && !value.models.some((m) => m.available)) return 2
    if (checked === 4 && !value.models.some((m) => m.available && m.id === settings.preset)) return 3
    return checked
  }
  let passed = $derived(progress(draft))
  let step = $state(Math.min(4, untrack(() => progress(initial)) + 1))
  let probe = $derived(draft.probe)
  let devices = $derived(probe?.gpu_ids ?? [])
  let gpu = $derived(draft.hw?.gpus.find((v) => v.id === s.gpu_id))
  let cpus = $derived(draft.hw?.logical_cpus ?? s.threads)
  let available = $derived(draft.models.filter((m) => m.available))
  let model = $derived(available.find((m) => m.id === s.preset))
  let windowLimit = $derived(Math.min(262144, model?.context_train ?? 262144))
  let suggested = $derived(draft.paths?.[s.engine]?.[s.mode] ?? '')
  let ready = $derived(!pending && passed >= step)
  let missingData = $derived(
    draft.hw &&
      (!draft.hw.cpu_name ||
        !draft.hw.physical_cores ||
        draft.hw.ram_available_mib == null ||
        draft.hw.ram_total_mib == null ||
        draft.hw.gpus.some((g) => !g.shared && (g.free_mib == null || g.total_mib == null))),
  )

  onMount(() => {
    if (!engines.includes(s.engine)) engine('native')
    if (step === 4 && !model) chooseFallback()
    modal.showModal()
    heading.focus()
    return () => modal.close()
  })

  function key(event: KeyboardEvent) {
    if (!modal?.open || modal.querySelector('dialog[open]')) return
    if (event.key === 'F1') {
      event.preventDefault()
      const group = (event.target as HTMLElement)?.closest('[role=group]')
      const help =
        group?.querySelector<HTMLButtonElement>('.help') ?? modal.querySelector<HTMLButtonElement>('.help')
      help?.click()
    } else if (
      event.key === 'Escape' ||
      (event.altKey && event.key === 'Home') ||
      ((event.ctrlKey || event.metaKey) && ['Comma', 'KeyN', 'KeyS', 'KeyK'].includes(event.code))
    ) {
      event.preventDefault()
    }
  }

  function args() {
    return { settings: $state.snapshot(draft.settings), server: draft.server }
  }

  // Persist edits in order. Only an explicit check can unlock another step.
  function changed(through: number) {
    issue = ''
    draft.checked = Math.min(draft.checked, through)
    if (through < 4) draft.estimate = null
    if (through < 3) draft.models = []
    if (through < 2) draft.probe = null
    const id = ++revision
    const inputs = args()
    saving = true
    writes = writes.then(async () => {
      if (id !== revision) return
      try {
        const saved = await api<Draft>('setup_save', inputs)
        if (id === revision) draft.checked = Math.min(draft.checked, saved.checked)
      } catch (e) {
        if (id === revision) issue = String(e)
      } finally {
        if (id === revision) saving = false
      }
    })
  }

  function engine(value: Settings['engine']) {
    s.engine = value
    s.mode = 'cpu'
    s.gpu_id = null
    draft.server = null
    changed(1)
  }

  function mode(value: Mode) {
    const replace = step === 2 && (!draft.server || draft.server === suggested)
    s.mode = value
    if (replace) draft.server = null
    s.gpu_id = value !== 'cpu' && !replace && devices.length === 1 ? devices[0] : null
    changed(replace ? 1 : 3)
  }

  function selectModel(v: Model) {
    s.preset = v.id
    s.context = Math.max(
      512,
      Math.min(v.recommended?.context ?? v.context ?? 8192, v.context_train ?? 262144, 262144),
    )
    s.max_tokens = Math.min(s.max_tokens || 1024, s.context - 1)
    changed(3)
  }

  function chooseFallback() {
    if (available.length) selectModel(available.reduce((a, b) => (a.bytes <= b.bytes ? a : b)))
  }

  function number(
    key: 'threads' | 'context' | 'max_tokens' | 'vram_target_mib' | 'reserve_mib',
    input: HTMLInputElement,
  ) {
    s[key] = input.valueAsNumber
    changed(3)
  }

  async function pick(server: boolean) {
    if (pending) return
    pending = t('Выбор пути…', 'Choosing a path…')
    try {
      await writes
      const path = await api<string | null>(server ? 'pick_server' : 'pick_folder')
      if (!path) return
      if (server) draft.server = path
      else s.models_root = path
      changed(server ? 1 : 2)
    } catch (e) {
      issue = String(e)
    } finally {
      pending = ''
    }
  }

  async function move(to: number) {
    if (pending || to === step || to < 1 || to > Math.min(4, passed + 1)) return
    step = to
    issue = ''
    await tick()
    panel.scrollTop = 0
    heading.focus()
  }

  async function check() {
    if (pending || !fields.reportValidity()) return
    pending = t('Проверяем…', 'Checking…')
    issue = ''
    try {
      await writes
      draft = await api<Draft>('setup_check', { ...args(), step })
      issue = draft.error ?? ''
      if (!issue && step === 2 && s.mode !== 'cpu' && devices.length === 1 && s.gpu_id !== devices[0]) {
        s.gpu_id = devices[0]
        changed(3)
      }
      if (!issue && step === 3 && !model) chooseFallback()
      await writes
      await tick()
      if (step === 4 && draft.estimate) panel.scrollTop = panel.scrollHeight
    } catch (e) {
      issue = String(e)
    } finally {
      pending = ''
    }
  }

  async function finish() {
    if (pending || passed !== 4 || step !== 4) return
    pending = t('Повторная проверка и запуск…', 'Rechecking and opening…')
    issue = ''
    try {
      await writes
      if (!draft.complete) {
        await api('setup_finish', args())
        draft.complete = true
      }
      await oncomplete()
    } catch (e) {
      if (!draft.complete) {
        try {
          draft = await api<Draft>('setup_state')
          step = Math.min(4, progress(draft) + 1)
          panel.scrollTop = 0
        } catch {
          /* Keep the original error and the editable draft. */
        }
      }
      issue = String(e)
    } finally {
      pending = ''
    }
  }

  function hint(code: string) {
    const messages: Record<string, string> = {
      runtime_missing: t('Проверьте путь к исполняемому файлу сервера.', 'Check the server executable path.'),
      runtime_not_executable: t(
        'Файл недоступен для запуска. Выберите исполняемую сборку.',
        'The file is not executable. Select a runnable build.',
      ),
      runtime_version_unavailable: t(
        'Версия сервера неизвестна. Выберите совместимую сборку.',
        'Could not identify the server version. Choose a compatible build.',
      ),
      runtime_changed: t('Сервер изменился. Проверьте его повторно.', 'The server changed. Check it again.'),
      probe_failed: t(
        'Сбой проверки сервера. Попробуйте другую сборку.',
        'Server check failed. Try another build.',
      ),
      models_root_unreadable: t(
        'Укажите полный путь к папке с доступом на чтение.',
        'Choose an absolute path to a readable folder.',
      ),
      models_unavailable: t(
        'В папке нет полных моделей GGUF. Проверьте части файлов или выберите другую папку.',
        'No complete GGUF model found. Check the parts or choose another folder.',
      ),
      invalid_config: t(
        'Проверьте диапазоны полей и лимит ответа.',
        'Review field ranges and response length.',
      ),
      setup_order: t('Вернитесь к первому незавершённому шагу.', 'Return to the first incomplete step.'),
    }
    return (
      messages[code.split(':')[0]] ??
      (errorHint(code, t) ||
        t('Проверьте выбранные значения и повторите проверку.', 'Review your choices and check again.'))
    )
  }
</script>

<svelte:window onkeydowncapture={key} />
<dialog
  class="wizard"
  bind:this={modal}
  aria-label={t('Первый запуск', 'First launch')}
  oncancel={(event) => event.preventDefault()}
>
  <div class="shell">
    <header>
      <div class="row"><img src={logo} alt="" /><strong>vortaLLum</strong></div>
      <span class="sub">{t('Первый запуск', 'First launch')}</span>
    </header>
    <div class="body">
      <nav aria-label={t('Шаги настройки', 'Setup steps')}>
        {#each titles as title, i}
          <button
            type="button"
            aria-current={step === i + 1 ? 'step' : undefined}
            class:current={step === i + 1}
            class:passed={passed > i}
            disabled={!!pending || i > passed || draft.complete}
            onclick={() => move(i + 1)}
          >
            <span class="index"
              >{#if i < passed}<Check />{:else}{i + 1}{/if}</span
            >
            <span>{title}</span>
          </button>
        {/each}
        <small
          >{saving
            ? t('Сохраняем…', 'Saving…')
            : t('Прогресс сохраняется автоматически.', 'Progress is saved automatically.')}</small
        >
      </nav>
      <main bind:this={panel}>
        <div class="eyebrow">{t('Шаг', 'Step')} {step} {t('из', 'of')} 4</div>
        <h1 tabindex="-1" bind:this={heading}>{titles[step - 1]}</h1>
        <form
          bind:this={fields}
          onsubmit={(e) => {
            e.preventDefault()
            check()
          }}
        >
          <fieldset disabled={!!pending || draft.complete}>
            {#if step === 1}
              <p>
                {t(
                  'Определим доступные процессоры и память. Эти данные помогут выбрать режим запуска.',
                  'Check the available processors and memory to choose a launch mode.',
                )}
              </p>
              <section class="panel prerequisites">
                <strong>{t('Подготовьте файлы для запуска', 'Prepare files for setup')}</strong>
                <ul>
                  <li>
                    {t(
                      'Исполняемый файл llama-server или bmoe-server',
                      'A llama-server or bmoe-server executable',
                    )}<br />
                    <span class="sub"
                      >{probe
                        ? t('Проверен', 'Verified')
                        : draft.found?.server === (draft.server ?? suggested)
                          ? t('Файл найден', 'File found')
                          : t('Проверьте путь', 'Check path')} ·
                      <code>{(draft.server ?? suggested) || '—'}</code></span
                    >
                  </li>
                  <li>
                    {t('Папка с моделью GGUF', 'A folder containing a GGUF model')}<br />
                    <span class="sub"
                      >{draft.found?.folder === s.models_root
                        ? t('Папка найдена', 'Folder found')
                        : t('Проверьте путь', 'Check path')} ·
                      <code>{s.models_root || '—'}</code>{#if available.length}
                        · {t('Доступно моделей', 'Available models')} · {available.length}{/if}</span
                    >
                  </li>
                </ul>
                <details>
                  <summary>{t('Где искать файлы', 'Where to find the files')}</summary>
                  <p>
                    {t(
                      'Клиент поставляется отдельно. В файловом менеджере откройте папку установленного движка и найдите файл сервера по имени. Проверьте право на запуск в свойствах файла. В папке моделей найдите .gguf и все части разделённой модели.',
                      'The client ships separately. In the file manager, search the installed engine folder for the server by name. Check execute permission in file properties. Locate the .gguf file and all parts of a split model in your models folder.',
                    )}
                  </p>
                  <p>
                    {t(
                      'Подтвердите пути на следующих шагах. Проверка сервера запустит выбранный файл.',
                      'Confirm the paths in the next steps. The server check will run the selected executable.',
                    )}
                  </p>
                </details>
              </section>
              <Row {t} field="locale" value={s.locale}>
                <select
                  value={s.locale}
                  onchange={(e) => {
                    s.locale = e.currentTarget.value as Settings['locale']
                    changed(4)
                  }}
                >
                  <option value="system">{t('Системный', 'System')}</option><option value="ru">Русский</option
                  ><option value="en">English</option>
                </select>
              </Row>
              <HardwareInfo {t} hw={draft.hw ?? undefined} />
              {#if missingData}
                <p class="sub">
                  {t(
                    'Нет данных по части оборудования. Нажмите «Проверить» для повторного измерения.',
                    'Some readings are unavailable. Select Check to measure again.',
                  )}
                </p>
              {/if}
            {:else if step === 2}
              <Row {t} field="engine" value={engineName(s.engine, t)}>
                <select
                  value={s.engine}
                  onchange={(e) => engine(e.currentTarget.value as Settings['engine'])}
                >
                  {#each engines as id}<option value={id}>{engineName(id, t)}</option>{/each}
                </select>
              </Row>
              {@render placement()}
              <Row {t} field="setup.server" wide value={draft.server ?? suggested}>
                <input
                  class="grow mono"
                  required
                  value={draft.server ?? suggested}
                  oninput={(e) => {
                    draft.server = e.currentTarget.value
                    changed(1)
                  }}
                />
                <button type="button" onclick={() => pick(true)}
                  ><FileSearch />{t('Выбрать файл', 'Choose file')}</button
                >
              </Row>
              <p class="sub">
                {t(
                  'Проверка запускает выбранный файл для определения версии и устройств. Выбирайте доверенную сборку.',
                  'The check runs the selected file to identify its version and devices. Choose a trusted build.',
                )}
              </p>
              {#if draft.server !== null && draft.server !== suggested && suggested}
                <button
                  type="button"
                  onclick={() => {
                    draft.server = null
                    changed(1)
                  }}>{t('Вернуть предложенный путь', 'Restore suggested path')}</button
                >
              {/if}
              {#if probe}
                <div class="panel result">
                  <strong>{engineName(s.engine, t)} · {probe.version}</strong>
                  <div>
                    {modes
                      .filter((m) => probe?.[m])
                      .map((m) => modeName(m, t))
                      .join(' · ')}
                  </div>
                  {#if !devices.length}
                    <span class="sub"
                      >{t(
                        'Сборка не обнаружила совместимых GPU. Доступен CPU.',
                        'This build found no compatible GPUs. CPU is available.',
                      )}</span
                    >
                  {/if}
                  {#if !probe[s.mode]}
                    <div class="error">
                      {t(
                        'Этот режим недоступен для выбранной сборки. Смените сервер или режим.',
                        'This mode is unavailable in the selected build. Change the server or mode.',
                      )}
                    </div>
                    <button type="button" onclick={() => mode('cpu')}>{t('Выбрать CPU', 'Use CPU')}</button>
                  {:else if s.mode !== 'cpu' && passed < 2}
                    <span>{t('Выберите одну из доступных видеокарт.', 'Select an available GPU.')}</span>
                  {/if}
                </div>
              {/if}
            {:else if step === 3}
              <Row {t} field="setup.root" wide value={s.models_root}>
                <input
                  class="grow mono"
                  required
                  value={s.models_root}
                  oninput={(e) => {
                    s.models_root = e.currentTarget.value
                    changed(2)
                  }}
                />
                <button type="button" onclick={() => pick(false)}
                  ><FolderOpen />{t('Выбрать папку', 'Choose folder')}</button
                >
              </Row>
              {#if draft.models.length}
                <h3>
                  {t('Доступные пресеты', 'Available presets')} · {available.length} / {draft.models.length}
                </h3>
                <ul>
                  {#each draft.models as v}
                    <li>
                      <span>{modelName(v, v.id)}</span>
                      <span class:problem={!v.available}>
                        {#if v.available}
                          {memory(v.bytes / 1048576, t)}
                        {:else}
                          {#each v.problems?.length ? v.problems : [v.problem ?? t('Недоступно', 'Unavailable')] as reason}
                            <span class="part"
                              >{reason.replace(/^missing_part: */, t('Отсутствует · ', 'Missing · '))}</span
                            >
                          {/each}
                        {/if}
                      </span>
                    </li>
                  {/each}
                </ul>
              {:else}
                <p class="sub">
                  {t(
                    'Выберите папку с файлами GGUF. Нужен хотя бы один полный комплект.',
                    'Choose a folder with at least one complete GGUF model.',
                  )}
                </p>
              {/if}
            {:else}
              <Row {t} field="setup.model" value={modelName(model, s.preset)}>
                <select
                  class="grow"
                  value={s.preset}
                  onchange={(e) => {
                    const v = available.find((m) => m.id === e.currentTarget.value)
                    if (v) selectModel(v)
                  }}
                >
                  {#each available as v}<option value={v.id}
                      >{modelName(v, v.id)} · {memory(v.bytes / 1048576, t)}</option
                    >{/each}
                </select>
              </Row>
              {@render placement()}
              <Row {t} field="ram_limit_mib" value={s.ram_limit_mib ?? t('Без лимита', 'Unlimited')}>
                <input
                  type="number"
                  min="1"
                  max="1048576"
                  placeholder={t('Без лимита', 'Unlimited')}
                  value={s.ram_limit_mib ?? ''}
                  oninput={(e) => {
                    s.ram_limit_mib = e.currentTarget.value === '' ? null : e.currentTarget.valueAsNumber
                    changed(3)
                  }}
                />
                {t('МиБ', 'MiB')}
              </Row>
              {#if s.mode !== 'cpu'}
                {#if s.mode === 'hybrid'}
                  <Row {t} field="vram_target_mib" value={s.vram_target_mib}>
                    <input
                      type="number"
                      min="1"
                      max={gpu?.total_mib ?? 1048576}
                      required
                      value={s.vram_target_mib}
                      oninput={(e) => number('vram_target_mib', e.currentTarget)}
                    />
                    <span class="sub">{t('МиБ', 'MiB')} · {t('До', 'Up to')} {memory(gpu?.total_mib, t)}</span
                    >
                  </Row>
                {/if}
                <Row {t} field="reserve_mib" value={s.reserve_mib}>
                  <input
                    type="number"
                    min="0"
                    max={s.vram_target_mib - 1}
                    required
                    value={s.reserve_mib}
                    oninput={(e) => number('reserve_mib', e.currentTarget)}
                  />
                  <span class="sub">{t('МиБ', 'MiB')}</span>
                </Row>
              {/if}
              <Row {t} field="threads_auto" value={String(s.threads_auto)}>
                <input
                  type="checkbox"
                  checked={s.threads_auto}
                  onchange={(e) => {
                    s.threads_auto = e.currentTarget.checked
                    if (s.threads_auto) s.threads = cpus
                    changed(3)
                  }}
                />
                <span>{t('Все доступные потоки', 'All available threads')} · {cpus}</span>
              </Row>
              <Row {t} field="threads" value={s.threads}>
                <input
                  type="number"
                  min="1"
                  max={cpus}
                  disabled={s.threads_auto}
                  required
                  value={s.threads_auto ? cpus : s.threads}
                  oninput={(e) => number('threads', e.currentTarget)}
                />
                <span class="sub">1–{cpus}</span>
              </Row>
              <Row {t} field="context" value={s.context}>
                <input
                  type="number"
                  min="512"
                  max={windowLimit}
                  required
                  value={s.context}
                  oninput={(e) => number('context', e.currentTarget)}
                />
                <span class="sub">512–{windowLimit}</span>
              </Row>
              <Row {t} field="max_tokens" value={s.max_tokens}>
                <input
                  type="number"
                  min="1"
                  max={s.context - 1}
                  required
                  value={s.max_tokens}
                  oninput={(e) => number('max_tokens', e.currentTarget)}
                />
                <span class="sub">1–{s.context - 1}</span>
              </Row>
              {#if draft.estimate}
                <HardwareInfo {t} estimate={draft.estimate} />
                <p class="sub">
                  {t('Резерв', 'Reserve')} · RAM {memory(draft.estimate.ram_reserve_mib, t)} · VRAM {memory(
                    draft.estimate.reserve_mib,
                    t,
                  )}
                </p>
              {/if}
            {/if}
          </fieldset>
        </form>
      </main>
    </div>
    <div class="feedback" aria-live="polite">
      {#if pending}<span>{pending}</span>
      {:else if issue}<div role="alert" class="error">{hint(issue)} <code>{issue}</code></div>
      {:else if passed >= step}<strong>✓ OK</strong>
      {:else}<span class="sub"
          >{t('Нажмите «Проверить», чтобы продолжить.', 'Select Check to continue.')}</span
        >{/if}
    </div>
    <footer>
      <button
        type="button"
        disabled={step === 1 || !!pending || draft.complete}
        onclick={() => move(Math.min(step - 1, passed + 1))}><ArrowLeft />{t('Назад', 'Back')}</button
      >
      <div class="grow"></div>
      <button type="button" disabled={!!pending || draft.complete} class:primary={!ready} onclick={check}
        ><RotateCw />{t('Проверить', 'Check')}</button
      >
      {#if step < 4}
        <button type="button" class:primary={ready} disabled={!ready} onclick={() => move(step + 1)}
          >{t('Далее', 'Next')}<ArrowRight /></button
        >
      {:else}
        <button type="button" class:primary={ready} disabled={!ready} onclick={finish}
          ><Play />{t('Запустить vortaLLum', 'Launch vortaLLum')}</button
        >
      {/if}
    </footer>
  </div>
</dialog>

{#snippet placement()}
  <Row {t} field="setup.mode" value={modeName(s.mode, t)}>
    <select value={s.mode} onchange={(e) => mode(e.currentTarget.value as Mode)}>
      {#each modes as id}
        <option value={id} disabled={step === 4 && !probe?.[id]}>{modeName(id, t)}</option>
      {/each}
    </select>
    {#if step === 4}
      <button type="button" class="plain" onclick={() => move(2)}
        >{t('Сменить сборку', 'Change build')}</button
      >
    {/if}
  </Row>
  {#if s.mode !== 'cpu' && devices.length}
    <Row {t} field="gpu_id" value={gpu?.name ?? s.gpu_id}>
      <select
        class="grow"
        value={s.gpu_id ?? ''}
        onchange={(e) => {
          s.gpu_id = e.currentTarget.value || null
          changed(3)
        }}
      >
        <option disabled value="">{t('Выберите GPU', 'Choose GPU')}</option>
        {#each devices as id, index}
          {@const card = draft.hw?.gpus.find((v) => v.id === id)}
          <option value={id}
            >{index + 1}. {card?.name ?? id} · {memory(card?.free_mib, t)} / {memory(
              card?.total_mib,
              t,
            )}</option
          >
        {/each}
      </select>
    </Row>
  {/if}
{/snippet}

<style>
  .prerequisites {
    padding: 12px;
    overflow-wrap: anywhere;
  }
  .prerequisites ul {
    padding-left: 20px;
    margin-block: 6px;
  }
  .prerequisites summary {
    color: var(--accent-text);
  }
  dialog.wizard[open]:modal {
    inset: 0;
    width: 100vw;
    max-width: 100vw;
    height: 100dvh;
    max-height: 100dvh;
    padding: clamp(8px, 3vw, 40px);
    margin: 0;
    border: 0;
    border-radius: 0;
    background: var(--surface-1);
    display: grid;
    place-items: center;
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: minmax(0, 1fr);
  }
  .shell {
    width: min(950px, 100%);
    height: min(692px, 100%);
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    background: var(--surface-2);
    border: 1px solid var(--border-2);
    border-radius: 15px;
    overflow: hidden;
  }
  header,
  footer,
  .feedback {
    margin: 0;
    padding: 16px 24px;
  }
  header {
    border-bottom: 1px solid var(--border-1);
  }
  header strong {
    font-size: 1.15rem;
    letter-spacing: -0.4px;
  }
  img {
    width: 30px;
    height: 30px;
    border-radius: 8px;
  }
  .body {
    display: grid;
    grid-template-columns: 220px minmax(0, 1fr);
    flex: 1;
    min-height: 0;
  }
  nav {
    background: var(--surface-1);
    padding: 20px 10px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    overflow: auto;
  }
  nav button {
    display: flex;
    justify-content: flex-start;
    text-align: left;
    border-color: transparent;
    background: transparent;
    padding: 10px;
  }
  nav .current {
    background: var(--surface-4);
    border-color: var(--border-2);
  }
  .index {
    display: grid;
    place-items: center;
    min-width: 28px;
    height: 28px;
    border-radius: 50%;
    border: 1px solid var(--border-2);
    font-variant-numeric: tabular-nums;
  }
  .current .index {
    background: var(--accent);
    color: var(--on-accent);
    border-color: transparent;
  }
  .passed:not(.current) .index,
  .feedback strong {
    color: var(--accent-text);
  }
  small {
    margin-top: auto;
    color: var(--text-3);
    padding: 12px;
  }
  main {
    position: relative;
    min-width: 0;
    overflow: auto;
    padding: 28px clamp(18px, 3vw, 42px);
  }
  h1 {
    margin: 6px 0 20px;
    outline: none;
  }
  h3,
  p {
    margin-top: 14px;
  }
  fieldset {
    border: 0;
    padding: 0;
    margin: 0;
    min-width: 0;
  }
  .result {
    margin-top: 16px;
    display: grid;
    gap: 7px;
    padding: 14px;
    overflow-wrap: anywhere;
  }
  .feedback {
    padding-block: 10px;
    max-height: 21vh;
    overflow: auto;
    border-block: 1px solid var(--border-1);
    overflow-wrap: anywhere;
  }
  .error {
    padding: 8px;
    border-radius: var(--r-control);
  }
  footer {
    flex-wrap: wrap;
  }
  ul {
    list-style: none;
    padding: 0;
  }
  li {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    border-bottom: 1px solid var(--border-1);
    padding: 8px 0;
    overflow-wrap: anywhere;
  }
  li span:last-child {
    color: var(--text-3);
    text-align: right;
  }
  li span.problem {
    color: var(--warn-text);
  }
  .part {
    display: block;
  }
  @media (max-width: 760px) {
    .body {
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: auto minmax(0, 1fr);
    }
    nav {
      display: grid;
      grid-template-columns: 1fr 1fr;
      padding: 6px;
    }
    nav button {
      font-size: 0.875rem;
      min-height: 28px;
      padding: 3px;
    }
    .index {
      min-width: 22px;
      height: 22px;
    }
    small {
      display: none;
    }
    main,
    header,
    footer,
    .feedback {
      padding: 10px 12px;
    }
    footer {
      gap: 5px;
    }
  }
</style>
