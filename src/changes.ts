import type { Settings, Profiles } from './contract'
import { info, type T, type Field } from './help'
import { modelName, reloadKeys } from './backend'

type Key = keyof Settings
const fieldNames = {
  system: 'system_prompt',
  thinking: 'reasoning',
  models_root: 'root',
  moe_stream: 'bigmoe.expert_streaming',
  ram_expert_mib: 'bigmoe.ram_expert_mib',
  gpu_expert_mib: 'bigmoe.gpu_expert_mib',
  workspace: 'agent.workspace',
  policy: 'agent.policy',
  tools: 'agent.tool',
} as const

function label(t: T, key: Key) {
  if (key === 'agent') return t('Агент', 'Agent')
  const field: Field = key in fieldNames ? fieldNames[key as keyof typeof fieldNames] : (key as Field)
  return info(t, field).label
}

function diff(a: Partial<Settings>, b: Partial<Settings>) {
  const keys = new Set([...Object.keys(a), ...Object.keys(b)] as Key[])
  return [...keys].filter((k) => JSON.stringify(a[k]) !== JSON.stringify(b[k]))
}

export function changePlan(
  t: T,
  saved: Settings,
  next: Settings,
  before: Profiles,
  after: Profiles,
  deferred: boolean,
) {
  const keys = diff(saved, next)
  const rows: { when: string; fields: string }[] = []
  function add(when: string, fields: Key[]) {
    if (fields.length) rows.push({ when, fields: fields.map((k) => label(t, k)).join(', ') })
  }
  const live: Key[] = ['theme', 'locale', 'ui_font_size', 'chat_font_size']
  const restart = keys.filter((k) => reloadKeys.includes(k))
  if (restart.length) {
    const when =
      next.engine === 'demo'
        ? t('Переход в демо', 'Switch to demo')
        : deferred && saved.engine !== 'demo'
          ? t('Перезагрузка после ответа', 'Reload after reply')
          : t('При следующей загрузке модели', 'On next model load')
    add(when, restart)
  }
  add(
    t('Со следующего запроса', 'Next request'),
    keys.filter((k) => !live.includes(k) && !reloadKeys.includes(k) && k !== 'idle_seconds'),
  )
  add(
    t('Предпросмотр сразу', 'Live preview'),
    keys.filter((k) => live.includes(k)),
  )
  if (keys.includes('idle_seconds')) add(t('При применении', 'When applied'), ['idle_seconds'])
  add(
    t('Общие настройки для других профилей', 'Defaults for other profiles'),
    diff(before.common, after.common).filter((k) => !keys.includes(k)),
  )
  for (const id of new Set([...Object.keys(before.overrides), ...Object.keys(after.overrides)])) {
    const fields = diff(before.overrides[id] ?? {}, after.overrides[id] ?? {}).filter(
      (k) => id !== next.preset || !keys.includes(k),
    )
    add(modelName(undefined, id), fields)
  }
  if (JSON.stringify(before.prompts) !== JSON.stringify(after.prompts))
    rows.push({ when: t('При сохранении', 'On save'), fields: t('Библиотека промптов', 'Prompt library') })
  if (JSON.stringify(before.logging) !== JSON.stringify(after.logging))
    rows.push({ when: t('При сохранении', 'On save'), fields: t('Журналы', 'Logs') })
  if (JSON.stringify(before.skills) !== JSON.stringify(after.skills))
    rows.push({ when: t('Со следующего запроса', 'Next request'), fields: t('Скиллы', 'Skills') })
  if (JSON.stringify(before.tools_catalog) !== JSON.stringify(after.tools_catalog))
    rows.push({ when: t('При сохранении', 'On save'), fields: t('Каталог инструментов', 'Tool catalog') })
  return rows
}
