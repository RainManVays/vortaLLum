<script lang="ts">
  import { api } from './backend'
  import type { T } from './help'
  import { grantChanges, visible, type Grant, type GrantScope } from './toolInfo.svelte'
  let {
    t,
    id,
    busy,
    grants,
    workspace,
  }: {
    t: T
    id: string
    busy: boolean
    grants: Grant[]
    workspace: string | null
  } = $props()
  let saving = $state(false)
  let failed = $state(false)

  function scopeText(scope: GrantScope) {
    switch (scope.kind) {
      case 'folder':
        return workspace ? t('Вся рабочая папка', 'Entire project folder') : t('Учебный файл', 'Practice file')
      case 'preview':
        return t('Предпросмотр', 'Preview') + ' · ' + visible(scope.path)
      case 'edit':
        return t('Все правки файла', 'All edits to file') + ' · ' + visible(scope.path)
      case 'bash':
        return t('Все команды Bash в песочнице', 'All sandboxed Bash commands')
      case 'code':
        return t('Тот же код', 'Identical code') + ' · ' + (scope.runner === 'run_python' ? 'Python 3' : 'Bash')
      case 'request':
        return t('Тот же запрос', 'Identical request') + (scope.host ? ' · ' + visible(scope.host) : '')
      case 'exact':
        return t('Те же параметры', 'Identical arguments')
      default:
        return t('Старое разрешение. Область неизвестна.', 'Earlier permission. Scope unavailable.')
    }
  }

  async function revoke(name: string) {
    if (busy || saving) return
    saving = true
    failed = false
    try {
      await api('revoke_tool_grants', { id, name })
      grantChanges.revision++
    } catch {
      failed = true
    } finally {
      saving = false
    }
  }
</script>

<section>
  <strong>{t('Постоянные разрешения в этом чате', 'Saved permissions in this chat')}</strong>
  {#if workspace}<p class="sub"><code dir="ltr">{visible(workspace)}</code></p>{/if}
  <p class="sub">
    {t(
      'Отзыв сразу удаляет все сохранённые разрешения инструмента. Права выбранного режима сохраняются.',
      'Revoke immediately clears all saved permissions for a tool. The current mode still applies.',
    )}
  </p>
  {#if failed}<p class="error" role="alert">{t('Не удалось отозвать разрешения.', 'Could not revoke permissions.')}</p>{/if}
  {#each grants as grant (grant.name)}
    <div class="row">
      <code class="grow">{grant.name} · {grant.count}</code>
      <button type="button" disabled={busy || saving} onclick={() => revoke(grant.name)}
        title={t('Отозвать все разрешения', 'Revoke all grants for') + ' · ' + grant.name}>{t('Отозвать', 'Revoke')}</button>
    </div>
    {#each grant.scopes ?? [{ kind: 'legacy' }] as scope}
      <div class="sub" dir="auto">{scopeText(scope)}</div>
    {/each}
  {/each}
</section>

<style>
  section {
    width: 100%;
    padding-block: 10px;
    overflow-wrap: anywhere;
  }
  .row {
    margin-top: 5px;
  }
  .sub {
    white-space: pre-wrap;
  }
</style>
