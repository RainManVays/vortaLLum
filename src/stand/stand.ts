import type { StandDecision, StandEvent, StandProfile, StandRun, StandStatus, Comparison, Model } from '../contract'
import { errorHint } from '../backend'
import type { T } from '../help'

export type NamedProfile = { name: string; profile: StandProfile }
export const defaultRoundLimit = 24
export const variants = ['A', 'B'] as const
export type Variant = typeof variants[number]

export function defaults(model?: Model): StandProfile {
  const context = Math.min(model?.context_train ?? 8192, model?.recommended.context ?? 8192)
  return {
    preset: model?.id ?? '', engine: 'native', mode: 'cpu', thinking: false,
    context, max_tokens: Math.min(1024, Math.floor(context / 2)), seed: 42, system: '',
    temperature: model?.recommended.temperature ?? 0.7,
    ram_limit_mib: null, vram_target_mib: 10240,
  }
}

export function statusLabel(status: StandStatus, t: T) {
  return {
    running: t('Выполняется', 'Running'),
    queued: t('В очереди', 'Queued'),
    completed: t('Готово', 'Completed'),
    failed: t('Ошибка', 'Failed'),
    cancelled: t('Отменено', 'Cancelled'),
    interrupted: t('Прервано', 'Interrupted'),
  }[status] ?? status
}

export function describe(problem: unknown, t: T) {
  const msg = String(problem)
  const explanations: Record<string, string> = {
    round_limit: t('Агент достиг лимита раундов. Проверьте вызовы инструментов. Лимит можно увеличить в карточке варианта.', 'Agent round limit reached. Review tool calls. You can raise the limit in the variant card.'),
    invalid_mode_selection: t('Для Skills выберите хотя бы один скилл, для Agent — хотя бы один инструмент.', 'Select at least one skill for Skills or one tool for Agent.'),
    invalid_agent_filename: t('Для Agent нужны уникальные имена файлов без точки в начале.', 'Agent needs unique filenames without a leading dot.'),
    tool_unavailable: t('Проверьте доступность выбранного инструмента.', 'Check the selected tool is available.'),
    profile_exists: t('Это название занято.', 'That name is taken.'),
    stale_plan: t('Условия изменились. Проверьте параметры и повторите запуск.', 'Conditions changed. Review the settings and run again.'),
    context_full: t('Вход превышает окно модели. Увеличьте контекст или сократите запрос.', 'Input exceeds the model window. Increase context or shorten the prompt.'),
    missing_part: t('Проверьте файлы модели в каталоге.', 'Check the model files in the catalog.'),
  }
  const hint = explanations[msg.split(':')[0]] ?? errorHint(msg, t)
  return hint ? hint + ' · ' + msg : msg
}

export const pending = (run: StandRun) => ['queued', 'running'].includes(run.status)

// Late, reordered and duplicate events must never change a finished attempt.
export function consume(comparison: Comparison, e: StandEvent, seen: Map<string, number>) {
  if (e.v !== 1 || e.comparison_id !== comparison.comparison_id || (seen.get(e.run_id) ?? -1) >= e.seq) return
  const run = comparison.runs.find(r => r.run_id === e.run_id)
  if (!run || !pending(run) || run.variant !== e.variant || e.generation !== run.generation) return
  seen.set(e.run_id, e.seq)
  const p = e.payload
  switch (e.kind) {
    case 'decision':
      if (p.name && p.call_id) run.decision = p as StandDecision
      break
    case 'text':
    case 'reasoning':
      run[e.kind] = (p.reset ? '' : run[e.kind] || '') + (p.text ?? '')
      break
    case 'usage.updated':
      run.usage = p.usage ?? run.usage
      break
    case 'model.state':
      return p.state
    case 'running':
      run.status = 'running'
      break
    case 'failed':
    case 'interrupted':
    case 'completed':
    case 'cancelled':
      delete run.decision
      run.status = e.kind
      run.text = p.text ?? run.text
      run.reasoning = p.reasoning ?? run.reasoning
      run.usage = p.usage ?? run.usage
      run.error = p.error ?? null
  }
}
