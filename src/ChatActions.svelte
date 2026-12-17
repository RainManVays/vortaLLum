<script lang="ts">
  import { Ellipsis, Trash2 } from 'lucide-svelte'
  import type { Chat } from './contract'
  import type { T } from './help'
  import { api, errorHint } from './backend'

  let {
    chat,
    t,
    busy,
    refresh,
    removeChat,
    wait,
    setArchive,
  }: {
    chat: Chat
    t: T
    busy: boolean
    refresh: () => void
    removeChat: (id: string, token: string) => Promise<void>
    wait: () => Promise<unknown>
    setArchive: (value: boolean) => void
  } = $props()
  let modal: HTMLDialogElement
  let preview = $state<{ title: string; messages: number; files: number; token: string }>()
  let error = $state('')
  let working = $state(false)
  const label = $derived(t('Действия с диалогом', 'Chat actions'))
  async function action(kind: 'pinned' | 'archived' | 'preview' | 'delete') {
    if (working || busy) return
    working = true
    error = ''
    try {
      const id = chat.id
      if (kind === 'preview') {
        await wait()
        preview = await api('preview_delete', { id })
      } else if (kind === 'delete') {
        if (preview) await removeChat(id, preview.token)
      } else {
        const value = !chat[kind]
        await api('flag_chat', { id, flag: kind, value })
        chat[kind] = value
        if (kind === 'archived') setArchive(value)
        refresh()
        modal.close()
      }
    } catch (e) {
      preview = undefined
      error =
        String(e) === 'chat_changed'
          ? t('Диалог изменился. Проверьте состав ещё раз.', 'Chat changed. Review it again.')
          : errorHint(String(e), t) || String(e)
    } finally {
      working = false
    }
  }
</script>

<button
  class="icon"
  aria-label={label}
  title={label}
  aria-haspopup="dialog"
  onclick={() => {
    error = ''
    preview = undefined
    modal.showModal()
  }}><Ellipsis /></button
>
<dialog
  bind:this={modal}
  aria-label={label}
  oncancel={(e) => {
    if (working) e.preventDefault()
  }}
>
  <h2>{preview ? t('Удалить диалог?', 'Delete chat?') : label}</h2>
  <p><strong>{preview?.title ?? chat.title}</strong></p>
  {#if working}
    <p role="status">{t('Обновляем историю…', 'Updating history…')}</p>
  {:else if busy}
    <p>{t('Сначала завершите текущую задачу.', 'Finish the current task first.')}</p>
  {:else if preview}
    <p>{t('Сообщений', 'Messages')} · {preview.messages}　{t('Вложений', 'Files')} · {preview.files}</p>
    <p>
      {t(
        'Из локальной истории навсегда исчезнут переписка, черновик, копии вложений и разрешения диалога. Исходные файлы, журналы, резервные копии и экспорт сохранятся.',
        'This permanently removes messages, draft, attached copies and chat permissions from local history. Original files, logs, backups and exports remain.',
      )}
    </p>
  {:else}
    <div class="actions">
      <button disabled={working} onclick={() => action('pinned')}
        >{chat.pinned ? t('Открепить', 'Unpin') : t('Закрепить', 'Pin')}</button
      >
      <button disabled={working} onclick={() => action('archived')}
        >{chat.archived ? t('Вернуть из архива', 'Unarchive') : t('В архив', 'Archive')}</button
      >
      <button disabled={working} class="danger" onclick={() => action('preview')}
        ><Trash2 />{t('Удалить диалог…', 'Delete chat…')}</button
      >
    </div>
  {/if}
  {#if error}<p role="alert">{error}</p>{/if}
  <footer>
    <button disabled={working} onclick={() => modal.close()}>{t('Отмена', 'Cancel')}</button>
    {#if preview && !busy}
      <button class="danger" disabled={working} onclick={() => action('delete')}
        >{t('Удалить навсегда', 'Delete permanently')}</button
      >
    {/if}
  </footer>
</dialog>

<style>
  .actions {
    display: grid;
    gap: 8px;
  }
  dialog {
    overflow-wrap: anywhere;
  }
  footer {
    flex-wrap: wrap;
  }
</style>
