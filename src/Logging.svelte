<script lang="ts">
  import { FolderOpen, TriangleAlert } from 'lucide-svelte'
  import { onMount } from 'svelte'
  import { api } from './backend'
  import type { Profiles } from './contract'
  import type { T } from './help'
  import { traceActive } from './trace.svelte'
  import { defaultLog, logLimits, validLimit } from './changes'
  import Row from './Row.svelte'

  type Config = NonNullable<Profiles['logging']>
  let { t, profiles = $bindable() }: { t: T; profiles: Profiles } = $props()
  const levels = ['off', 'error', 'warn', 'info', 'debug', 'trace'] as const
  let config = $derived(profiles.logging ?? defaultLog)
  const tracing = traceActive(() => config)
  const expired = $derived(config.level === 'trace' && !tracing.active)
  let timed = $state(false)
  let path = $state('')
  let issue = $state('')
  const valid = $derived(validLimit('size_mib', config.size_mib) && validLimit('files', config.files))
  let warning: HTMLDialogElement
  const label = (level: Config['level']) => (level === 'off' ? t('Выключено', 'Off') : level.toUpperCase())

  onMount(() => {
    api<string>('log_path')
      .then((value) => (path = value))
      .catch((e) => (issue = String(e)))
  })

  async function openFolder() {
    issue = ''
    try {
      await api('open_logs')
    } catch (e) {
      issue = String(e)
    }
  }

  function chooseLevel(input: HTMLSelectElement) {
    const level = input.value as Config['level']
    if (level === 'trace' && !tracing.active) {
      timed = false
      input.value = expired ? 'off' : config.level
      warning.showModal()
      return
    }
    profiles.logging = { ...config, level, trace_until: undefined }
  }

  function setLimit(input: HTMLInputElement, key: 'files' | 'size_mib') {
    profiles.logging = { ...config, [key]: input.valueAsNumber }
  }
</script>

<Row {t} field="logging.level" value={label(expired ? 'off' : config.level)}>
  <select value={expired ? 'off' : config.level} onchange={(e) => chooseLevel(e.currentTarget)}>
    {#each levels as level}
      <option value={level}>{label(level)}</option>
    {/each}
  </select>
</Row>
{#if tracing.active}
  <p class="sensitive" role="status">
    <TriangleAlert size={18} />
    {t(
      'TRACE записывает личные данные всех чатов. Выключите его после диагностики.',
      'TRACE records private data from all chats. Turn it off after diagnostics.',
    )}
  </p>
  {#if config.trace_until}
    <p>
      {t('Запись завершится', 'Recording stops at')}
      {new Date(config.trace_until).toLocaleString(t('ru', 'en'))}
    </p>
  {/if}
{:else}
  <p class="sub">
    {t(
      'Содержимое переписки записывается только при включённом TRACE.',
      'Only TRACE records conversation content.',
    )}
  </p>
{/if}
{#each ['size_mib', 'files'] as key}
  {@const size = key === 'size_mib'}
  {@const field = size ? 'size_mib' : 'files'}
  {@const units = size ? t('МиБ', 'MiB') : t('включая текущий', 'including the current file')}
  {@const invalid = !validLimit(field, config[field])}
  <Row
    {t}
    field={size ? 'logging.size_mib' : 'logging.files'}
    value={invalid ? '—' : config[field] + ' ' + units}
  >
    <input
      type="number"
      min="1"
      max={logLimits[field]}
      aria-invalid={invalid}
      step="1"
      required
      value={Number.isFinite(config[field]) ? config[field] : ''}
      oninput={(e) => setLimit(e.currentTarget, field)}
    />
    <span class="sub">{units}</span>
    {#if invalid}
      <span class="sensitive" role="alert"
        >{t('Укажите целое число от 1 до ', 'Enter a whole number from 1 to ')}{logLimits[field]}</span
      >
    {/if}
  </Row>
{/each}
<p class="sub">
  {t('Максимальный объём', 'Maximum size')} · {valid ? config.size_mib * config.files : '—'}
  {t('МиБ', 'MiB')}.
  {t(
    'При заполнении удаляется самый старый файл. Выключение сохраняет существующие журналы.',
    'The oldest file is removed at the limit. Switching off keeps existing logs.',
  )}
</p>
<div class="folder">
  {#if path}<code>{path}</code>{/if}
  <button type="button" class="secondary" onclick={openFolder}>
    <FolderOpen size={16} />{t('Открыть папку журналов', 'Open log folder')}
  </button>
</div>
{#if issue}<p class="sensitive" role="alert">{issue}</p>{/if}

<dialog bind:this={warning} aria-label={t('Включить TRACE?', 'Enable TRACE?')}>
  <h2>{t('Включить TRACE?', 'Enable TRACE?')}</h2>
  <p>
    {t(
      'В локальные файлы попадут история чатов, инструкции, запросы и ответы модели, доступные рассуждения, текст вложений и результаты инструментов. Они могут содержать пароли и личные данные.',
      'Local files will include chat history, instructions, model requests and replies, available reasoning, attachment text and tool results. They may contain passwords and private data.',
    )}
  </p>
  <p>
    {t(
      'Проверяйте файлы перед отправкой другим людям. Запись начнётся после сохранения настроек.',
      'Review files before sharing. Recording starts when settings are saved.',
    )}
  </p>
  <label class="row"
    ><input type="checkbox" bind:checked={timed} />{t(
      'Выключить запись через 15 минут после подтверждения',
      'Turn off logging 15 minutes after confirmation',
    )}</label
  >
  <div class="actions">
    <button type="button" class="secondary" onclick={() => warning.close()}>{t('Отмена', 'Cancel')}</button>
    <button
      type="button"
      class="primary"
      onclick={() => {
        profiles.logging = { ...config, level: 'trace', trace_until: timed ? Date.now() + 900000 : undefined }
        warning.close()
      }}>{t('Включить TRACE', 'Enable TRACE')}</button
    >
  </div>
</dialog>

<style>
  p {
    line-height: 1.5;
    margin: 12px 0;
  }
  .sensitive,
  .folder,
  .actions {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .sensitive {
    color: var(--warn, var(--text-1));
  }
  .sensitive :global(svg) {
    flex-shrink: 0;
  }
  .folder {
    flex-wrap: wrap;
    justify-content: space-between;
  }
  code {
    overflow-wrap: anywhere;
    font-size: 0.9rem;
  }
  .actions {
    justify-content: flex-end;
    flex-wrap: wrap;
    margin-top: 20px;
  }
  dialog {
    max-width: min(94vw, 480px);
    padding: 22px;
  }
</style>
