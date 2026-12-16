<script lang="ts">
  import { Check, Copy, FileText, X } from 'lucide-svelte'
  import { buildInfo } from 'virtual:build-info'
  import logo from '../src-tauri/icons/icon.png'
  import license from '../LICENSE?raw'
  import changes from '../CHANGELOG.md?raw'
  import type { T } from './help'
  import { copy } from './markdown'

  let { t }: { t: T } = $props()
  const files = { 'CHANGELOG.md': changes, LICENSE: license }
  let opened = $state<keyof typeof files>('CHANGELOG.md')
  let dialog: HTMLDialogElement
  let copied = $state<boolean>()
  const commit = $derived(buildInfo.commit ?? t('Недоступен', 'Unavailable'))
  const details = $derived(['vortaLLum ' + buildInfo.version, buildInfo.date, 'Git ' + commit].join('\n'))

  function open(file: keyof typeof files) {
    opened = file
    dialog.showModal()
    dialog.scrollTop = 0
  }
</script>

<div class="identity row">
  <img src={logo} alt="" width="44" height="44" />
  <div>
    <h2>vortaLLum</h2>
    <span class="sub">{t('Версия', 'Version')} {buildInfo.version}</span>
  </div>
</div>
<dl>
  <div>
    <dt>{t('Дата сборки', 'Build date')}</dt>
    <dd><time datetime={buildInfo.date}>{buildInfo.date.slice(0, 19).replace('T', ' ')} UTC</time></dd>
  </div>
  <div>
    <dt>{t('Коммит', 'Commit')}</dt>
    <dd>{commit}</dd>
  </div>
</dl>
<div class="row actions">
  <button type="button" onclick={async () => (copied = await copy(details))}>
    {#if copied}<Check />{:else}<Copy />{/if}
    {t('Копировать сведения', 'Copy details')}
  </button>
  <span role="status" class="sub">
    {#if copied === true}{t('Скопировано', 'Copied')}
    {:else if copied === false}{t('Ошибка копирования', 'Copy failed')}{/if}
  </span>
</div>
<div class="row actions">
  <button type="button" aria-haspopup="dialog" onclick={() => open('CHANGELOG.md')}
    ><FileText />CHANGELOG.md</button
  >
  <button type="button" aria-haspopup="dialog" onclick={() => open('LICENSE')}><FileText />LICENSE</button>
</div>

<dialog bind:this={dialog} aria-label={opened}>
  <header>
    <h2>{opened}</h2>
    <button class="icon" type="button" aria-label={t('Закрыть', 'Close')} onclick={() => dialog.close()}
      ><X /></button
    >
  </header>
  <pre>{files[opened]}</pre>
</dialog>

<style>
  .identity {
    gap: 14px;
  }
  h2 {
    margin: 0;
  }
  dl {
    margin: 20px 0 14px;
  }
  dl div {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 12px;
    border-bottom: 1px solid var(--border-1);
    padding: 10px 0;
  }
  dt {
    width: 32%;
    min-width: 8em;
    color: var(--text-3);
  }
  dd {
    font-family: var(--font-code);
    margin: 0;
  }
  .actions {
    flex-wrap: wrap;
    margin-top: 14px;
  }
  dialog {
    width: min(760px, 94vw);
    padding-top: 0;
  }
  header {
    position: sticky;
    top: 0;
    padding-block: 12px;
    background: var(--surface-3);
    border-bottom: 1px solid var(--border-1);
  }
  pre {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    line-height: 1.6;
    margin: 0;
  }
</style>
