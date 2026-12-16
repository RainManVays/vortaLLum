<script lang="ts">
  import { Settings2, RotateCw, X } from 'lucide-svelte'
  import type { T } from './help'
  import type { Settings } from './contract'
  import type { monitorTools } from './toolInfo.svelte'
  import ToolSnapshot from './ToolSnapshot.svelte'
  let {
    t,
    diagnostics,
    current,
    manage,
  }: {
    t: T
    diagnostics: ReturnType<typeof monitorTools>
    current: Settings
    manage: () => void
  } = $props()
  let dialog: HTMLDialogElement
  export function show() {
    diagnostics.refresh()
    dialog.showModal()
    dialog.scrollTop = 0
  }
</script>

<dialog bind:this={dialog} aria-label={t('Инструменты', 'Tools')}>
  <header>
    <h2>{t('Инструменты', 'Tools')}</h2>
    <button
      class="icon"
      aria-label={t('Проверить заново', 'Check again')}
      title={t('Проверить заново', 'Check again')}
      onclick={diagnostics.refresh}><RotateCw class={diagnostics.pending ? 'spin' : ''} /></button
    >
    <span class="grow"></span>
    <button class="icon" aria-label={t('Закрыть', 'Close')} onclick={() => dialog.close()}><X /></button>
  </header>
  <div class="content">
    <p>
      {t(
        'Доступность для следующего запроса зависит от профиля, папки и среды выполнения. Решение о вызове принимает модель.',
        'Availability for the next request depends on the profile, folder and runtime. The model decides which tools to call.',
      )}
    </p>
    <p class="sub">
      {current.workspace ||
        (current.engine === 'demo'
          ? t('Виртуальная папка', 'Virtual folder')
          : t('Папка проекта не выбрана', 'No project folder selected'))}
    </p>
    {#if diagnostics.report}
      <ToolSnapshot {t} report={diagnostics.report} />
    {:else if diagnostics.pending}
      <p role="status">{t('Проверка доступности…', 'Checking availability…')}</p>
    {:else}
      <p class="error">{t('Ошибка проверки', 'Check failed')} · {diagnostics.error}</p>
    {/if}
  </div>
  <footer>
    <button
      class="primary"
      onclick={() => {
        dialog.close()
        manage()
      }}><Settings2 />{t('Настроить инструменты', 'Configure tools')}</button
    >
  </footer>
</dialog>

<style>
  dialog {
    width: min(94vw, 42rem);
    overflow-wrap: anywhere;
  }
  dialog[open] {
    display: flex;
    flex-direction: column;
  }
  .content {
    overflow: auto;
    min-height: 0;
    padding-right: 6px;
  }
</style>
