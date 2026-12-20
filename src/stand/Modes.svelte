<script lang="ts">
  import type { StandMode, StandProfile, StandResources } from '../contract'
  import type { T } from '../help'
  import type { Variant } from './stand'
  import { defaultRoundLimit, describe } from './stand'

  let { variant, profile = $bindable(), resources, t }: {
    variant: Variant
    profile: StandProfile
    resources?: StandResources
    t: T
  } = $props()
  const mode = $derived(profile.execution ?? 'model')
  const skills = $derived(resources?.skills ?? [])
  const tools = $derived(resources?.tools ?? [])
  const modes = ['model', 'skills', 'agent'] as const
  const labels = { model: 'Model', skills: 'Skills', agent: 'Agent' }

  function change(next: StandMode) {
    if (mode === next) return
    const aliases = next === 'model' ? [] : profile.skill_aliases ?? []
    const names = next === 'agent' ? ['read_file', 'directory_tree'] : []
    profile = { ...profile, execution: next, skill_aliases: aliases, tool_names: names }
  }
  function toggle(key: 'skill_aliases' | 'tool_names', item: string) {
    const current = profile[key] ?? []
    profile[key] = current.includes(item) ? current.filter(v => v !== item) : [...current, item]
  }
</script>

<div class="modes">
  <div class="switch" role="group" aria-label={t('Вариант', 'Variant') + ' ' + variant}>
    {#each modes as key}
      <button type="button" aria-pressed={mode === key} onclick={() => change(key)}>{labels[key]}</button>
    {/each}
  </div>
  {#if mode !== 'model'}
    {#if !resources}
      <p>{t('Загрузка…','Loading…')}</p>
    {:else}
      <details open={mode === 'skills'}>
        <summary>{t('Скиллы', 'Skills')} · {profile.skill_aliases?.length ?? 0}</summary>
        {#if resources.skill_error}
          <p class="error">{describe(resources.skill_error,t)}</p>
        {:else}
          <div class="list">
            {#each skills as skill}
              <label title={skill.description}>
                <input type="checkbox" checked={profile.skill_aliases?.includes(skill.alias)}
                  onchange={() => toggle('skill_aliases', skill.alias)} />
                <span>{skill.name} <small>@{skill.alias}</small></span>
              </label>
            {:else}
              <p>{t('Подключите скиллы в настройках приложения.', 'Enable skills in Settings.')}</p>
            {/each}
          </div>
          {#each profile.skill_aliases ?? [] as alias}
            {#if !skills.some(s => s.alias === alias)}
              <button type="button" onclick={() => toggle('skill_aliases', alias)}>{t('Убрать недоступный','Remove unavailable')} · {alias}</button>
            {/if}
          {/each}
        {/if}
      </details>
      {#if mode === 'agent'}
        <label class="rounds">
          {t('Лимит раундов','Round limit')}
          <input type="number" min="1" max="128" required value={profile.round_limit ?? defaultRoundLimit}
            oninput={(e) => (profile.round_limit = e.currentTarget.valueAsNumber)} />
          <small>1–128</small>
        </label>
        <details>
          <summary>{t('Инструменты','Tools')} · {profile.tool_names?.length ?? 0}</summary>
          <div class="list tools">
            {#each tools as tool}
              {@const selected = profile.tool_names?.includes(tool.name)}
              <label title={tool.description}>
                <input type="checkbox" checked={selected} disabled={!tool.available && !selected}
                  onchange={() => toggle('tool_names',tool.name)} />
                <span>{tool.name} <small>{!tool.available ? t('Недоступен','Unavailable') : tool.network ? t('Сеть','Network') : tool.runner ?? ''}</small></span>
              </label>
            {/each}
          </div>
          {#each profile.tool_names ?? [] as name}
            {#if !tools.some(x => x.name === name)}
              <button type="button" onclick={() => toggle('tool_names',name)}>{t('Убрать недоступный','Remove unavailable')} · {name}</button>
            {/if}
          {/each}
        </details>
        <p>{t('Файловые операции выполняются на временных копиях вложений. Команды и сеть требуют разрешения.', 'File operations use temporary copies of attachments. Commands and network access require approval.')}</p>
      {/if}
    {/if}
  {/if}
</div>

<style>
  .modes { padding: 12px 16px 0; min-width: 0; }
  .switch { display: grid; grid-template-columns: repeat(3,minmax(0,1fr)); gap: 3px; background: var(--surface-3); padding: 3px; border-radius: var(--r-control); }
  .switch button { background: transparent; border-color: transparent; justify-content: center; padding: 5px 2px; min-width: 0; color: var(--text-3); }
  .switch button[aria-pressed=true] { border-color: var(--tone); color: var(--tone); background: var(--tint); font-weight: 650; }
  details { margin-top: 9px; }
  summary { font-weight: 600; padding-block: 4px; }
  p, small { color: var(--text-3); font-size: .9rem; }
  p { margin: 6px 0; }
  .list { max-height: 12rem; overflow: auto; }
  label { display: flex; align-items: center; gap: 7px; padding: 5px; cursor: pointer; }
  label:hover { background: var(--surface-3); }
  input { flex: none; accent-color: var(--tone); }
  .rounds { padding: 6px 0 0; cursor: default; }
  .rounds input { width: 6rem; min-height: 28px; padding: 2px 6px; }
  .tools label { min-height: 24px; padding-block: 2px; line-height: 1.3; }
  .tools input { min-height: 0; margin-block: 0; padding: 0; }
</style>
