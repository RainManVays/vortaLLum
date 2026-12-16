<script lang="ts">
  import { CheckCircle2, FilePenLine, FileText, ShieldCheck, XCircle, LoaderCircle } from 'lucide-svelte'
  import type { T } from './help'
  import { fileResultLabel, visible, statusLabel } from './toolInfo.svelte'

  let {
    t,
    name,
    args,
    diff,
    status,
    result,
    decide,
    workspace,
    runner,
    code,
    decision,
  }: {
    t: T
    name: string
    args: any
    diff?: string
    status: string
    result?: string
    workspace?: string | null
    runner?: string
    code?: string
    decision?: string
    decide?: (allow: boolean) => void
  } = $props()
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
  let lines = $derived(diff?.split('\n') ?? [])
  const label = $derived(fileResultLabel(t, name, status, result) ?? statusLabel(t, status))
</script>

<div class="panel tool" class:pending>
  <details open={autoOpen} ontoggle={(e) => (expanded = e.currentTarget.open)}>
    <summary>
      <span class="row">
        {#if diff}<FilePenLine />{:else}<FileText />{/if}
        <strong>{name}</strong><span class="mono grow">{visible(args?.path)}</span>
        <span class="row sub" class:good={ok || pending} class:failed={status === 'error'}>
          {#if pending}<ShieldCheck />{:else if busy}<LoaderCircle class="spin" />{:else if ok}<CheckCircle2
            />{:else}<XCircle />{/if}
          {label}
        </span>
      </span>
    </summary>
    {#if expanded || autoOpen}
      {#if decision === 'allow_once'}<p class="sub">{t('Разрешено один раз', 'Allowed once')}</p>
      {:else if decision === 'read'}<p class="sub">
          {t('Чтение разрешено в этом чате', 'Reading allowed in this chat')}
        </p>{/if}
      {#if diff}
        <pre class="diff">{#each lines as line}<span
              class:plus={line.startsWith('+')}
              class:minus={line.startsWith('-')}>{line || ' '}</span
            >{/each}</pre>
      {/if}
      {#if command}
        {#if pending}<p>
            {t('Рабочая папка', 'Working directory')} <code>{visible(workspace)} → /work</code> · 30 {t(
              'с',
              's',
            )}
          </p>
          <p>
            {t(
              'Команда может читать всю папку, включая скрытые файлы. Сеть и запись в проект отключены. Вывод получит модель.',
              'The command can read the entire folder including hidden files. Network and project writes are disabled. The model receives the output.',
            )}
          </p>{/if}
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
      {:else}<pre>{visible(JSON.stringify(args, null, 2))}</pre>{/if}
      {#if result && !todos.length}<pre>{result}</pre>{/if}
    {/if}
  </details>
  {#if pending && decide}
    <footer>
      <button onclick={() => decide?.(false)}>{t('Отклонить', 'Deny')}</button>
      <button class="primary" disabled={missingCode} onclick={() => decide?.(true)}
        ><ShieldCheck />{t('Разрешить один раз', 'Allow once')}</button
      >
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
    display: flex;
    gap: 8px;
    justify-content: flex-end;
    align-items: center;
    padding: 10px 12px;
    border-top: 1px solid var(--border-1);
    flex-wrap: wrap;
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
