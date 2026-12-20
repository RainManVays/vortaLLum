<script lang="ts">
  import { onMount, tick } from 'svelte'
  import { onDrag } from './drag'
  import {
    Paperclip,
    Files,
    FolderOpen,
    TextCursorInput,
    X,
    LoaderCircle,
    FileText,
    Image,
    Search,
    TriangleAlert,
  } from 'lucide-svelte'
  import type { Attachment } from './contract'
  import type { T } from './help'
  import { api } from './backend'

  type Candidate = Omit<Attachment, 'id'> & { path: string; from_folder: boolean; hash: string }
  type Preview = { files: Candidate[]; skipped: { path: string; reason: string }[]; truncated: boolean }
  let {
    t,
    vision,
    id,
    files,
    busy,
    attaching = $bindable(),
    attached,
  }: {
    t: T
    vision: boolean
    id: string
    files: Attachment[]
    busy: boolean
    attaching: boolean
    attached: (id: string, files: Attachment[]) => void
  } = $props()
  let modal: HTMLDialogElement
  let text = $state<HTMLTextAreaElement>()
  let manual = $state(false)
  let paths = $state('')
  let search = $state('')
  let onlySelected = $state(false)
  let drag = $state(false)
  let error = $state('')
  let preview = $state<Preview>()
  let selected = $state<string[]>([])
  let saving = $state(false)
  let live = true
  let revision = 0
  let chosen = $derived(preview?.files.filter((f) => selected.includes(f.path)) ?? [])
  let matches = $derived(
    onlySelected
      ? chosen
      : (preview?.files.filter((f) => f.path.toLowerCase().includes(search.trim().toLowerCase())) ?? []),
  )
  const MiB = 1024 * 1024
  const isImage = (item: Attachment | Candidate) => item.mime.startsWith('image/')
  const video = (item: Attachment | Candidate) => item.mime === 'video/frames'
  const media = (item: Attachment | Candidate) => isImage(item) || video(item)
  let seconds = $state('0')
  let frames = $derived(seconds.trim().split(/[ ,]+/).map((v) =>
    /^\d+(?:\.\d{1,3})?$/.test(v) ? Math.round(Number(v) * 1000) : NaN,
  ))
  let videos = $derived(chosen.filter(video))
  let imagesOnly = $derived(!!preview?.files.length && preview.files.every(media))
  let textFiles = $derived(chosen.filter((item) => !media(item)))
  let withImages = $derived(chosen.length !== textFiles.length)
  const total = (items: (Attachment | Candidate)[]) => items.reduce((sum, item) => sum + item.bytes, 0)
  function size(bytes: number) {
    return bytes < 1024
      ? bytes + ' ' + t('Б', 'B')
      : bytes < MiB
        ? Math.ceil(bytes / 1024) + ' ' + t('КиБ', 'KiB')
        : (bytes / MiB).toFixed(2) + ' ' + t('МиБ', 'MiB')
  }
  function limits(selection: Candidate[]) {
    const full = [...files, ...selection.filter((f) => !video(f))]
    const count = selection.filter(video).length
    if (count && (!vision || frames.some((n,i) => !Number.isFinite(n) || n > 604800000 || (i > 0 && n <= frames[i-1]))))
      return reasons.video_times
    if (count * frames.length + full.filter(isImage).length > 8) return reasons.image_limit
    if (full.length + count * frames.length > 16)
      return t('В черновике допускается до 16 файлов.', 'A draft can include up to 16 files.')
    if (total(full) > 16 * MiB)
      return t('Общий размер вложений превышает 16 МиБ.', 'Total attachment size exceeds 16 MiB.')
    if (total(full.filter((f) => !isImage(f))) > MiB)
      return t('Общий размер текстовых файлов превышает 1 МиБ.', 'Total text size exceeds 1 MiB.')
    if (full.some((f) => isImage(f) && f.bytes > 8 * MiB))
      return t('Размер изображения превышает 8 МиБ.', 'An image exceeds 8 MiB.')
    return ''
  }
  let limit = $derived(limits(chosen))
  let reasons = $derived<Record<string, string>>({
    video_times: t('Укажите секунды по возрастанию через пробел. Например, 0 2.5 10', 'Enter increasing times in seconds, e.g. 0 2.5 10'),
    image_limit: t('До 8 изображений и кадров в сумме.', 'Up to 8 images and frames combined.'),
    video_unavailable: t('Для извлечения кадров нужны FFmpeg и Bubblewrap.', 'Frame extraction requires FFmpeg and Bubblewrap.'),
    video_frame_failed: t('Кадр недоступен. Проверьте длительность видео и выбранные секунды.', 'Cannot extract frame. Check video duration and timestamps.'),
    video_timeout: t('Истекло время извлечения кадра.', 'Frame extraction timed out.'),
    duplicate: t('Повтор', 'Duplicate'),
    hidden: t('Скрытый файл', 'Hidden file'),
    symlink: t('Символическая ссылка', 'Symbolic link'),
    invalid_path: t('Некорректный путь', 'Invalid path'),
    unreadable: t('Ошибка чтения', 'Cannot read file'),
    unsupported: t('Неподдерживаемый тип', 'Unsupported type'),
    too_large: t('Файл слишком большой', 'File too large'),
    secret: t('Конфиденциальный файл', 'Sensitive file'),
    attachment_too_large: t('Файл слишком большой', 'File too large'),
    invalid_attachment_name: t('Недопустимое имя файла', 'Invalid filename'),
    unsupported_attachment: t('Неподдерживаемый тип', 'Unsupported type'),
    attachment_limit: t('Превышен лимит вложений.', 'Attachment limit exceeded.'),
    file_changed: t(
      'Файл изменился. Вернитесь к выбору и проверьте его снова.',
      'File changed. Go back and review it again.',
    ),
    folder_dialog_failed: t(
      'Ошибка системного диалога. Введите путь вручную.',
      'Picker failed. Enter the path manually.',
    ),
    changed: t('Файл изменился. Повторите выбор.', 'The file has changed. Select it again.'),
  })
  function reason(code: string) {
    return reasons[code] ?? code
  }
  function clear() {
    paths = search = error = ''
    seconds = '0'
    selected = []
    preview = undefined
    manual = false
    onlySelected = false
  }
  function canOpen() {
    return live && !busy && !attaching && !document.querySelector('dialog[open]')
  }
  function show() {
    if (!canOpen()) return false
    clear()
    modal.showModal()
    return true
  }
  function close() {
    if (saving) return
    revision++
    attaching = false
    modal.close()
    clear()
  }
  async function inspect(input: string[] | 'files' | 'folder', closeOnCancel = false) {
    if (attaching || busy || !modal.open) return
    const seq = ++revision
    const current = () => live && seq === revision && modal.open
    error = ''
    attaching = true
    try {
      let list: string[]
      if (input === 'files') list = await api<string[]>('pick_attachments')
      else if (input === 'folder') {
        const folder = await api<string | null>('pick_folder', { purpose: 'attachments' })
        list = folder ? [folder] : []
      } else list = input
      if (!current()) return
      if (!list.length) {
        if (closeOnCancel) close()
        return
      }
      const data = await api<Preview>('preview_attachments', { paths: list })
      if (!current()) return
      preview = data
      // Only a file selected directly may start checked. A directory can expose hundreds of files.
      selected = data.files.filter((f) => !f.from_folder && (vision || !media(f))).map((f) => f.path)
      manual = false
      search = ''
    } catch (e) {
      if (current()) error = reason(String(e))
    } finally {
      if (current()) attaching = false
    }
  }
  async function stage(selection: Candidate[]) {
    if (!selection.length || limits(selection) || attaching || busy || !modal.open) return
    const session = id
    attaching = saving = true
    error = ''
    try {
      const uploads = selection.map((f) => video(f) ? { ...f, frames_ms: frames } : f)
      const data = await api<Attachment[]>('stage_attachment', { id: session, files: uploads })
      if (!live || session !== id) return
      saving = false
      close()
      attached(session, data)
    } catch (e) {
      error = reason(String(e))
    } finally {
      saving = attaching = false
    }
  }
  function keyboard(e: KeyboardEvent) {
    if (e.isComposing || e.defaultPrevented) return
    if (e.key === 'Escape' && modal.open) {
      e.preventDefault()
      e.stopPropagation()
      close()
      return
    }
    if ((e.ctrlKey || e.metaKey) && e.code === 'KeyO') {
      e.preventDefault()
      if (!e.repeat && show()) inspect('files', true)
    }
  }
  function lines(value: string) {
    return value
      .split(/\r?\n/)
      .map((x) => x.trim())
      .filter((x) => x && !x.startsWith('#'))
  }
  function paste(e: ClipboardEvent) {
    if (!canOpen() || e.defaultPrevented || !e.clipboardData) return
    if (e.target instanceof Element && e.target.closest('input,textarea,[contenteditable=true]')) return
    const list = lines(e.clipboardData.getData('text/uri-list') || e.clipboardData.getData('text/plain'))
    if (!list.some((p) => p.startsWith('/') || p.startsWith('file://'))) return
    e.preventDefault()
    if (show()) inspect(list)
  }
  onMount(() => {
    const cleanups = [
      onDrag('drag-enter', () => (drag = canOpen())),
      onDrag('drag-leave', () => (drag = false)),
      onDrag('drag-drop', (list) => {
        drag = false
        if (list.length && show()) inspect(list)
      }),
    ]
    return () => {
      live = false
      revision++
      for (const stop of cleanups) stop()
    }
  })
</script>

<svelte:window onpaste={paste} onkeydown={keyboard} onblur={() => (drag = false)} />
<button
  type="button"
  class="icon attach"
  title={t('Вложения', 'Attachments') + ' · Ctrl+O'}
  aria-label={t('Вложения', 'Attachments')}
  disabled={busy || attaching}
  onclick={show}><Paperclip /></button
>
{#if drag}
  <div class="drop" role="status">
    <Paperclip />{t('Отпустите для просмотра списка вложений', 'Drop to review attachments')}
  </div>
{/if}
<dialog
  bind:this={modal}
  aria-label={t('Вложения', 'Attachments')}
  oncancel={(e) => {
    e.preventDefault()
    close()
  }}
>
  <header>
    <h2 class="row"><Paperclip />{t('Вложения', 'Attachments')}</h2>
    <button class="icon" disabled={saving} aria-label={t('Закрыть', 'Close')} onclick={close}><X /></button>
  </header>
  {#if !preview}
    <p class="sub">
      {t(
        'Добавьте файлы или выберите отдельные документы в папке. Текст выбранных файлов войдёт в запрос к модели.',
        'Add files or select individual documents from a folder. Text from selected files will be included in the model request.',
      )}
    </p>
    {#if vision}
      <p class="sub">{t('Можно прикрепить изображения или выбрать кадры из MP4, MOV, MKV, AVI и WebM.', 'Attach images or select frames from MP4, MOV, MKV, AVI and WebM.')}</p>
    {/if}
    <div class="row choices">
      <button onclick={() => inspect('files')} disabled={attaching}
        ><Files />{t('Выбрать файлы', 'Choose files')}</button
      >
      <button onclick={() => inspect('folder')} disabled={attaching}
        ><FolderOpen />{t('Выбрать папку', 'Choose folder')}</button
      >
      <button
        onclick={async () => {
          manual = true
          await tick()
          text?.focus()
        }}
        disabled={attaching}><TextCursorInput />{t('Ввести пути', 'Enter paths')}</button
      >
    </div>
    {#if manual}
      <textarea
        bind:this={text}
        bind:value={paths}
        rows="4"
        disabled={attaching}
        aria-label={t('Пути к файлам', 'File paths')}
        placeholder={t(
          'Абсолютный путь или file://, по одному в строке',
          'One absolute path or file:// URI per line',
        )}
      ></textarea>
    {/if}
    <p class="sub">
      {t(
        'До 16 файлов и 16 МиБ на сообщение. Текст суммарно до 1 МиБ, каждое изображение до 8 МиБ.',
        'Up to 16 files and 16 MiB per message. Text up to 1 MiB total, images up to 8 MiB each.',
      )}
    </p>
  {:else}
    {#if preview.files.some((f) => f.from_folder)}
      <p class="sub">
        {t(
          'Отметьте нужные файлы в папке. Вложение создаётся только для отмеченных строк.',
          'Check the files you want from the folder. Only selected files will be attached.',
        )}
      </p>
    {/if}
    {#if preview.truncated}<p class="warning">
        {t(
          'Достигнут предел обхода папки в 500 файлов. Уточните папку или укажите пути вручную.',
          'Reached the 500-file scan limit. Narrow the folder or enter paths manually.',
        )}
      </p>{/if}
    {#if preview.files.length > 8}
      <div class="row filter">
        <label class="search grow"
          ><Search /><input
            type="search"
            disabled={onlySelected}
            bind:value={search}
            placeholder={t('Поиск по пути', 'Filter by path')}
          /></label
        >
        <button
          type="button"
          aria-pressed={onlySelected}
          class:primary={onlySelected}
          onclick={() => (onlySelected = !onlySelected)}
        >
          {t('Только выбранные', 'Selected only')} · {chosen.length}
        </button>
      </div>
    {/if}
    <div class="candidates">
      {#each matches as item}
        <label class="row" class:selected={selected.includes(item.path)}>
          <input
            type="checkbox"
            disabled={attaching || (video(item) && !vision)}
            aria-label={item.path}
            aria-describedby={media(item) && !vision ? 'image-notice' : undefined}
            checked={selected.includes(item.path)}
            onchange={(e) =>
              (selected = e.currentTarget.checked
                ? [...selected, item.path]
                : selected.filter((p) => p !== item.path))}
          />
          {#if media(item)}<Image />{:else}<FileText />{/if}
          <span class="grow"
            ><bdi>{item.name}</bdi>
            {#if video(item)}<strong> · {t('Кадры видео', 'Video frames')}</strong>
            {:else if isImage(item) && !vision}<strong>
                · {t('Только для хранения в черновике', 'Draft storage only')}</strong
              >{/if}
            <small><bdi>{item.path}</bdi></small>
          </span>
          <span class="sub">{size(item.bytes)}</span>
        </label>
      {:else}
        <p class="sub">{t('Подходящих файлов нет.', 'No matching files.')}</p>
      {/each}
    </div>
    {#if preview.skipped.length}
      <details open={!preview.files.length}>
        <summary>{t('Пропущено', 'Skipped')} · {preview.skipped.length}</summary>
        <div class="skipped">
          {#each preview.skipped as item}
            <p><bdi>{item.path}</bdi> · <strong>{reason(item.reason)}</strong></p>
          {/each}
        </div>
      </details>
    {/if}
    {#if videos.length}
      <label class="frame-picker">
        <strong>{t('Кадры на отметках в секундах', 'Frame times in seconds')}</strong>
        <input bind:value={seconds} disabled={attaching} placeholder="0 2.5 10" maxlength="128" />
        <span class="sub">{t('До 8 кадров. Укажите секунды через пробел для каждого выбранного видео. В чат попадут JPEG с отметками времени, без звука.', 'Up to 8 frames. Space-separated seconds apply to each selected video. The chat receives timestamped JPEGs without audio.')}</span>
      </label>
    {/if}
    {#if !vision && (preview.files.some(media) || files.some(isImage))}
      <p class="warning" id="image-notice">
        {t(
          'vortaLLum сохраняет изображения только в черновике. Для просмотра картинок и видео выберите модель с проектором.',
          'vortaLLum keeps images in the draft only. Remove them to send the message.',
        )}
      </p>
    {/if}
  {/if}
  {#if error || limit}
    <p role="alert" class="row warning"><TriangleAlert />{error || limit}</p>
  {/if}
  <footer>
    <div class="grow sub" role="status">
      {#if attaching}<div class="row">
          <LoaderCircle class="spin" />{saving ? t('Сохранение…', 'Saving…') : t('Проверка…', 'Checking…')}
        </div>
      {:else if preview}{t('Выбрано', 'Selected')}
        {chosen.length} / {preview.files.length} · {#if videos.length}{t('Кадров', 'Frames')} · {videos.length * frames.length}{:else}{size(total(chosen))}{/if}{/if}
    </div>
    <button onclick={close} disabled={saving}>{t('Отмена', 'Cancel')}</button>
    {#if preview}
      <button onclick={clear} disabled={attaching}>{t('Назад', 'Back')}</button>
      {#if vision}
        <button class="primary" onclick={() => stage(chosen)} disabled={!chosen.length || !!limit || attaching || busy}>
          {videos.length ? t('Извлечь и прикрепить', 'Extract and attach') : t('Прикрепить', 'Attach')}
        </button>
      {:else if withImages || imagesOnly}
        <button onclick={() => stage(chosen)} disabled={!chosen.length || !!limit || attaching || busy}
          >{t('Сохранить в черновике', 'Save in draft')}</button
        >
      {/if}
      {#if !vision && !imagesOnly && (!withImages || textFiles.length)}
        <button
          class="primary"
          onclick={() => stage(textFiles)}
          disabled={!textFiles.length || !!limits(textFiles) || attaching || busy}
          >{preview.files.some(isImage)
            ? t('Прикрепить только текстовые файлы', 'Attach text files only')
            : t('Прикрепить', 'Attach')}</button
        >
      {/if}
    {:else if manual}
      <button
        class="primary"
        onclick={() => inspect(lines(paths))}
        disabled={attaching || !lines(paths).length}>{t('Проверить', 'Preview')}</button
      >
    {/if}
  </footer>
</dialog>

<style>
  .frame-picker { display: grid; gap: 6px; padding: 8px; background: var(--surface-1); border-radius: 8px }
  button.attach {
    background: var(--surface-1);
    border-color: var(--border-1);
    color: var(--text-2);
    margin-right: 4px;
  }
  .drop {
    position: fixed;
    inset: 10px;
    border: 2px dashed var(--accent-text);
    background: var(--accent-bg);
    color: var(--accent-text);
    border-radius: 8px;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 12px;
    padding: 12px;
    font-size: 1.1429rem;
    z-index: 100;
    pointer-events: none;
  }
  dialog {
    width: min(680px, 95vw);
    max-height: 92vh;
  }
  dialog[open] {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  dialog header,
  dialog footer,
  dialog p {
    margin: 0;
  }
  dialog header,
  dialog footer {
    flex: none;
  }
  .filter .search {
    min-width: 120px;
  }
  .filter,
  dialog footer,
  .choices {
    flex-wrap: wrap;
  }
  .choices button {
    flex: auto;
  }
  textarea {
    width: 100%;
    resize: vertical;
    min-height: 64px;
    font-size: 0.9286rem;
    font-family: var(--font-code);
  }
  .warning {
    background: var(--warn-bg);
    color: var(--warn-text);
    font-size: 0.9286rem;
    padding: 8px 10px;
    border-radius: 6px;
    overflow-wrap: anywhere;
  }
  .candidates {
    min-height: 55px;
    max-height: 42vh;
    overflow: auto;
    overscroll-behavior: contain;
  }
  .candidates label {
    padding: 8px;
    border-radius: 6px;
    cursor: pointer;
    gap: 10px;
    overflow-wrap: anywhere;
    font-size: 0.9286rem;
  }
  .candidates label:hover {
    background: var(--surface-hover);
  }
  .candidates .selected {
    background: var(--accent-bg);
    color: var(--accent-text);
  }
  .candidates label + label {
    margin-top: 3px;
  }
  .candidates small {
    display: block;
    color: var(--text-3);
    font-size: 0.8571rem;
  }
  input[type='checkbox'] {
    accent-color: var(--accent-text);
    width: 16px;
    height: 16px;
    min-height: 16px;
    flex-shrink: 0;
  }
  details {
    color: var(--text-3);
    font-size: 0.9286rem;
  }
  .skipped {
    max-height: 14vh;
    overflow: auto;
    overflow-wrap: anywhere;
  }
  .skipped p {
    padding: 4px;
  }
</style>
