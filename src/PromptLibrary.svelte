<script lang="ts">
  import { BookOpen, BookmarkPlus, Check, Trash2 } from 'lucide-svelte'
  import type { Profiles } from './contract'
  import type { T } from './help'
  let {
    t,
    profiles = $bindable(),
    text,
    apply,
  }: { t: T; profiles: Profiles; text: string; apply: (value: string) => void } = $props()
  let name = $state('')
  let selected = $state('')
  let entry = $derived(profiles.prompts.find((p) => p.id === selected))
  let duplicate = $derived(profiles.prompts.some((p) => p.name.toLowerCase() === name.trim().toLowerCase()))
  let confirm: HTMLDialogElement
  let valid = $derived(name.trim() && text.trim() && new TextEncoder().encode(text).length <= 65536)
  function select(id: string) {
    selected = id
    name = profiles.prompts.find((p) => p.id === id)?.name ?? ''
  }
  function save(replace = false) {
    if (!valid) return
    const id = replace
      ? selected
      : (crypto.randomUUID?.() ??
        Array.from(crypto.getRandomValues(new Uint32Array(4)), (x) => x.toString(16)).join(''))
    const record = { id, name: name.trim(), text }
    profiles.prompts = replace
      ? profiles.prompts.map((p) => (p.id === id ? record : p))
      : [...profiles.prompts, record]
    select(id)
  }
</script>

<div class="library">
  <h3 class="row"><BookOpen />{t('Библиотека промптов', 'Prompt library')} · {profiles.prompts.length}</h3>
  <p class="sub">
    {t(
      'Напишите системную инструкцию выше и дайте ей имя. Кнопка «Применить» копирует текст в выбранный профиль. Изменения библиотеки сохранятся вместе с настройками.',
      'Write a system prompt above, then name it. Apply copies the text into the selected profile. Library changes are saved with settings.',
    )}
  </p>
  <div class="row controls">
    <select
      class="grow"
      aria-label={t('Библиотека промптов', 'Prompt library')}
      value={selected}
      onchange={(e) => select(e.currentTarget.value)}
    >
      <option value="">{t('Новый промпт', 'New prompt')}</option>
      {#each profiles.prompts as prompt}<option value={prompt.id}>{prompt.name}</option>{/each}
    </select>
    {#if entry}
      <button type="button" onclick={() => apply(entry?.text ?? '')}
        ><Check />{t('Применить', 'Apply')}</button
      >
      <button type="button" class="danger" onclick={() => confirm.showModal()}
        ><Trash2 />{t('Удалить', 'Delete')}</button
      >
    {/if}
  </div>
  {#if entry}<div class="preview">{entry.text}</div>{/if}
  <div class="row controls">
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
    {#if entry}
      <button
        type="button"
        disabled={!valid ||
          (duplicate && name.trim().toLowerCase() !== entry.name.toLowerCase()) ||
          (name.trim() === entry.name && text === entry.text)}
        title={t(
          'Заменить текст выбранного промпта системной инструкцией',
          'Replace the selected prompt with the current system instruction',
        )}
        onclick={() => save(true)}>{t('Обновить', 'Update')}</button
      >
    {/if}
    <button type="button" disabled={!valid || duplicate} onclick={() => save()}
      ><BookmarkPlus />{t('Сохранить в библиотеку', 'Add to library')}</button
    >
  </div>
  {#if duplicate && entry?.name.toLowerCase() !== name.trim().toLowerCase()}<p class="sub">
      {t(
        'Такое имя уже есть. Выберите промпт в списке или укажите другое имя.',
        'This name already exists. Select it from the list or use another name.',
      )}
    </p>{/if}
</div>
<dialog bind:this={confirm}>
  <h2>{t('Удалить промпт из библиотеки?', 'Remove prompt from library?')}</h2>
  <p>{entry?.name}</p>
  <p class="sub">
    {t('Скопированные в профили инструкции сохранятся.', 'Prompts copied to profiles are preserved.')}
  </p>
  <footer>
    <button type="button" onclick={() => confirm.close()}>{t('Отмена', 'Cancel')}</button>
    <button
      type="button"
      class="danger"
      onclick={() => {
        profiles.prompts = profiles.prompts.filter((p) => p.id !== selected)
        select('')
        confirm.close()
      }}>{t('Удалить', 'Delete')}</button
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
    min-width: 145px;
  }
  .controls button {
    font-size: 0.9286rem;
  }
  p {
    line-height: 1.6;
  }
  .preview {
    white-space: pre-wrap;
    background: var(--surface-2);
    color: var(--text-2);
    padding: 10px 12px;
    max-height: 160px;
    overflow: auto;
    overflow-wrap: anywhere;
    border-radius: 6px;
    margin-bottom: 12px;
  }
</style>
