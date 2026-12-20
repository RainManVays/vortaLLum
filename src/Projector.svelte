<script lang="ts">
  import { Aperture, ChevronDown } from 'lucide-svelte'
  import type { Model, Settings, Status } from './contract'
  import type { T } from './help'
  import { memory, projector, modelName } from './backend'
  import Help from './Help.svelte'

  let { t, model, config, status, change }: {
    t: T
    model: Model
    config: Settings
    status: Status
    change: (key: 'vision_mode' | 'projector_file', value: string) => void
  } = $props()
  const files = $derived(model.projectors ?? [])
  const choice = $derived(projector(model, config))
  const big = $derived(config.engine === 'bigmoe')
  const off = $derived(config.vision_mode === 'off')
  const loaded = $derived(status.state === 'ready' && status.preset === model.id && status.vision)
  const title = $derived(modelName(model, model.id))
  const mode = $derived(off ? t('Отключено','Off') : t('С моделью','With model'))
</script>

<details class="projector">
  <summary class="row">
    <Aperture />
    <span class="grow">{t('Проектор', 'Projector')} · {mode}{!big && !off ? ' · RAM' : ''}</span>
    {#if choice}<span class="sub">{memory(choice.bytes / 1048576, t)}</span>
    {:else}<span class="error">{t('Файл недоступен', 'File unavailable')}</span>{/if}
    <ChevronDown />
  </summary>
  <div class="fields">
    <div>
      <div class="row">{t('Загрузка','Loading')}<Help {t} field="vision_mode" current={mode} /></div>
      <select aria-label={t('Загрузка проектора','Projector loading') + ' · ' + title}
        value={off ? 'off' : 'always'}
        onchange={(e) => change('vision_mode', e.currentTarget.value)}>
        <option value="always">{t('С моделью','With model')}</option>
        <option value="off">{t('Отключено','Off')}</option>
      </select>
    </div>
    <div>
      <div class="row">{t('Файл проектора','Projector file')}<Help {t} field="projector_file" current={choice?.file || '—'} /></div>
      <select aria-label={t('Файл проектора','Projector file') + ' · ' + title} title={choice?.file}
        value={config.projector_file || ''} disabled={off}
        onchange={(e) => change('projector_file', e.currentTarget.value)}>
        <option value="">{t('Авто','Auto')} · {files[0]?.file.split('/').pop() || '—'}</option>
        {#if !choice && config.projector_file}<option disabled value={config.projector_file}>{config.projector_file}</option>{/if}
        {#each files as file}
          <option value={file.file}>{file.file} · {memory(file.bytes / 1048576,t)}</option>
        {/each}
      </select>
    </div>
  </div>
  <p class="sub">
    {#if big}
      {t('BigMoeOnEdge может загрузить соседний проектор сам. Отключение блокирует передачу изображений.', 'BigMoeOnEdge may load a nearby projector automatically. Off blocks image input.')}
    {:else if off}
      {t('При следующем запуске доступен только текст.', 'Text only on next load.')}
    {:else}
      {t('Зрение можно отключить в меню «⋯» у названия диалога.', 'Turn vision off in the ⋯ menu next to the chat title.')}
      {t('Картинки обрабатывает CPU. После загрузки проектор остаётся в RAM до выгрузки модели.', 'The CPU processes images. Once loaded, the projector stays in RAM until unload.')}
    {/if}
  </p>
  {#if loaded}<p class="sub">{t('Сейчас загружен','Currently loaded')} · {status.projector}</p>{/if}
</details>

<style>
  .projector { border: 1px solid var(--border-1); border-radius: 9px; margin: 8px 0; padding: 8px 12px; background: var(--surface-1); }
  summary { cursor: pointer; list-style: none; flex-wrap: wrap; font-weight: 500; color: var(--text-1); }
  summary::-webkit-details-marker { display:none }
  summary :global(svg:first-child) { color: var(--accent-text) }
  details[open] summary :global(svg:last-child) { transform: rotate(180deg) }
  .fields { display: grid; grid-template-columns: repeat(auto-fit,minmax(min(100%,215px),1fr)); gap: 12px; margin: 10px 0; }
  .fields > div { min-width: 0 }
  select { width: 100%; margin-top: 4px; text-overflow: ellipsis }
  p { margin: 6px 0; overflow-wrap: anywhere }
</style>
