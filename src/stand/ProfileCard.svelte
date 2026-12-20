<script lang="ts">
  import Modes from './Modes.svelte'
  import type { Model, StandProfile, StandResources } from '../contract'
  import type { T } from '../help'
  import { engineName, modelName, modeName } from '../backend'
  import { defaults, type NamedProfile, type Variant } from './stand'
  let {
    variant, profile = $bindable(), catalog, library, t, resources,
  }: {
    variant: Variant
    profile: StandProfile
    resources?: StandResources
    catalog: Model[]
    library: NamedProfile[]
    t: T
  } = $props()
  const current = $derived(catalog.find(m => m.id === profile.preset))
  const mib = $derived(t('МиБ', 'MiB'))
  function changeModel(id: string) {
    const next = defaults(catalog.find(m => m.id === id))
    profile = { ...profile, preset: id, context: next.context, temperature: next.temperature }
  }
</script>

<div class="panel" class:secondary={variant === 'B'} data-variant={variant}>
  <header class="row">
    <strong class="badge">{variant}</strong>
    <h3 class="grow">{variant === 'A' ? t('Первый вариант', 'First variant') : t('Второй вариант', 'Second variant')}</h3>
    {#if library.length}
      <select aria-label={t('Загрузить профиль', 'Load profile') + ' ' + variant} onchange={(e) => {
        const picked = library.find(p => p.name === e.currentTarget.value)
        if (picked) profile = { ...picked.profile }
        e.currentTarget.value = ''
      }}>
        <option value="">{t('Профили', 'Profiles')}</option>
        {#each library as p}<option value={p.name}>{p.name}</option>{/each}
      </select>
    {/if}
  </header>
  <Modes {variant} bind:profile {resources} {t} />
  <div class="grid">
    <label class="wide">{t('Модель', 'Model')}
      <select value={profile.preset} onchange={(e) => changeModel(e.currentTarget.value)} required>
        {#if !current}
          <option value={profile.preset} disabled>{profile.preset || t('Выберите модель', 'Choose model')}</option>
        {/if}
        {#each catalog as m}
          <option value={m.id} disabled={!m.available}>{modelName(m, m.id)}{m.available ? '' : ' · ' + t('Недоступна', 'Unavailable')}</option>
        {/each}
      </select>
    </label>
    <label>{t('Движок', 'Engine')}
      <select bind:value={profile.engine}>
        {#each ['native','bigmoe'] as engine}<option value={engine}>{engineName(engine,t)}</option>{/each}
      </select>
    </label>
    <label>{t('Режим', 'Mode')}
      <select bind:value={profile.mode}>
        {#each ['cpu','hybrid'] as mode}<option value={mode}>{modeName(mode,t)}</option>{/each}
      </select>
    </label>
    <label>{t('Лимит RAM', 'RAM limit')} · {mib}
      <input type="number" min="1" max="1048576" placeholder={t('Без лимита', 'Unlimited')} bind:value={profile.ram_limit_mib} />
    </label>
    <label>{t('Размышление', 'Thinking')}
      <select bind:value={profile.thinking}>
        <option value={false}>{t('Выкл.', 'Off')}</option>
        <option value={true}>{t('Вкл.', 'On')}</option>
      </select>
    </label>
    {#if profile.mode === 'hybrid'}
      <label>{t('Бюджет VRAM', 'VRAM budget')} · {mib}
        <input type="number" min="385" max="1048576" required bind:value={profile.vram_target_mib} />
      </label>
    {/if}
    <details class="wide">
      <summary>{t('Инструкция и параметры', 'Instruction and parameters')} · {profile.context ?? '—'}</summary>
      <div class="grid">
        <label class="wide">{t('Системная инструкция', 'System instruction')}
          <textarea rows="3" bind:value={profile.system}></textarea>
        </label>
        <label>{t('Контекст', 'Context')}
          <input type="number" min="512" max={current?.context_train ?? 262144} required bind:value={profile.context} />
        </label>
        <label>{t('Токены ответа', 'Output tokens')}
          <input type="number" min="1" max={(profile.context ?? 8192) - 1} required bind:value={profile.max_tokens} />
        </label>
        <label>{t('Температура', 'Temperature')}
          <input type="number" min="0" max="2" step="any" required bind:value={profile.temperature} />
        </label>
        <label>Seed
          <input type="number" min="0" max="4294967295" required bind:value={profile.seed} />
        </label>
      </div>
    </details>
  </div>
</div>

<style>
  header {
    border-bottom: 1px solid var(--border-2);
    padding: 12px 16px;
  }
  h3 { margin: 0; }
  header select { max-width: 42%; }
  .grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 12px;
    padding: 15px 16px;
  }
  details .grid { padding: 12px 0 0; }
  .wide { grid-column: 1/-1; }
  label, details {
    min-width: 0;
    font-weight: 560;
    font-size: .9286rem;
    color: var(--text-3);
  }
  label { display: flex; flex-direction: column; gap: 5px; }
  input, select, textarea {
    font-size: 1rem;
    font-weight: 480;
    color: var(--text-1);
    width: 100%;
    min-height: 36px;
  }
  textarea { resize: vertical; }
  summary { padding: 4px 0; }
</style>
