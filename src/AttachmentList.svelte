<script lang="ts">
  import { FileText, Image, X } from 'lucide-svelte'
  import type { Attachment } from './contract'
  import type { T } from './help'
  let {
    t,
    files,
    remove,
    busy = false,
  }: { t: T; files: Attachment[]; remove?: (id: string) => void; busy?: boolean } = $props()
</script>

<ul aria-label={t('Вложения', 'Attachments')} class:editable={!!remove}>
  {#each files as file}
    {@const characters = Array.from(file.name)}
    <li title={file.name + ' · ' + file.mime + ' · ' + file.bytes + ' ' + t('байт', 'bytes')}>
      {#if file.mime.startsWith('image/')}<Image />{:else}<FileText />{/if}
      <bdi
        ><span class="ellipsis">{characters.slice(0, -12).join('')}</span>{characters
          .slice(-12)
          .join('')}</bdi
      >
      <span
        >{file.bytes < 1024
          ? file.bytes + ' ' + t('Б', 'B')
          : Math.ceil(file.bytes / 1024) + ' ' + t('КиБ', 'KiB')}</span
      >
      {#if remove}
        <button
          type="button"
          class="icon"
          disabled={busy}
          aria-label={t('Убрать', 'Remove') + ' · ' + file.name}
          title={t('Убрать из черновика', 'Remove from draft')}
          onclick={() => remove?.(file.id)}
        >
          <X />
        </button>
      {/if}
    </li>
  {/each}
</ul>

<style>
  ul {
    display: flex;
    flex-wrap: wrap;
    list-style: none;
    padding: 0;
    gap: 6px;
    margin: 6px 0 0;
    white-space: normal;
  }
  ul.editable {
    margin: 0 0 10px;
    overflow: auto;
    max-height: 14vh;
  }
  li {
    display: flex;
    align-items: center;
    gap: 6px;
    background: var(--surface-3);
    border: 1px solid var(--border-2);
    border-radius: 7px;
    max-width: min(100%, 320px);
    min-height: 30px;
    font-size: 0.9286rem;
    padding: 3px 8px;
  }
  .editable li {
    padding: 1px 3px 1px 8px;
    background: var(--surface-1);
  }
  bdi {
    display: flex;
    white-space: nowrap;
    min-width: 0;
  }
  li > span {
    white-space: nowrap;
    font-size: 0.7857rem;
    color: var(--text-3);
  }
  button.icon {
    min-height: 24px;
    width: 24px;
    height: 24px;
  }
  li :global(svg.lucide) {
    width: 15px;
    height: 15px;
    color: var(--accent-text);
  }
  button :global(svg.lucide) {
    color: var(--text-3);
  }
</style>
