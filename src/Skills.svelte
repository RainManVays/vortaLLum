<script lang="ts">
  import { resultKeys } from './resultKeys'
  const searchKeys = resultKeys('.entry input:enabled')
  import Help from './Help.svelte'
  import { onMount } from 'svelte'
  import { FolderOpen, RefreshCw, Plus, X } from 'lucide-svelte'
  import type { Profiles } from './contract'
  import type { T } from './help'
  import { api } from './backend'
  let { t, profiles = $bindable() }: { t: T; profiles: Profiles } = $props()
  type Skill = { path: string; name: string; description: string; error?: string }
  type Data = { items: Skill[]; suggested: string[]; missing: string[]; truncated: boolean }
  let closed = false
  let path = $state(''),
    query = $state(''),
    error = $state(''),
    working = $state(false)
  let result = $state<Data>({ items: [], suggested: [], missing: [], truncated: false })
  let roots = $derived(profiles.skills?.roots ?? [])
  let enabled = $derived(profiles.skills?.enabled ?? [])
  let filtered = $derived(
    result.items.filter((v) =>
      (v.name + ' ' + v.path + ' ' + v.description).toLowerCase().includes(query.trim().toLowerCase()),
    ),
  )
  let missing = $derived(enabled.filter((p) => !result.items.some((s) => s.path === p && !s.error)))
  function save(folders: string[], files: string[]) {
    profiles.skills = { roots: folders, enabled: files }
  }
  async function scan(folders = roots) {
    working = true
    error = ''
    try {
      result = await api<Data>('scan_skills', { roots: folders })
    } catch {
      error = t(
        'Проверьте абсолютные пути к папкам. Максимум 32 папки.',
        'Check absolute paths. Up to 32 folders.',
      )
    } finally {
      working = false
    }
  }
  async function add(folder: string) {
    folder = folder.trim().replace(/\/+$/, '')
    if (!folder.startsWith('/')) {
      error = t('Введите абсолютный путь к папке.', 'Enter an absolute folder path.')
      return
    }
    const folders = [...new Set([...roots, folder])]
    await scan(folders)
    if (!closed && !error) {
      save(folders, enabled)
      path = ''
    }
  }
  async function browse() {
    try {
      const dir = await api<string | null>('pick_folder')
      if (!closed && dir) await add(dir)
    } catch {
      error = t('Вставьте путь к папке вручную.', 'Paste the folder path manually.')
    }
  }
  function remove(folder: string) {
    const keep = roots.filter((p) => p !== folder)
    save(
      keep,
      enabled.filter((f) => keep.some((r) => f.startsWith(r + '/'))),
    )
    scan(keep)
  }
  function toggle(files: string[], yes: boolean) {
    save(roots, yes ? [...new Set([...enabled, ...files])] : enabled.filter((p) => !files.includes(p)))
  }
  onMount(() => {
    scan()
    return () => {
      closed = true
    }
  })
</script>

<p class="sub">
  {t(
    'Подключайте доверенные SKILL.md. В чате наберите / или @ и выберите скиллы для одного сообщения. Суммарный лимит на запрос — 128 КиБ.',
    'Enable trusted SKILL.md files. Type / or @ in chat to select skills for one message. Combined limit per request is 128 KiB.',
  )}
</p>
<div class="row wrap" role="group" aria-label={t('Папка скиллов', 'Skills folder')}>
  <Help {t} field="skills.roots" />
  <input
    class="grow"
    type="text"
    aria-label={t('Папка скиллов', 'Skills folder')}
    placeholder="/…/skills"
    bind:value={path}
    onkeydown={(e) => {
      if (e.key === 'Enter') {
        e.preventDefault()
        if (!working) add(path)
      }
    }}
  />
  <button type="button" disabled={working || !path.trim()} onclick={() => add(path)}
    ><Plus />{t('Добавить папку', 'Add folder')}</button
  >
  <button type="button" disabled={working} onclick={browse}><FolderOpen />{t('Выбрать', 'Browse')}</button>
</div>
{#each result.suggested as folder}
  <button type="button" class="plain suggestion" disabled={working} onclick={() => add(folder)}
    ><Plus />{folder}</button
  >
{/each}
{#each roots as folder}
  <div class="row wrap folder">
    <button
      type="button"
      class="plain path"
      title={t('Открыть в файловом менеджере', 'Open in file manager')}
      onclick={() =>
        api('open_folder', { path: folder }).catch(
          () => (error = t('Не удалось открыть папку', 'Could not open folder')),
        )}><FolderOpen />{folder}</button
    >
    {#if result.missing.includes(folder)}<span class="error"
        >{t('Папка недоступна', 'Folder unavailable')}</span
      >{/if}
    <button
      type="button"
      class="icon"
      disabled={working}
      aria-label={t('Убрать папку', 'Remove folder') + ' · ' + folder}
      onclick={() => remove(folder)}><X /></button
    >
  </div>
{/each}
{#if error}<p class="error" role="alert">{error}</p>{/if}
{#if result.truncated}<p>
    {t('Достигнут лимит поиска. Выберите более узкую папку.', 'Scan limit reached. Select a smaller folder.')}
  </p>{/if}
{#if !working && missing.length}
  <p class="error">
    {t(
      'Часть активных файлов недоступна. Проверьте путь или отключите их.',
      'Some enabled files are unavailable. Check their paths or disable them.',
    )}
  </p>
  {#each missing as file}<button type="button" class="plain path" onclick={() => toggle([file], false)}
      ><X />{file}</button
    >{/each}
{/if}
<div class="row wrap heading">
  <Help {t} field="skills.enabled" /><strong class="grow"
    >{t('Подключено', 'Enabled')} · {enabled.length} / {result.items.length}</strong
  >
  <button type="button" disabled={working} onclick={() => scan()}
    ><RefreshCw class={working ? 'spin' : ''} />{t('Обновить список', 'Refresh list')}</button
  >
</div>
<p class="sub">
  {t(
    'Без выбора в чате действуют все подключённые скиллы.',
    'Without a selection in chat, all enabled skills apply.',
  )}
</p>
{#if result.items.length}
  <div class="row wrap">
    <input
      type="search"
      class="grow"
      aria-label={t('Поиск скиллов', 'Search skills')}
      placeholder={t('Поиск скиллов', 'Search skills')}
      bind:value={query}
      onkeydown={searchKeys}
    />
    <button
      type="button"
      disabled={!filtered.length || working}
      onclick={() =>
        toggle(
          filtered.filter((s) => !s.error).map((s) => s.path),
          true,
        )}>{t('Подключить найденные', 'Enable matches')}</button
    >
    <button
      type="button"
      disabled={!filtered.length || working}
      onclick={() =>
        toggle(
          filtered.map((s) => s.path),
          false,
        )}>{t('Отключить найденные', 'Disable matches')}</button
    >
  </div>
  {#each filtered as skill (skill.path)}
    <label class="entry"
      ><input
        type="checkbox"
        aria-label={skill.name}
        onkeydown={searchKeys}
        checked={enabled.includes(skill.path)}
        disabled={working || !!skill.error}
        onchange={(e) => toggle([skill.path], e.currentTarget.checked)}
      />
      <span
        ><strong>{skill.name}</strong><span>{skill.description}</span><code class="sub">{skill.path}</code>
        {#if skill.error}<span class="error"
            >{t(
              'Проверьте доступ, размер и кодировку UTF-8.',
              'Check permissions, size and UTF-8 encoding.',
            )}</span
          >{/if}</span
      ></label
    >
  {:else}
    <p role="status">{t('Совпадений нет', 'No matches')}</p>
    <button type="button" onclick={() => (query = '')}>{t('Очистить поиск', 'Clear search')}</button>
  {/each}
{:else if !working}
  <p class="sub">
    {t(
      'Добавьте папку, содержащую SKILL.md или вложенные папки со скиллами.',
      'Choose a folder containing SKILL.md or subfolders with skills.',
    )}
  </p>
{/if}

<style>
  .wrap {
    flex-wrap: wrap;
    margin-block: 10px;
  }
  .heading {
    margin-top: 24px;
  }
  input.grow {
    min-width: min(100%, 170px);
  }
  .folder,
  .entry {
    border-bottom: 1px solid var(--border-2);
    padding: 10px 0;
  }
  .path,
  .suggestion {
    text-align: left;
    overflow-wrap: anywhere;
    justify-content: flex-start;
    max-width: 100%;
  }
  .folder .path {
    flex: 1;
  }
  .entry {
    display: flex;
    align-items: flex-start;
    gap: 12px;
    cursor: pointer;
  }
  .entry span,
  .entry code {
    display: block;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .entry input {
    accent-color: var(--accent-text);
    min-height: 0;
    margin-top: 5px;
  }
  .entry code {
    margin-top: 4px;
  }
</style>
