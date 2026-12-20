<script lang="ts">
  import { BookOpen, BookmarkPlus, Check, Trash2 } from 'lucide-svelte'
  import type { Profiles } from './contract'
  import type { T } from './help'
  let {
    t,
    profiles = $bindable(),
    saved,
    text,
    apply,
  }: {
    t: T
    profiles: Profiles
    saved: Profiles['prompts']
    text: string
    apply: (value: string) => void
  } = $props()

  let selected = $state('')
  let entry = $derived(profiles.prompts.find((p) => p.id === selected))
  let name = $state('')
  let content = $state('')
  let action = $state<'edit' | 'remove' | 'write' | 'insert'>('edit')
  let modal: HTMLDialogElement
  const titles = $derived({
    edit: t('Изменить промпт', 'Edit prompt'),
    remove: t('Удалить промпт из библиотеки?', 'Remove prompt from library?'),
    write: t('Записать из профиля', 'Copy from profile'),
    insert: t('Вставить в профиль', 'Insert into profile'),
  })
  let duplicate = $derived(
    profiles.prompts.some((p) => p.id !== selected && p.name.toLowerCase() === name.trim().toLowerCase()),
  )
  const validText = (value: string) => !!value.trim() && new TextEncoder().encode(value).length <= 65536
  function select(id: string) {
    selected = id
    name = ''
  }
  function create() {
    if (!name.trim() || duplicate || !validText(text)) return
    const id =
      crypto.randomUUID?.() ??
      Array.from(crypto.getRandomValues(new Uint32Array(4)), (x) => x.toString(16)).join('')
    profiles.prompts = [...profiles.prompts, { id, name: name.trim(), text }]
    select(id)
  }
  function review(next: typeof action) {
    if (!entry) return
    action = next
    name = entry.name
    content = entry.text
    modal.showModal()
  }
  function confirm() {
    if (!entry) return
    if (action === 'remove') {
      profiles.prompts = profiles.prompts.filter((p) => p.id !== selected)
      select('')
    } else if (action === 'insert') {
      apply(entry.text)
    } else if (action === 'write') {
      entry.text = text
    } else {
      entry.name = name.trim()
      entry.text = content
    }
    modal.close()
  }
</script>

{#snippet promptName()}
  <input
    class="grow"
    aria-label={t('Имя промпта', 'Prompt name')}
    placeholder={t('Имя промпта', 'Prompt name')}
    maxlength="80"
    bind:value={name}
    onkeydown={(e) => {
      if (e.key === 'Enter') e.preventDefault()
    }}
  />
  {#if duplicate}
    <span class="error">{t('Такое имя уже есть.', 'This name already exists.')}</span>
  {/if}
{/snippet}

<div class="library">
  <h3 class="row"><BookOpen />{t('Библиотека промптов', 'Prompt library')} · {profiles.prompts.length}</h3>
  <p class="sub">
    {t(
      'Профиль хранит копию текста. Изменения библиотеки сохранятся вместе с настройками.',
      'The profile stores a copy. Library changes are saved with settings.',
    )}
  </p>
  <div class="row controls">
    <select
      class="grow"
      aria-label={t('Библиотека промптов', 'Prompt library')}
      value={selected}
      onchange={(e) => select(e.currentTarget.value)}
    >
      <option value="">{t('Новый промпт из профиля', 'New prompt from profile')}</option>
      {#each profiles.prompts as prompt}
        {@const pending = !saved.some(
          (p) => p.id === prompt.id && p.name === prompt.name && p.text === prompt.text,
        )}
        <option value={prompt.id}
          >{prompt.name}{pending ? t(' · Ожидает сохранения', ' · Pending save') : ''}</option
        >
      {/each}
    </select>
    {#if entry}
      <button type="button" onclick={() => review('edit')}>{titles.edit}</button>
      <button type="button" class="danger" onclick={() => review('remove')}
        ><Trash2 />{t('Удалить', 'Delete')}</button
      >
    {/if}
  </div>
  {#if entry}
    <textarea readonly rows="4" value={entry.text} aria-label={t('Текст в библиотеке', 'Library text')}
    ></textarea>
    <div class="row controls">
      <button type="button" disabled={entry.text === text} onclick={() => review('insert')}>
        <Check />{titles.insert}
      </button>
      <button
        type="button"
        disabled={entry.text === text || !validText(text)}
        onclick={() => review('write')}
      >
        {titles.write}
      </button>
    </div>
  {:else}
    <p class="sub">
      {t('Введите системную инструкцию выше и дайте ей имя.', 'Enter a system prompt above, then name it.')}
    </p>
    <div class="row controls">
      {@render promptName()}
      <button type="button" disabled={!name.trim() || !validText(text) || duplicate} onclick={create}>
        <BookmarkPlus />{t('Добавить в библиотеку', 'Add to library')}
      </button>
    </div>
  {/if}
</div>
<dialog bind:this={modal} aria-labelledby="prompt-action">
  <h2 id="prompt-action">{titles[action]}</h2>
  {#if action === 'edit' && entry}
    <div class="row controls">{@render promptName()}</div>
    <textarea rows="7" bind:value={content} aria-label={t('Текст промпта', 'Prompt text')}></textarea>
    {#if !validText(content)}
      <p class="error">{t('Введите текст до 64 КиБ.', 'Enter text up to 64 KiB.')}</p>
    {/if}
  {:else if action === 'remove'}
    <p>{entry?.name}</p>
    <p class="sub">
      {t('Скопированные в профили инструкции сохранятся.', 'Prompts copied to profiles are preserved.')}
    </p>
  {:else if entry}
    <p>{entry.name}</p>
    <strong>{t('Сейчас', 'Current text')}</strong>
    <pre>{(action === 'insert' ? text : entry.text) || t('Пусто', 'Empty')}</pre>
    <strong>{t('После замены', 'After replacement')}</strong>
    <pre>{action === 'insert' ? entry.text : text}</pre>
  {/if}
  <footer>
    <button type="button" onclick={() => modal.close()}>{t('Отмена', 'Cancel')}</button>
    <button
      type="button"
      class:danger={action === 'remove'}
      class:primary={action !== 'remove'}
      disabled={action === 'edit' && (!name.trim() || duplicate || !validText(content))}
      onclick={confirm}
      >{action === 'remove'
        ? t('Удалить', 'Delete')
        : action === 'edit'
          ? t('Готово', 'Done')
          : t('Заменить текст', 'Replace text')}</button
    >
  </footer>
</dialog>

<style>
  .library {
    padding: 18px 0;
  }
  .controls {
    flex-wrap: wrap;
    margin-bottom: 10px;
  }
  .controls .grow {
    min-width: min(145px, 100%);
  }
  .controls button {
    font-size: 0.9286rem;
  }
  p {
    line-height: 1.6;
    overflow-wrap: anywhere;
  }
  textarea {
    width: 100%;
    resize: vertical;
    margin-bottom: 8px;
  }
  pre {
    white-space: pre-wrap;
    background: var(--surface-2);
    color: var(--text-2);
    padding: 10px 12px;
    max-height: 20vh;
    overflow: auto;
    overflow-wrap: anywhere;
    border-radius: 6px;
  }
</style>
