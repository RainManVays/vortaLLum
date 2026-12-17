<script lang="ts">
  import { onMount } from 'svelte'
  import { onDrag } from './drag'
  import { ArrowLeftRight, FolderOpen, Check, LoaderCircle, X } from 'lucide-svelte'
  import type { Chat } from './contract'
  import type { T } from './help'
  import { api, errorHint } from './backend'

  type Mode = 'import' | 'json' | 'markdown'
  type Summary = {
    hash: string
    imported: number
    skipped: number
    duplicates: number
    unsupported: string[]
    ids: string[]
    existing_id?: string
    preview?: { title: string; first: number; last: number; messages: number; files: number; bytes: number }
  }
  type Export = { path: string; bytes: number; exists: boolean; hash: string; previous: string | null }
  let {
    t,
    chat,
    busy,
    refresh,
    open,
  }: { t: T; chat: Chat; busy: boolean; refresh: () => void; open: (id?: string) => Promise<void> } = $props()
  let modal: HTMLDialogElement
  let mode = $state<Mode>('import')
  let path = $state('')
  let reading = $state(false)
  let summary = $state<Summary>()
  let target = $state<Export>()
  let error = $state('')
  let done = $state(false)
  let title = $derived(t('Импорт и экспорт', 'Import and export'))
  let messages = $derived(chat.messages ?? [])
  let files = $derived(messages.reduce((n, m) => n + (m.attachments?.length ?? 0), 0))
  function clear() {
    summary = undefined
    target = undefined
    error = ''
    done = false
  }
  function select(next: Mode) {
    mode = next
    path = ''
    clear()
  }
  function explain(e: unknown) {
    const code = String(e)
    const hints: Record<string, string> = {
      invalid_history: t('Проверьте содержимое диалога.', 'Check the conversation data.'),
      unsupported_history_version: t(
        'Выберите файл диалога vortaLLum в формате JSON версии 1.',
        'Choose a vortaLLum conversation in JSON format, version 1.',
      ),
      history_too_large: t('Размер истории превышает 32 МиБ.', 'History exceeds 32 MiB.'),
      invalid_format: t('Проверьте расширение файла.', 'Check the file extension.'),
      export_failed: t(
        'Ошибка сохранения. Проверьте права на папку.',
        'Save failed. Check folder permissions.',
      ),
      storage_full: t('Проверьте права и свободное место на диске.', 'Check permissions and free space.'),
    }
    error = hints[code] ?? (errorHint(code, t) || code)
  }
  async function pick() {
    reading = true
    try {
      const value = await api<string | null>('pick_history', { purpose: mode })
      if (value) {
        clear()
        path = value
      }
    } catch (e) {
      explain(e)
    } finally {
      reading = false
    }
  }
  async function review() {
    reading = true
    clear()
    try {
      if (mode === 'import') summary = await api<Summary>('preview_import', { path })
      else target = await api<Export>('preview_export', { id: chat.id, path, format: mode })
    } catch (e) {
      explain(e)
    } finally {
      reading = false
    }
  }
  async function commit() {
    if (reading || busy || done) return
    reading = true
    try {
      if (mode === 'import' && summary) {
        summary = await api<Summary>('import_history', { path, hash: summary.hash })
        refresh()
      } else if (target) {
        await api('export_chat', { id: chat.id, path, format: mode, preview: target })
      } else return
      done = true
    } catch (e) {
      clear()
      explain(e)
    } finally {
      reading = false
    }
  }
  onMount(() =>
    onDrag('drag-drop', (paths) => {
      if (!modal.open || reading || done) return
      clear()
      if (paths.length === 1) path = paths[0]
      else error = t('Выберите один путь.', 'Choose one path.')
    }),
  )
</script>

<button
  class="plain transfer"
  disabled={busy}
  onclick={() => {
    select('import')
    modal.showModal()
  }}><ArrowLeftRight />{title}</button
>
<dialog
  bind:this={modal}
  aria-label={title}
  oncancel={(e) => {
    if (reading) e.preventDefault()
  }}
>
  <header>
    <h2>{title}</h2>
    <button class="icon" aria-label={t('Закрыть', 'Close')} disabled={reading} onclick={() => modal.close()}
      ><X /></button
    >
  </header>
  <div class="segment">
    {#each ['import', 'json', 'markdown'] as item}
      <button disabled={reading} aria-pressed={mode === item} onclick={() => select(item as Mode)}
        >{item === 'import'
          ? t('Импорт JSON', 'Import JSON')
          : item === 'json'
            ? t('Экспорт JSON', 'Export JSON')
            : 'Markdown'}</button
      >
    {/each}
  </div>
  {#if mode === 'import'}
    <p>
      {t(
        'Выберите JSON, сохранённый в vortaLLum. Диалог откроется в режиме чата без доступа к проекту.',
        'Choose a JSON file exported from vortaLLum. The conversation opens in chat mode with no project access.',
      )}
    </p>
  {:else}
    <p><strong>{chat.title}</strong></p>
    <p>{t('Сообщений', 'Messages')} · {messages.length}　{t('Вложений', 'Attachments')} · {files}</p>
    <p>
      {t(
        'Экспорт содержит текст переписки и результаты инструментов. Проверьте их перед передачей файла.',
        'Exports contain messages and tool results. Review before sharing.',
      )}
      {mode === 'json'
        ? t(
            'JSON включает копии вложений и подходит для импорта.',
            'JSON includes attached files and can be imported.',
          )
        : t(
            'Markdown содержит имена вложений и подходит для чтения.',
            'Markdown lists attachment names for reading.',
          )}
    </p>
  {/if}
  {#if !done}
    <div class="row">
      <input
        class="grow"
        aria-label={t('Путь к файлу', 'File path')}
        value={path}
        disabled={reading}
        oninput={(e) => {
          clear()
          path = e.currentTarget.value
        }}
        placeholder={mode === 'markdown' ? '/…/chat.md' : '/…/chat.json'}
      />
      <button disabled={reading} onclick={pick}><FolderOpen />{t('Выбрать', 'Browse')}</button>
    </div>
    <p class="sub">
      {mode === 'import'
        ? t('Можно перетащить JSON. До 32 МиБ.', 'Drop a JSON file here. Up to 32 MiB.')
        : t(
            'Можно перетащить папку назначения. До 32 МиБ.',
            'Drop the destination folder here. Up to 32 MiB.',
          )}
    </p>
  {/if}
  {#if summary}
    <div class="panel review" role="status">
      <strong
        >{summary.duplicates
          ? t('Этот диалог уже есть в истории', 'This conversation is already in your history')
          : summary.skipped
            ? t('Ошибка проверки диалога', 'Conversation validation failed')
            : done
              ? t('Диалог импортирован', 'Conversation imported')
              : t('Диалог готов к импорту', 'Conversation ready to import')}</strong
      >
      {#if summary.preview}
        {@const data = summary.preview}
        <p><strong>{data.title}</strong></p>
        <p>
          {new Date(data.first * 1000).toLocaleString(t('ru', 'en'))} – {new Date(
            data.last * 1000,
          ).toLocaleString(t('ru', 'en'))}
        </p>
        <p>
          {t('Сообщений', 'Messages')} · {data.messages}　{t('Вложений', 'Files')} · {data.files}　JSON · {data.bytes.toLocaleString(
            t('ru', 'en'),
          )}
          {t('байт', 'bytes')}
        </p>
      {/if}
      {#if summary.unsupported.length}<p>
          {t('Пропущенные поля и ошибки', 'Skipped fields and errors')} · {summary.unsupported.join(', ')}
        </p>{/if}
    </div>
  {:else if target}
    <div class="panel review" role="status">
      <strong
        >{done ? t('Сохранено', 'Saved') : t('Файл для сохранения', 'Save to')} · {target.bytes.toLocaleString()}
        {t('байт', 'bytes')}</strong
      >
      <p>{target.path}</p>
      {#if !done && target.exists}<strong class="warn"
          >{t(
            'Файл существует. Перезапись заменит его содержимое.',
            'File exists. Overwriting will replace its contents.',
          )}</strong
        >{/if}
    </div>
  {/if}
  {#if error}<p class="warn" role="alert">{error}</p>{/if}
  <footer>
    {#if reading}<LoaderCircle class="spin" />{/if}
    <button disabled={reading} onclick={() => modal.close()}
      >{done ? t('Готово', 'Done') : t('Отмена', 'Cancel')}</button
    >
    {#if summary?.existing_id}
      <button
        disabled={busy || reading}
        onclick={() => {
          modal.close()
          refresh()
          open(summary?.existing_id)
        }}>{t('Открыть имеющийся диалог', 'Open existing chat')}</button
      >
    {:else if done}
      {#if summary?.ids[0]}<button
          class="primary"
          onclick={() => {
            modal.close()
            open(summary?.ids[0])
          }}>{t('Открыть диалог', 'Open chat')}</button
        >{/if}
    {:else if summary || target}
      <button
        class:danger={target?.exists}
        class:primary={!target?.exists}
        disabled={busy || reading || summary?.imported === 0}
        onclick={commit}
        ><Check />{summary
          ? t('Импортировать', 'Import')
          : target?.exists
            ? t('Перезаписать', 'Overwrite')
            : t('Сохранить файл', 'Save file')}</button
      >
    {:else}
      <button class="primary" disabled={busy || reading || !path.trim()} onclick={review}
        >{t('Предпросмотр', 'Preview')}</button
      >
    {/if}
  </footer>
</dialog>

<style>
  .transfer {
    justify-content: flex-start;
    font-size: 0.9286rem;
    color: var(--text-2);
  }
  dialog {
    width: min(560px, 94vw);
    font-size: 1rem;
    overflow-wrap: anywhere;
    line-height: 1.55;
  }
  .segment,
  footer {
    flex-wrap: wrap;
  }
  .segment {
    max-width: 100%;
  }
  input {
    width: 0;
  }
  .review {
    padding: 14px;
    background: var(--surface-1);
  }
  .review p {
    margin: 6px 0 0;
  }
  .warn {
    color: var(--warn-text);
  }
</style>
