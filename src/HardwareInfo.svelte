<script lang="ts">
  import { memory, errorHint } from './backend'
  import type { Hardware, Estimate } from './contract'
  import type { T } from './help'
  let { hw, estimate, t }: { hw?: Hardware; estimate?: Estimate; t: T } = $props()
  const gib = (n: number) =>
    (n / 1024).toLocaleString(t('ru', 'en'), { maximumFractionDigits: 3 }) + t(' ГиБ', ' GiB')
</script>

{#if hw}
  <div class="data panel">
    <strong>{hw.cpu_name || 'CPU'}</strong>
    <div>
      {t('Физические ядра', 'Physical cores')} · {hw.physical_cores ?? '—'}　{t(
        'Доступные потоки',
        'Available threads',
      )} · {hw.logical_cpus}
    </div>
    <div>
      RAM · {memory(hw.ram_available_mib, t)} / {memory(hw.ram_total_mib, t)}
      {t('свободно', 'available')}
    </div>
    {#each hw.gpus as gpu}
      <strong>{gpu.name}</strong>
      <div>
        {gpu.shared
          ? t('Общая память с CPU', 'Shared system memory')
          : 'VRAM · ' + memory(gpu.free_mib, t) + ' / ' + memory(gpu.total_mib, t)}
        · {gpu.cuda ? 'CUDA' : t('CUDA недоступна', 'CUDA unavailable')}
      </div>
    {:else}<div class="sub">
        {t(
          'Видеокарты не обнаружены. Доступен режим CPU.',
          'No graphics cards detected. CPU mode is available.',
        )}
      </div>{/each}
  </div>
{/if}
{#if estimate}
  <div class="data panel">
    <strong
      >{t('Оценка памяти', 'Estimated memory')} · RAM {memory(estimate.ram_mib, t)} · VRAM {memory(
        estimate.vram_mib,
        t,
      )}</strong
    >
    <div class="sub">
      {t('Веса', 'Weights')}
      {memory(estimate.weights_mib, t)} · {t('Контекст', 'Context')}
      {memory(estimate.context_mib, t)} · {t('Буферы', 'Buffers')}
      {memory(estimate.buffers_mib, t)}
      {#if estimate.ram_budget_mib != null}
        · {t('Бюджет RAM', 'RAM budget')} {memory(estimate.ram_budget_mib, t)}
      {/if}
    </div>
    <div class="sub">
      {t(
        'Оценка приблизительная. Уточните расход после загрузки в диагностике.',
        'Approximate. Check actual usage in Diagnostics after loading.',
      )}
    </div>
    {#if estimate.warnings.includes('ram_low') && estimate.deficit_mib != null && estimate.budget_mib != null}
      <strong>
        {#if estimate.ram_mib != null && estimate.vram_mib != null}
          {t('Требуется', 'Required')} {gib(estimate.ram_mib + estimate.vram_mib)} ·
        {/if}
        {t('Доступно с учётом резервов', 'Available after reserves') + ' ' + gib(estimate.budget_mib)} ·
        {t('Дефицит', 'Shortfall') + ' ' + gib(estimate.deficit_mib)}
      </strong>
    {:else if estimate.budget_mib == null}
      <div class="sub">
        {t('Недостаточно данных для оценки доступной памяти.', 'Available memory could not be estimated.')}
      </div>
    {/if}
    {#each [...estimate.errors, ...estimate.warnings] as code}<div class="error">
        {errorHint(code, t) || code}
      </div>{/each}
  </div>
{/if}

<style>
  .data {
    padding: 12px 14px;
    display: grid;
    gap: 6px;
    margin-block: 12px;
    font-size: 0.94rem;
    overflow-wrap: anywhere;
  }
  .error {
    padding: 7px;
  }
</style>
