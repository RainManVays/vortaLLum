import en from '../seed/help.en.json'
import ru from '../seed/help.ru.json'
import extra from './help-extra.json'

export type FontField = 'chat_font_size' | 'ui_font_size'
export type Field = keyof typeof en.entries | keyof typeof extra
export type T = (ru: string, en: string) => string
export function locale(language: string): T {
  const russian = (language === 'system' ? navigator.language : language).startsWith('ru')
  return (ru, en) => (russian ? ru : en)
}
export function info(t: T, field: Field) {
  const impacts: Record<string, string> = {
    live: t('Сразу', 'Immediately'),
    next: t('Со следующего запроса', 'On next request'),
    reload: t('При загрузке модели', 'On model load'),
    restart: t('При перезапуске движка', 'On engine restart'),
    rescan: t('После сканирования', 'After scan'),
    preview: t('После просмотра', 'After review'),
    engine: t('Зависит от движка', 'Engine-dependent'),
  }
  if (Object.hasOwn(extra, field)) {
    const item = extra[field as keyof typeof extra]
    const pair = (text: string[]) => t(text[0], text[1])
    return {
      label: pair(item.label),
      summary: pair(item.summary),
      effect: pair(item.effect),
      impact: item.impact,
      when: impacts[item.impact],
    }
  }
  const key = field as keyof typeof en.entries
  const value = t('ru', 'en') === 'ru' ? ru.entries[key] : en.entries[key]
  // Match the shipped runtime where it differs from the original seed configuration.
  switch (key) {
    case 'engine':
      return {
        ...value,
        when: impacts.restart,
        effect: t(
          'llama.cpp запускает локальный сервер модели. BigMoeOnEdge поддерживает подгрузку экспертов. Демо работает без весов.',
          'llama.cpp starts a local model server. BigMoeOnEdge supports expert streaming. Demo runs without weights.',
        ),
      }
    case 'agent.tool':
      return {
        ...value,
        when: impacts.next,
        effect: t(
          'Включите агента и проверьте доступность инструмента в чате. Выполнение зависит от прав чата и сохранённых разрешений.',
          'Enable Agent and check availability in the chat. Execution follows the chat mode and saved permissions.',
        ),
      }
    case 'agent.workspace':
      return {
        ...value,
        when: impacts.next,
        effect: t(
          'Смена папки возвращает режим «Спрашивать» и удаляет сохранённые разрешения. Команды в песочнице видят и скрытые файлы в выбранной папке.',
          'Changing folders resets the mode to Ask and removes saved permissions. Sandboxed commands can read hidden files in the selected folder.',
        ),
      }
    case 'agent.policy':
      return {
        ...value,
        when: impacts.next,
        effect: t(
          '«Спрашивать» учитывает сохранённые разрешения. «Чтение папки» разрешает чтение и поиск, «Автоправки» также разрешают запись. «Полный доступ» разрешает все включённые инструменты, включая команды и сетевые обращения. Режим можно изменить в поле ввода чата.',
          'Ask honors saved permissions. Read folder allows reads and searches. Auto-edit also permits edits. Full access allows all enabled tools, including commands and web requests. Change modes in the chat composer.',
        ),
      }
    case 'idle_seconds':
      return {
        ...value,
        when: t('После сохранения', 'On save'),
        effect: t(
          '900 секунд равны 15 минутам. Значение 0 отключает автоматическую выгрузку модели.',
          '900 seconds is 15 minutes. Zero disables automatic unload.',
        ),
      }
    case 'theme':
      return { ...value, when: impacts.live }
    case 'threads':
    case 'mode':
      return { ...value, when: impacts.reload }
    default:
      return { ...value, when: impacts[value.impact] }
  }
}
