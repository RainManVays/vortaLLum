<script lang="ts">
  import { Undo2 } from 'lucide-svelte'
  import type { Settings, Model, Profiles } from './contract'
  import { info, type Field, type T } from './help'
  import { engineName, modeName } from './backend'
  let {
    t,
    profiles,
    base,
    model,
    preset,
    common,
    setting,
    field,
    reset,
  }: {
    t: T
    profiles: Profiles
    base: Settings
    model?: Pick<Model, 'recommended'>
    preset: string
    common: boolean
    setting: keyof Settings
    field: Field
    reset: () => void
  } = $props()
  let custom = $derived(Object.hasOwn(profiles.overrides[preset] ?? {}, setting))
  let recommended = $derived(model?.recommended?.[setting])
  let label = $derived(info(t, field).label)
  function format(v: unknown) {
    if (v == null) return setting === 'ram_limit_mib' ? t('Без лимита', 'Unlimited') : t('Авто', 'Auto')
    if (setting.endsWith('_mib')) return String(v) + t(' МиБ', ' MiB')
    if (setting === 'mode') return modeName(String(v), t)
    if (setting === 'engine') return engineName(String(v), t)
    if (typeof v === 'boolean') return v ? t('Вкл.', 'On') : t('Выкл.', 'Off')
    if (setting === 'tools' && Array.isArray(v)) return String(v.length)
    if (typeof v === 'string' && !v.length) return t('Пусто', 'Empty')
    return String(v)
  }
</script>

{#if !common}
  <div class="sources">
    <span class:active={!custom && recommended === undefined} title={format(base[setting])}
      >{t('По умолчанию', 'Default')} · {format(base[setting])}</span
    >
    {#if recommended !== undefined}<span class:active={!custom}
        >{t('Из настроек модели', 'Model recommendation')} · {format(recommended)}</span
      >{/if}
    {#if custom}
      <span class="active">{t('Своё значение', 'Custom')}</span>
      <button
        class="plain"
        type="button"
        aria-label={setting === 'context'
          ? t('Вернуть размер контекста', 'Restore context size')
          : t('Сбросить', 'Reset') + ' · ' + label}
        title={t('Вернуть унаследованное значение', 'Restore inherited value')}
        onclick={reset}
        ><Undo2 />{setting === 'context'
          ? t('Вернуть размер контекста', 'Restore context size')
          : t('Сбросить', 'Reset')}</button
      >
    {/if}
  </div>
{/if}

<style>
  .sources {
    display: flex;
    align-items: center;
    width: 100%;
    gap: 5px;
    flex-wrap: wrap;
    line-height: 1.45;
    font-size: 0.8571rem;
    color: var(--text-3);
  }
  .sources span {
    max-width: 100%;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    border-radius: 4px;
    padding: 2px 6px;
    background: var(--surface-2);
  }
  .sources .active {
    color: var(--accent-text);
    background: var(--accent-bg);
    font-weight: 550;
  }
  button.plain {
    font-size: 0.8571rem;
    min-height: 22px;
    padding: 2px 4px;
    gap: 4px;
  }
  button :global(svg.lucide) {
    width: 14px;
    height: 14px;
  }
</style>
