<script lang="ts">
  import { CheckCircle2, FilePenLine, FileText, ShieldCheck, XCircle, LoaderCircle } from 'lucide-svelte'
  import type { ToolDecision } from './contract'
  import type { T } from './help'
  import { fileResultLabel, visible, statusLabel, purpose } from './toolInfo.svelte'

  let {
    t,
    name,
    args,
    diff,
    status,
    result,
    decide,
    demo = false,
    workspace,
    runner,
    code,
    decision,
    host = false,
    risk,
    via,
  }: {
    t: T
    name: string
    args: any
    diff?: string
    status: string
    result?: string
    demo?: boolean
    workspace?: string | null
    runner?: string
    code?: string
    decision?: string
    host?: boolean
    risk?: string
    via?: string
    decide?: (choice: ToolDecision) => void
  } = $props()
  const warnings = $derived<Record<string, string>>({
    destructive: t('Команда может удалить или заменить данные.', 'This command can remove or replace data.'),
    overwrite: t('Файл будет перезаписан или потеряет значительную часть содержимого.', 'This replaces a file or removes much of its content.'),
    compound: t('Составная команда или перенаправление. Проверьте все операции.', 'Shell syntax or redirection. Review all operations.'),
    sensitive: t('Возможно чтение ключей или других секретов.', 'May read keys or other secrets.'),
    git: t('Проверьте изменения репозитория и удалённые операции.', 'Review repository changes and remote operations.'),
    system: t('Возможны изменения системы, прав или процессов.', 'May affect the system, permissions or processes.'),
    transfer: t('Возможна передача данных за пределы компьютера.', 'May transfer data outside this computer.'),
    code: t('Действия программы требуют ручной проверки.', 'Review what this program does.'),
  })
  const pending = $derived(status === 'pending' && !!decide)
  const busy = $derived(status === 'executing')
  const ok = $derived(status === 'ok')
  const custom = $derived(name.startsWith('custom_'))
  const command = $derived(custom || name === 'run_bash' || name === 'run_python')
  const missingCode = $derived(custom && (!code || !['run_bash', 'run_python'].includes(runner ?? '')))
  const web = $derived(['web_search', 'fetch_url', 'download_file'].includes(name))
  const todos = $derived(
    name === 'todowrite' && Array.isArray(args?.todos) && ok
      ? args.todos.filter((item: unknown) => typeof (item as { content?: string })?.content === 'string')
      : [],
  )
  const autoOpen = $derived(pending || todos.length > 0 || name === 'ask_user_question')
  let expanded = $state(false)
  const target = $derived(name === 'apply_changes' ? args?.changes?.[0]?.path : args?.path)
  const preview = $derived(!!diff && args?.dry_run === true)
  const creating = $derived(diff?.startsWith('--- /dev/null\n'))
  const action = $derived(preview
    ? t('Предпросмотр', 'Preview')
    : diff
      ? creating ? t('Создать', 'Create') : t('Изменить', 'Edit')
      : purpose(t, name))
  const lines = $derived(visible(diff).split('\n'))
  const changes = $derived(lines.slice(diff?.startsWith('--- ') ? 2 : 0))
  const permanent = $derived.by(() => {
    if (name === 'run_bash') return t('Разрешить все команды Bash в этом чате', 'Allow all Bash commands in this chat')
    if (command) return t('Разрешить этот код с тем же интерпретатором в чате', 'Allow this code and interpreter in this chat')
    if (web) return t('Разрешить этот запрос с теми же параметрами в чате', 'Allow this exact request in this chat')
    if (preview) return t('Разрешить предпросмотр этого файла в чате', 'Allow previews of this file in this chat')
    if (diff) return t('Разрешить все правки этого файла в чате', 'Allow all edits to this file in this chat')
    if (demo && !workspace) return t('Разрешить чтение учебной папки в чате', 'Allow reading the practice folder in this chat')
    if (name === 'read_file' || name === 'read_image' || name === 'read_multiple_files')
      return t('Разрешить чтение всей папки в чате', 'Allow reading the entire folder in this chat')
    return t('Разрешить по всей папке в этом чате', 'Allow throughout the folder in this chat')
  })
  const label = $derived(fileResultLabel(t, name, status, result) ?? statusLabel(t, status))
</script>

<div class="panel tool" class:pending>
  <details open={autoOpen} ontoggle={(e) => (expanded = e.currentTarget.open)}>
    <summary>
      <span class="row">
        {#if diff}<FilePenLine />{:else}<FileText />{/if}
        <strong>{pending ? action : name}</strong><span dir="ltr" class="mono grow">{visible(target)}</span>
        <span class="row sub" class:good={ok || pending} class:failed={status === 'error'}>
          {#if pending}<ShieldCheck />{:else if busy}<LoaderCircle class="spin" />{:else if ok}<CheckCircle2
            />{:else}<XCircle />{/if}
          {label}
        </span>
      </span>
    </summary>
    {#if expanded || autoOpen}
      {#if risk}
        <p class="risk"><strong>{t('Проверка риска', 'Risk review')}</strong> · {warnings[risk] || warnings.code}</p>
      {/if}
      {#if via}<p class="sub">{t('Встроенное чтение', 'Built-in reader')} · {via}</p>{/if}
      {#if host}<p class="sub">{t('На компьютере · Файлы и сеть', 'On computer · Files and network')}</p>{/if}
      {#if pending && !command && !web}
        <p class="target">
          {#if demo && !workspace}
            <strong>{t('Учебный файл', 'Practice file')}</strong>
          {:else if workspace}
            <strong class:failed={diff && !preview}>{diff && !preview
              ? t('Изменения на диске', 'Changes on disk') : t('Рабочая папка', 'Project folder')}</strong>
            <code dir="ltr">{visible(workspace)}</code>
          {/if}
          {#if diff}
            {t('Строки', 'Lines')} +{changes.filter((line) => line.startsWith('+')).length}
            −{changes.filter((line) => line.startsWith('-')).length}
            {#if preview} · {t('без записи', 'no writes')}{/if}
          {:else}
            {t('Модель получит результат чтения.', 'The model receives the read result.')}
          {/if}
        </p>
      {/if}
      {#if decision === 'allow_once'}<p class="sub">{t('Разрешено один раз', 'Allowed once')}</p>
      {:else if decision === 'allow_all'}<p class="sub">
          {t('Разрешены инструменты в песочнице', 'Sandboxed tools allowed')}
        </p>
      {:else if decision === 'allow_always'}<p class="sub">
          {t('Разрешение сохранено в этом чате', 'Permission saved in this chat')}
        </p>
      {:else if decision === 'saved'}<p class="sub">
          {t('По сохранённому разрешению', 'Allowed by saved permission')}
        </p>
      {:else if decision === 'host'}<p class="sub">{t('Автоматически', 'Automatic')} · Full access</p>
      {:else if decision === 'approve' || decision === 'full'}<p class="sub">
          {t('Разрешено автоматически', 'Automatically allowed')} · {decision === 'full'
            ? t('Песочница', 'Sandbox')
            : 'Approve for me'}
        </p>
      {:else if decision === 'read'}<p class="sub">
          {t('Чтение разрешено в этом чате', 'Reading allowed in this chat')}
        </p>{/if}
      {#if diff}
        <pre class="diff" dir="ltr">{#each lines as line}<span
              class:plus={line.startsWith('+')}
              class:minus={line.startsWith('-')}>{line || ' '}</span
            >{/each}</pre>
      {/if}
      {#if command}
        {#if pending}<p>
            {t('Рабочая папка', 'Working directory')} <code>{visible(workspace)}{host ? '' : ' → /work'}</code> · 30 {t(
              'с',
              's',
            )}
          </p>
          {#if !host}<p>
            {t(
              'Команда может читать всю папку, включая скрытые файлы. Сеть и запись в проект отключены. Вывод получит модель.',
              'The command can read the entire folder including hidden files. Network and project writes are disabled. The model receives the output.',
            )}
          </p>{/if}{/if}
        {#if missingCode}
          <p class="error">{t('Сведения о коде недоступны.', 'Code unavailable.')}</p>
        {:else}
          {#if custom}<p>
              {t('Фиксированный код', 'Fixed code')} · {runner === 'run_python' ? 'Python 3' : 'Bash'}
            </p>{/if}
          <pre dir="ltr">{visible(custom ? code : (args?.command ?? args?.code))}</pre>
        {/if}
      {:else if web}
        {#if pending}<p>
            {t(
              'Внешний запрос по HTTPS. Лимит ответа 2 МиБ.',
              'External HTTPS request. Response limit 2 MiB.',
            )}
          </p>{/if}
        {#if name === 'web_search'}<pre dir="ltr">html.duckduckgo.com{String.fromCharCode(10)}{visible(
              args?.query,
            )}</pre>
        {:else}<pre dir="ltr">{visible(args?.url)}</pre>{/if}
        {#if name === 'download_file'}<p>
            {t('Создать файл', 'Create file')}
            <code>{workspace ? visible(workspace) + '/' : ''}{visible(args?.path)}</code>
          </p>{/if}
      {:else if todos.length}
        {#each todos as item}
          <p class:good={item.status === 'completed'}>
            {item.status === 'completed' ? '✓' : item.status === 'in_progress' ? '◉' : '○'}
            {item.content}
            {#if item.status === 'in_progress'}
              · {t('В работе', 'In progress')}{/if}
          </p>
        {/each}
      {:else if name === 'ask_user_question' && args?.question}<p>{visible(args.question)}</p>
      {:else if diff}
        <details class="parameters">
          <summary>{t('Параметры', 'Parameters')} · {name}</summary>
          <pre dir="ltr">{visible(JSON.stringify(args, null, 2))}</pre>
        </details>
      {:else}<pre>{visible(JSON.stringify(args, null, 2))}</pre>{/if}
      {#if result && !todos.length}<pre>{result}</pre>{/if}
    {/if}
  </details>
  {#if pending && decide}
    <footer class:review={!!risk}>
      <button type="button" onclick={() => decide?.('deny')}>{t('Отклонить', 'Deny')}</button>
      {#if !risk}<button type="button" class="save-grant" disabled={missingCode} onclick={() => decide?.('always')}>
        {permanent} · {name}
      </button>{/if}
      <button type="button" class="primary" disabled={missingCode} onclick={() => decide?.('once')}>
        <ShieldCheck />{diff && !preview ? t('Применить правку один раз', 'Apply edit once') : t('Разрешить один раз', 'Allow once')}
      </button>
      {#if !risk}<button type="button" class="full-chat" disabled={missingCode} onclick={() => decide?.('full_chat')}>
        <strong>{t('Разрешить всё в песочнице', 'Allow all in sandbox')}</strong>
        <span>{t('Правки, команды и сеть через включённые инструменты этого чата. Сохранится после перезапуска.', 'Edits, sandbox commands and web tools in this chat. Persists after restart.')}</span>
      </button>{/if}
    </footer>
  {/if}
</div>

<style>
  .tool {
    margin: 12px 0;
    font-size: 0.9286rem;
    overflow: hidden;
    overflow-wrap: anywhere;
  }
  .pending {
    border-color: var(--accent-text);
  }
  summary {
    padding: 10px 12px;
  }
  summary > .row {
    display: inline-flex;
    width: calc(100% - 24px);
    vertical-align: middle;
    flex-wrap: wrap;
  }
  .target code, .mono {
    white-space: pre-wrap;
  }
  .parameters summary {
    color: var(--text-3);
  }
  .mono {
    overflow-wrap: anywhere;
    min-width: 80px;
  }
  .good,
  .plus {
    color: var(--accent-text);
  }
  .failed {
    color: var(--warn-text);
  }
  .plus {
    background: var(--accent-bg);
  }
  .minus {
    background: var(--warn-bg);
    color: var(--warn-text);
  }
  p {
    margin: 8px 14px;
    overflow-wrap: anywhere;
  }
  pre {
    margin: 0;
    padding: 10px 14px;
    max-height: 230px;
    overflow: auto;
    background: var(--surface-2);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    border-top: 1px solid var(--border-2);
  }
  pre.diff {
    padding-inline: 0;
  }
  pre span {
    display: block;
    padding-inline: 12px;
  }
  footer {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr) minmax(0, max-content);
    gap: 8px;
    align-items: stretch;
    padding: 10px 12px;
    border-top: 1px solid var(--border-1);
  }
  .risk { color: var(--warn-text); background: var(--warn-bg); padding: 8px; border-radius: 6px }
  footer.review { grid-template-columns: repeat(auto-fit,minmax(min(100%,170px),1fr)) }
  footer.review button { white-space: normal }
  .full-chat {
    grid-column: 1 / -1;
    flex-wrap: wrap;
    height: auto;
    gap: 4px 10px;
    padding-block: 6px;
  }
  .full-chat span {
    font-size: 0.9em;
  }
  .full-chat,
  .save-grant {
    white-space: normal;
    overflow-wrap: anywhere;
  }
  @media (max-width: 700px) {
    footer {
      grid-template-columns: 1fr;
    }
  }
  @media (max-height: 630px) {
    .pending {
      margin-block: 5px;
      line-height: 1.3;
    }
    .pending summary,
    .pending pre,
    .pending footer {
      padding-block: 5px;
    }
    .pending pre {
      max-height: 19vh;
    }
  }
</style>
