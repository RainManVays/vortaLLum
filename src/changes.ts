import type { Settings, Profiles } from './contract'
import { info, type T, type Field } from './help'
import { engineName, modeName, reloadKeys } from './backend'

type Key = keyof Settings
const fieldNames: Partial<Record<Key, Field>> = {
  system: 'system_prompt',
  thinking: 'reasoning',
  models_root: 'root',
  moe_stream: 'bigmoe.expert_streaming',
  gpu_layers: 'bigmoe.gpu_layers',
  ram_expert_mib: 'bigmoe.ram_expert_mib',
  gpu_expert_mib: 'bigmoe.gpu_expert_mib',
  agent: 'agent.enabled',
  workspace: 'agent.workspace',
  policy: 'agent.policy',
  tools: 'agent.tool',
}

const sections = {
  chat: [
    'context',
    'max_tokens',
    'temperature',
    'thinking',
    'top_p',
    'top_k',
    'min_p',
    'presence_penalty',
    'repeat_penalty',
    'seed',
  ],
  prompts: ['system'],
  model: ['models_root', 'vision_mode', 'projector_file'],
  memory: [
    'engine',
    'mode',
    'gpu_id',
    'ram_limit_mib',
    'vram_target_mib',
    'reserve_mib',
    'threads',
    'threads_auto',
    'moe_stream',
    'gpu_layers',
    'gpu_expert_mib',
    'ram_expert_mib',
    'idle_seconds',
  ],
  agent: ['agent', 'workspace', 'policy', 'round_limit', 'tools'],
  view: ['locale', 'theme', 'ui_font_size', 'chat_font_size'],
} satisfies Record<string, Key[]>

export function setting(key: Key) {
  const section = Object.entries(sections).find(([, keys]) => (keys as Key[]).includes(key))?.[0] ?? 'chat'
  return { section, field: fieldNames[key] ?? (key as Field) }
}

export function policyName(t: T, policy: Settings['policy']) {
  return {
    ask_each: t('Спрашивать', 'Ask'),
    read: t('Чтение папки', 'Read folder'),
    approve: t('Автосогласование', 'Approve for me'),
    full: t('Все в песочнице', 'Sandbox access'),
    host: t('Полный доступ', 'Full access'),
  }[policy]
}

export const defaultLog: NonNullable<Profiles['logging']> = { level: 'info', size_mib: 5, files: 3 }
export const logLimits = { size_mib: 128, files: 30 }
export function validLimit(key: keyof typeof logLimits, value: number) {
  return Number.isInteger(value) && value >= 1 && value <= logLimits[key]
}

function diff(a: Partial<Settings>, b: Partial<Settings>) {
  const keys = new Set([...Object.keys(a), ...Object.keys(b)] as Key[])
  return [...keys].filter((k) => JSON.stringify(a[k]) !== JSON.stringify(b[k]))
}

export interface Change {
  section: string
  field?: Field
  preset?: string
  scope: string
  label: string
  when: string
  value?: string
}

export function changePlan(
  t: T,
  saved: Settings,
  next: Settings,
  before: Profiles,
  after: Profiles,
  deferred: boolean,
  name: (id: string) => string,
  inherited: (id: string, common: Partial<Settings>) => Settings,
) {
  const rows: Change[] = []
  const chat = t('Этот чат', 'This chat')
  const app = t('Приложение', 'Application')
  const defaults = t('Значения по умолчанию', 'Defaults')
  const apply = deferred ? t('После ответа', 'After reply') : t('При сохранении', 'On save')
  const request = t('Со следующего запроса', 'Next request')
  function format(key: Key, value: unknown) {
    if (value === undefined) return t('Наследовать', 'Inherit')
    if (value === null) return key === 'ram_limit_mib' ? t('Без лимита', 'Unlimited') : t('Авто', 'Auto')
    if (key === 'vision_mode') return value === 'off' ? t('Отключено', 'Off') : t('С моделью', 'With model')
    if (key === 'projector_file') return String(value).split('/').pop() || t('Автовыбор', 'Automatic')
    if (key === 'preset') return name(String(value))
    if (key === 'theme')
      return value === 'system'
        ? t('Системная', 'System')
        : value === 'light'
          ? t('Светлая', 'Light')
          : t('Тёмная', 'Dark')
    if (key === 'locale')
      return value === 'system' ? t('Системный', 'System') : value === 'ru' ? 'Русский' : 'English'
    if (key.endsWith('_font_size')) return value + ' px'
    if (key === 'idle_seconds') return value + t(' с', ' s')
    if (key === 'mode') return modeName(String(value), t)
    if (key === 'engine') return engineName(String(value), t)
    if (key === 'policy') return policyName(t, value as Settings['policy'])
    if (typeof value === 'boolean') return value ? t('Вкл.', 'On') : t('Выкл.', 'Off')
    if (typeof value === 'number' && !Number.isFinite(value)) return '—'
    return String(value) + (key.endsWith('_mib') ? t(' МиБ', ' MiB') : '')
  }
  function add(key: Key, scope: string, a: unknown, b: unknown, preset?: string) {
    const { section, field } = setting(key)
    const active = (!preset || preset === next.preset) && saved[key] !== next[key]
    const when =
      section === 'view'
        ? t('Предпросмотр сразу', 'Live preview')
        : reloadKeys.includes(key)
          ? active && next.engine === 'demo'
            ? t('Переход в демо', 'Switch to demo')
            : active && deferred && saved.engine !== 'demo'
              ? t('Перезагрузка после ответа', 'Reload after reply')
              : t('При следующей загрузке модели', 'On next model load')
          : key === 'idle_seconds'
            ? apply
            : request
    // Keep instructions and local paths out of the list. The permissions banner identifies the workspace.
    const previous = preset && a === undefined ? inherited(preset, before.common)[key] : a
    const reset = preset && b === undefined
    const target = reset ? inherited(preset, after.common)[key] : b
    const value = ['system', 'workspace', 'models_root'].includes(key)
      ? undefined
      : key === 'tools'
        ? (b as string[] | undefined)?.join(', ') || (b ? t('Нет', 'None') : t('Наследовать', 'Inherit'))
        : format(key, previous) + ' → ' + format(key, target) + (reset ? t(' · Сброс', ' · Reset') : '')
    rows.push({ section, field, scope, preset, when, label: info(t, field).label, value })
  }
  for (const key of ['agent', 'workspace', 'policy', 'preset'] as const) {
    if (saved[key] !== next[key]) add(key, chat, saved[key], next[key])
  }
  for (const key of diff(before.common, after.common)) {
    const global = ['view', 'model'].includes(setting(key).section) || key === 'idle_seconds'
    add(key, global ? app : defaults, before.common[key], after.common[key])
  }
  for (const id of new Set([...Object.keys(before.overrides), ...Object.keys(after.overrides)])) {
    const old = before.overrides[id] ?? {}
    const current = after.overrides[id] ?? {}
    for (const key of diff(old, current)) {
      add(key, t('Все чаты с ', 'All chats with ') + name(id), old[key], current[key], id)
    }
  }
  const changed = (key: keyof Profiles) => JSON.stringify(before[key]) !== JSON.stringify(after[key])
  if (changed('prompts')) {
    const names = new Set<string>()
    for (const prompt of [...before.prompts, ...after.prompts]) {
      const match = (entry: typeof prompt) =>
        entry.id === prompt.id && entry.name === prompt.name && entry.text === prompt.text
      if (!before.prompts.some(match) || !after.prompts.some(match)) names.add(prompt.name)
    }
    rows.push({
      section: 'prompts',
      scope: app,
      when: apply,
      label: t('Библиотека промптов', 'Prompt library'),
      value: [...names].join(', '),
    })
  }
  if (changed('logging')) {
    const savedLog = before.logging ?? defaultLog
    for (const key of ['level', 'size_mib', 'files'] as const) {
      if (
        savedLog[key] === after.logging?.[key] &&
        (key !== 'level' || savedLog.trace_until === after.logging?.trace_until)
      )
        continue
      const field = `logging.${key}` as const
      const number = after.logging?.[key]
      const value =
        key === 'level'
          ? after.logging?.level.toUpperCase()
          : Number.isFinite(number)
            ? String(number) + (key === 'size_mib' ? t(' МиБ', ' MiB') : '')
            : '—'
      rows.push({ section: 'logging', field, scope: app, when: apply, label: info(t, field).label, value })
    }
  }
  if (changed('skills'))
    rows.push({ section: 'skills', scope: app, when: request, label: t('Скиллы', 'Skills') })
  if (changed('tools_catalog'))
    rows.push({
      section: 'agent',
      field: 'agent.tool',
      scope: app,
      when: apply,
      label: t('Каталог инструментов', 'Tool catalog'),
    })
  return rows
}

const synonyms: Partial<Record<Field, string>> = {
  locale: 'язык русский английский language english russian',
  theme: 'цвет светлая тёмная темная dark light',
  ui_font_size: 'шрифт меню размер масштаб text size zoom',
  chat_font_size: 'шрифт переписка размер сообщения text size',
  context: 'окно история токены ctx tokens',
  max_tokens: 'длина короткий лимит ответа длина ответа reply length',
  root: 'gguf путь каталог сканировать scan directory',
  'agent.policy':
    'режим чтения чтение папки доступ права разрешения полный доступ ask approve full access read folder',
  'agent.workspace': 'папка проекта каталог проект folder',
  'agent.tool': 'инструменты tools web поиск bash python',
  vram_target_mib: 'память лимит видеопамяти видеопамять gpu vram limit',
  reserve_mib: 'память запас видеопамяти vram',
  ram_limit_mib: 'память оперативная озу memory ram limit',
  gpu_id: 'видеокарта ускоритель cuda',
  mode: 'гибрид авто hybrid cpu auto',
  idle_seconds: 'простой выгрузка таймер unload timeout',
  'logging.level': 'журнал логи trace debug',
  'logging.size_mib': 'журнал логи диск объём logs size',
  'logging.files': 'журнал логи количество logs',
  'skills.roots': 'навыки скиллы skill.md',
}

export function searchSettings(t: T, query: string) {
  const words = query.toLowerCase().trim().split(/\s+/)
  const fields: { section: string; field: Field; key?: string }[] = [
    ...Object.values(sections)
      .flat()
      .map((key) => ({ ...setting(key), key })),
    { section: 'skills', field: 'skills.roots' },
    { section: 'skills', field: 'skills.enabled' },
    { section: 'logging', field: 'logging.level' },
    { section: 'logging', field: 'logging.size_mib' },
    { section: 'logging', field: 'logging.files' },
  ]
  return fields
    .map(({ section, field, key }) => {
      const label = info(t, field).label
      const index = [key, field, label, synonyms[field]].join(' ').toLowerCase()
      return { section, field, label, index }
    })
    .filter(({ index }) => words.every((word) => index.includes(word)))
}
