<script lang="ts">
  import { resultKeys } from './resultKeys'
  const searchKeys = resultKeys('.tool-list .card')
  import { tick } from 'svelte'
  import Row from './Row.svelte'
  import Help from './Help.svelte'
  import { ArrowUpRight, Check, Plus, RotateCw, Search, Trash2, X } from 'lucide-svelte'
  import type { CustomTool, Settings } from './contract'
  import type { T } from './help'
  import {
    access,
    codeNotice,
    monitorTools,
    parameters,
    purpose,
    reasons,
    toolNotice,
    visible,
  } from './toolInfo.svelte'

  let {
    t,
    settings,
    builtins,
    catalog,
    toggle,
    change,
  }: {
    t: T
    settings: Settings
    builtins: string[]
    catalog: CustomTool[]
    toggle: (name: string) => void
    change: (tools: CustomTool[], removed?: string) => void
  } = $props()
  const diagnostics = monitorTools(() => ({ settings, tools_catalog: catalog }))
  let names = $derived([...catalog.map((c) => c.name), ...builtins])
  let statuses = $derived(new Map(diagnostics.report?.tools.map((row) => [row.name, row])))
  let search = $state('')
  let selected = $state('')
  let creating = $state(false)
  let removing = $state(false)
  let description = $state('')
  let code = $state('')
  let runner = $state<CustomTool['runner']>('run_bash')
  let dialog: HTMLDialogElement
  let nameInput = $state<HTMLInputElement>()
  let chosen = $derived(catalog.find((tool) => tool.name === selected))
  let row = $derived(statuses.get(selected))
  const encoder = new TextEncoder()
  function issue() {
    if (!/^custom_[a-z][a-z0-9_]{0,55}$/.test(selected))
      return t(
        'После custom_ укажите от 1 до 56 строчных латинских букв, цифр или знаков _. Начните с буквы.',
        'After custom_ use 1 to 56 lowercase letters, digits or underscores, starting with a letter.',
      )
    if (names.includes(selected)) return t('Имя уже занято.', 'Name already in use.')
    if (!description.trim() || encoder.encode(description.trim()).length > 512)
      return t('Введите описание до 512 байт UTF-8.', 'Enter a description up to 512 UTF-8 bytes.')
    if (!code.trim() || encoder.encode(code).length > 16384)
      return t('Введите код до 16 КиБ UTF-8.', 'Enter code up to 16 KiB UTF-8.')
    if (visible(code) !== code || visible(description) !== description)
      return t('Удалите скрытые управляющие символы.', 'Remove hidden control characters.')
    return ''
  }
  let error = $derived(creating ? issue() : '')
  let title = $derived(creating ? t('Добавить инструмент', 'Add tool') : selected)
  function label(name: string) {
    return catalog.find((tool) => tool.name === name)?.description ?? purpose(t, name)
  }
  let filtered = $derived(
    names.filter((name) => (name + ' ' + label(name)).toLowerCase().includes(search.trim().toLowerCase())),
  )
  async function show(name?: string) {
    creating = !name
    removing = false
    selected = name ?? 'custom_'
    description = ''
    code = ''
    runner = 'run_bash'
    await tick()
    dialog.showModal()
    dialog.scrollTop = 0
    if (creating) nameInput?.focus()
  }
  function add() {
    if (error || catalog.length >= 32) return
    change([...catalog, { name: selected, description: description.trim(), runner, code }])
    search = ''
    dialog.close()
  }
  function remove() {
    if (!chosen || !removing) return
    change(
      catalog.filter((tool) => tool.name !== selected),
      selected,
    )
    dialog.close()
  }
</script>

<div class="manage row">
  <div class="grow row" data-help-trigger role="group" aria-label={t('Поиск инструментов', 'Search tools')}>
    <label class="search grow">
      <Search />
      <input
        type="search"
        aria-label={t('Поиск инструментов', 'Search tools')}
        placeholder={t('Название или описание', 'Name or description')}
        bind:value={search}
        onkeydown={searchKeys}
      />
    </label>
    <Help {t} field="tool.search" />
  </div>
  <button type="button" disabled={catalog.length >= 32} onclick={() => show()}
    ><Plus />{t('Добавить инструмент', 'Add tool')}</button
  >
</div>
{#if catalog.length >= 32}<p class="sub">
    {t(
      'Достигнут лимит в 32 пользовательских инструмента.',
      'The limit of 32 custom tools has been reached.',
    )}
  </p>{/if}
<div class="row summary sub">
  <span class="grow" aria-live="polite">
    {#if diagnostics.report}
      {t('Доступно для запроса', 'Available to request')} · {diagnostics.report.tools.filter(
        (tool) => tool.available,
      ).length} / {names.length}
    {:else if diagnostics.pending}{t('Проверка доступности…', 'Checking availability…')}
    {:else}{t('Ошибка проверки', 'Check failed')} · {diagnostics.error}{/if}
  </span>
  <button
    type="button"
    class="icon"
    title={t('Проверить заново', 'Check again')}
    aria-label={t('Проверить заново', 'Check again')}
    onclick={diagnostics.refresh}><RotateCw class={diagnostics.pending ? 'spin' : ''} /></button
  >
</div>

<div class="tool-list panel">
  {#each filtered as name (name)}
    {@const status = statuses.get(name)}
    {@const id = 'description-' + name}
    <div class="item" role="group" data-help-trigger aria-label={label(name)}>
      <input
        type="checkbox"
        aria-label={name}
        aria-describedby={id}
        checked={settings.tools.includes(name)}
        onchange={() => toggle(name)}
      />
      <button
        type="button"
        class="card"
        onkeydown={searchKeys}
        aria-label={t('Карточка', 'Tool details') + ' · ' + name}
        title={t('Открыть карточку', 'View details')}
        aria-haspopup="dialog"
        onclick={() => show(name)}
      >
        <span class="title">{label(name)}</span>
        <code
          >{name}{#if status}
            · {parameters(t, status)}{/if}</code
        >
        <span {id} class="sub" class:good={status?.available}>
          {#if status}{status.available ? t('Доступен', 'Available') : reasons(t, status)}{/if}
        </span>
        {#if status}<span class="sub rights">{access(t, status)}</span>{/if}
        <ArrowUpRight />
      </button>
      <Help
        {t}
        field="agent.tool"
        subject={label(name) + ' · ' + name}
        current={settings.tools.includes(name) ? t('Вкл.', 'On') : t('Выкл.', 'Off')}
        details={toolNotice(t, name, settings.policy === 'host')}
      />
    </div>
  {:else}
    <p class="empty sub" role="status">{t('Совпадений нет', 'No matches')}</p>
    <button type="button" onclick={() => (search = '')}>{t('Очистить поиск', 'Clear search')}</button>
  {/each}
</div>

<dialog bind:this={dialog} aria-label={title}>
  <header>
    <h2>{title}</h2>
    <button class="icon" type="button" aria-label={t('Закрыть', 'Close')} onclick={() => dialog.close()}
      ><X /></button
    >
  </header>
  {#if creating}
    <p class="sub">
      {t(
        'Инструмент появится в общем каталоге выключенным. Включите его в нужном профиле и сохраните настройки. Модель получит имя и описание. Код запускается без аргументов от модели. В Full access он работает с правами пользователя, в остальных режимах — в песочнице.',
        'New tools are disabled by default. Enable this tool in a profile and save settings. The model receives its name and description. The code runs without model-supplied arguments. Full access runs it as your user. Other modes use the sandbox.',
      )}
    </p>
    <Row {t} field="tool.name" value={selected}>
      <input
        bind:this={nameInput}
        dir="ltr"
        spellcheck="false"
        maxlength="63"
        bind:value={selected}
        onkeydown={(e) => {
          if (e.key === 'Enter') e.preventDefault()
        }}
      />
    </Row>
    <Row {t} field="tool.description" value={description}>
      <textarea rows="2" bind:value={description}></textarea>
    </Row>
    <Row {t} field="tool.runner" value={runner}>
      <select bind:value={runner}
        ><option value="run_bash">Bash</option><option value="run_python">Python 3</option></select
      >
    </Row>
    <Row {t} field="tool.code" value={code} wide>
      <textarea dir="ltr" spellcheck="false" class="mono" rows="5" bind:value={code}></textarea>
    </Row>
    <p class="sub">{codeNotice(t, settings.policy === 'host')}</p>
    <div class="sub" aria-live="polite">{error}</div>
    <footer>
      <button type="button" onclick={() => dialog.close()}>{t('Отмена', 'Cancel')}</button>
      <button type="button" class="primary" disabled={!!error} onclick={add}
        ><Plus />{t('Добавить', 'Add')}</button
      >
    </footer>
  {:else}
    <p>{label(selected)}</p>
    {#if row}
      <div class="facts panel">
        <strong class:good={row.available}
          >{row.available ? t('Доступен для запроса', 'Available to request') : reasons(t, row)}</strong
        >
        <span>{access(t, row)}</span>
        <span>{t('Параметры', 'Parameters')} · <code>{parameters(t, row)}</code></span>
      </div>
    {:else if diagnostics.pending}<p>{t('Проверка доступности…', 'Checking availability…')}</p>
    {:else}<p class="error">{diagnostics.error}</p>{/if}
    <p class="sub">{toolNotice(t, selected, settings.policy === 'host')}</p>
    {#if chosen}
      <strong>{chosen.runner === 'run_bash' ? 'Bash' : 'Python 3'}</strong>
      <pre dir="ltr">{visible(chosen.code)}</pre>
    {/if}
    {#if row}
      <details>
        <summary>{t('Схема для модели и ограничения', 'Model schema and limits')}</summary>
        <pre dir="ltr">{JSON.stringify(row.schema, null, 2)}</pre>
        {#if row.limits && Object.keys(row.limits).length}<pre dir="ltr">{JSON.stringify(
              row.limits,
              null,
              2,
            )}</pre>{/if}
      </details>
    {/if}
    {#if removing}
      <p class="error">
        {t(
          'Удалить инструмент из каталога и всех профилей после сохранения настроек?',
          'Remove this tool from the catalog and all profiles when you save settings?',
        )}
      </p>
      <footer>
        <button type="button" onclick={() => (removing = false)}>{t('Отмена', 'Cancel')}</button>
        <button type="button" class="danger" onclick={remove}><Trash2 />{t('Удалить', 'Delete')}</button>
      </footer>
    {:else}
      <footer>
        {#if chosen}<button type="button" class="danger" onclick={() => (removing = true)}
            ><Trash2 />{t('Удалить инструмент', 'Delete tool')}</button
          >{/if}
        <button type="button" onclick={() => toggle(selected)}
          >{settings.tools.includes(selected) ? t('Выключить', 'Disable') : t('Включить', 'Enable')}</button
        >
        <button type="button" class="primary" onclick={() => dialog.close()}
          ><Check />{t('Готово', 'Done')}</button
        >
      </footer>
    {/if}
  {/if}
</dialog>

<style>
  .manage {
    flex-wrap: wrap;
    margin: 16px 0 6px;
  }
  .summary {
    margin-bottom: 4px;
  }
  .item {
    display: flex;
    align-items: flex-start;
    gap: 4px;
    padding-left: 9px;
  }
  .item + .item {
    border-top: 1px solid var(--border-1);
  }
  .item input {
    flex: none;
    min-height: 0;
    width: 16px;
    height: 16px;
    margin: 14px 0;
    cursor: pointer;
    accent-color: var(--accent-text);
  }
  .card {
    display: grid;
    flex: 1;
    grid-template-columns: minmax(0, 1.3fr) minmax(0, 1fr) auto;
    align-items: start;
    gap: 4px 12px;
    text-align: left;
    padding: 11px 8px;
    border: none;
    background: transparent;
    overflow-wrap: anywhere;
    line-height: 1.4;
  }
  .card :global(svg) {
    grid-column: 3;
    grid-row: 1;
    color: var(--text-3);
  }
  .card code {
    grid-column: 1;
    grid-row: 2;
    color: var(--text-3);
  }
  .card .sub {
    grid-column: 2;
    grid-row: 1;
  }
  .card .rights {
    grid-row: 2;
  }
  .good {
    color: var(--accent-text);
  }
  .empty {
    padding: 10px;
    margin: 0;
  }
  .tool-list {
    container-type: inline-size;
  }
  @container (max-width: 32rem) {
    .card {
      grid-template-columns: minmax(0, 1fr) auto;
    }
    .card :global(svg) {
      grid-column: 2;
    }
    .card .sub {
      grid-column: 1;
      grid-row: auto;
    }
  }
  dialog {
    width: min(94vw, 42rem);
    overflow-wrap: anywhere;
  }
  dialog input,
  dialog textarea,
  dialog select {
    width: 100%;
    resize: vertical;
  }
  .manage > .grow {
    min-width: min(100%, 14rem);
  }
  .item :global(.help) {
    margin: 10px 6px 0 0;
  }
  .facts {
    display: grid;
    gap: 5px;
    padding: 12px;
    background: var(--surface-1);
    margin-bottom: 14px;
  }
  .error,
  pre {
    padding: 10px;
    border-radius: 6px;
    margin: 12px 0;
  }
  pre {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    background: var(--surface-2);
  }
  footer {
    flex-wrap: wrap;
  }
</style>
