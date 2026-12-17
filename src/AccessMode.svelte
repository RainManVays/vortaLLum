<script lang="ts">
  import { Check, ChevronDown, Shield, ShieldAlert } from 'lucide-svelte'
  import { tick } from 'svelte'
  import { api } from './backend'
  import { grantChanges, type Grant } from './toolInfo.svelte'
  import ToolGrants from './ToolGrants.svelte'
  import type { Settings } from './contract'
  import type { T } from './help'

  type Policy = Settings['policy']
  let {
    t,
    policy,
    disabled,
    chatId,
    workspace,
    draft = false,
    workspaceChanged = false,
    busy = false,
    change,
  }: {
    t: T
    policy: Policy
    disabled: boolean
    chatId: string
    workspace: string | null
    draft?: boolean
    workspaceChanged?: boolean
    busy?: boolean
    change: (value: Policy) => void
  } = $props()
  let trigger: HTMLButtonElement
  let menu: HTMLDialogElement
  let confirmFull = $state(false)
  let cancel = $state<HTMLButtonElement>()
  let showGrants = $state(false)
  let grants = $state.raw<Grant[]>()
  let failed = $state(false)
  const count = $derived(grants?.reduce((total, entry) => total + entry.count, 0) ?? 0)
  const applies = $derived(
    draft
      ? t('Режим изменится при применении настроек.', 'Mode changes when you apply settings.')
      : t('Режим изменится сразу в этом чате.', 'Mode changes immediately in this chat.'),
  )
  const exceptions = $derived(t('Сохранено разрешений', 'Saved permissions') + ' · ' + count)
  const unavailable = $derived(
    t('Не удалось проверить сохранённые разрешения.', 'Could not check saved permissions.'),
  )

  $effect(() => {
    const id = chatId
    void workspace
    void grantChanges.revision
    // A turn may have recorded new permissions. Refresh when it finishes.
    void disabled
    void busy
    failed = false
    grants = undefined
    let stale = false
    api<Grant[]>('tool_grants', { id })
      .then((rows) => {
        if (!stale) grants = rows
      })
      .catch(() => {
        if (!stale) failed = true
      })
    return () => {
      stale = true
    }
  })

  const levels = $derived([
    {
      value: 'ask_each',
      name: 'Ask',
      short: t('Спрашивать', 'Ask'),
      text: t(
        'Спрашивать перед вызовом с учётом сохранённых разрешений.',
        'Ask before each call unless permission was saved.',
      ),
    },
    {
      value: 'read',
      name: t('Чтение папки', 'Read folder'),
      short: t('Чтение папки', 'Read folder'),
      text: t(
        'Читать файлы и искать по всей папке автоматически. Для остальных действий действует Ask.',
        'Read and search the folder automatically. Other actions follow Ask.',
      ),
    },
    {
      value: 'approve',
      name: 'Approve',
      short: t('Автоправки', 'Auto-edit'),
      text: t(
        'Разрешить чтение, поиск и правки в папке проекта. Для команд и сети действуют правила Ask.',
        'Allow reads, searches and edits in the project folder. Use Ask for commands and web tools.',
      ),
    },
    {
      value: 'full',
      name: 'Full access',
      short: t('Полный доступ', 'Full access'),
      text: t(
        'Разрешить все включённые инструменты, включая команды в песочнице и сетевые запросы.',
        'Allow all enabled tools, including sandboxed commands and web requests.',
      ),
    },
  ] as const)
  let current = $derived(levels.find((level) => level.value === policy) ?? levels[0])
  const label = $derived(t('Права агента', 'Agent permissions'))

  const modeName = $derived(current.short === current.name ? current.name : current.name + ' · ' + current.short)
  const summary = $derived(
    workspaceChanged ? t('Разрешения будут сброшены', 'Permissions will be reset')
      : failed ? unavailable
      : !grants ? t('Проверка разрешений…', 'Checking permissions…')
      : exceptions,
  )

  function open() {
    showGrants = false
    confirmFull = false
    const box = trigger.getBoundingClientRect()
    menu.style.left = `clamp(8px, ${box.left}px, 100vw - min(380px, 94vw) - 8px)`
    menu.style.bottom = `${Math.max(8, innerHeight - box.top + 6)}px`
    menu.style.maxHeight = `calc(${box.top}px - var(--topbar) - 16px)`
    if (box.top < 300) {
      menu.style.bottom = '8px'
      menu.style.maxHeight = 'calc(100dvh - var(--topbar) - 16px)'
    }
    menu.showModal()
    menu.scrollTop = 0
  }

  function choose(next: Policy) {
    if (next === 'full' && policy !== 'full' && !confirmFull) {
      confirmFull = true
      tick().then(() => {
        if (menu.open && confirmFull) cancel?.focus()
      })
      return
    }
    menu.close()
    if (!disabled && next !== policy) change(next)
  }
</script>

<button
  type="button"
  bind:this={trigger}
  class="access"
  class:full={policy === 'full'}
  class:approve={policy === 'approve'}
  {disabled}
  aria-label={[label, modeName, summary].join(' · ')}
  title={[modeName, current.text, applies, summary].join(' · ')}
  aria-haspopup="dialog"
  onclick={open}
>
  {#if policy === 'full'}<ShieldAlert />{:else}<Shield />{/if}
  <span>{current.short}{#if !workspaceChanged}
      {#if failed} · !{:else if !grants} · …{:else if count}
        · <span class="count">{t('Сохранено', 'Saved')} </span>{count}
      {/if}
    {/if}</span><ChevronDown />
</button>
{#if draft}
  <span class="sub">{applies}</span>
  {#if failed}<p class="error">{unavailable}</p>{/if}
  {#if workspaceChanged}
    <p class="sub">
      {t('При сохранении новой папки прежние разрешения удалятся.', 'Saving the new folder will clear earlier permissions.')}
    </p>
  {:else if count && grants}
    <ToolGrants {t} id={chatId} {busy} {grants} {workspace} />
  {/if}
{/if}
<dialog bind:this={menu} data-dismissible aria-label={label}>
  <p class="sub">{applies}</p>
  {#if confirmFull}
    <strong class="full">{t('Включить Full access в этом чате?', 'Enable Full access for this chat?')}</strong
    >
    <p>
      {t(
        'Агент сможет менять файлы, запускать код в песочнице и отправлять данные через включённые сетевые инструменты без подтверждения. Командам видны и скрытые файлы проекта. Режим сохранится после перезапуска.',
        'The agent can edit files, run sandboxed code and send data through enabled web tools without asking. Commands can read hidden project files. This setting persists after restart.',
      )}
    </p>
    <footer>
      <button type="button" bind:this={cancel} onclick={() => menu.close()}>{t('Отмена', 'Cancel')}</button>
      <button type="button" class="full" onclick={() => choose('full')}
        >{t('Включить Full access', 'Enable Full access')}</button
      >
    </footer>
  {:else}
    {#if failed}<p class="error">{unavailable}</p>{/if}
    {#if !draft && grants && count}
      <button type="button" class="grants" aria-expanded={showGrants} onclick={() => (showGrants = !showGrants)}>
        {exceptions}<ChevronDown />
      </button>
      {#if showGrants}<ToolGrants {t} id={chatId} busy={disabled} {grants} {workspace} />{/if}
    {/if}
    {#if policy === 'read'}
      <p class="sub">
        {t(
          'Чтобы отключить автоматическое чтение, выберите Ask и отзовите разрешения на чтение.',
          'To stop automatic reading, choose Ask and revoke saved read permissions.',
        )}
      </p>
    {/if}
    {#each levels as level}
      <button
        type="button"
        {disabled}
        class="option"
        aria-pressed={current === level}
        onclick={() => choose(level.value)}
      >
        <span class="row" class:full={level.value === 'full'}>
          <span>{level.name}</span>
          {#if level.short !== level.name}<span class="sub">{level.short}</span>{/if}
          {#if current === level}<Check />{/if}
        </span>
        <span class="sub">{level.text}</span>
      </button>
    {/each}
  {/if}
</dialog>

<style>
  .grants {
    width: 100%;
    justify-content: space-between;
  }
  .access {
    font-size: 0.9286rem;
    padding: 5px 8px;
    gap: 5px;
  }
  .access :global(svg),
  .option :global(svg) {
    width: 15px;
    height: 15px;
  }
  @media (max-width: 1179px) {
    .access :global(svg:first-child), .access .count {
      display: none;
    }
  }
  .full {
    color: var(--warn-text);
  }
  .access.full {
    background: var(--warn-bg);
    border-color: var(--warn-text);
  }
  .approve,
  .option[aria-pressed='true'] .row:not(.full) {
    color: var(--accent-text);
  }
  dialog[open]:modal {
    margin: 0;
    inset: auto;
    width: min(380px, 94vw);
    padding: 10px;
  }
  dialog::backdrop {
    background: transparent;
  }
  .option {
    display: grid;
    width: 100%;
    gap: 3px;
    text-align: left;
    justify-content: stretch;
    white-space: normal;
    padding: 9px;
    border-color: transparent;
    background: transparent;
  }
  .option[aria-pressed='true'] {
    background: var(--surface-2);
  }
  .row {
    font-weight: 600;
    justify-content: space-between;
  }
  footer {
    flex-wrap: wrap;
  }
  p {
    line-height: 1.45;
  }
</style>
