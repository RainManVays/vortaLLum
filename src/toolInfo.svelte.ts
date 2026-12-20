import { api } from './backend'
import type { Settings, CustomTool, ToolDiagnostics, ToolSnapshot, ToolStatus } from './contract'
import type { T } from './help'

export type GrantScope = {
  kind: string
  path?: string
  runner?: string
  host?: string
}
export type Grant = { name: string; count: number; scopes?: GrantScope[] }
// Both the composer and the settings page can stay mounted after revocation.
export const grantChanges = $state({ revision: 0 })

// A response only applies to the inputs from which it was requested. In particular,
// a slow sandbox probe must not overwrite a newer workspace or profile selection.
export function monitorTools(inputs: () => { settings: Settings; tools_catalog: CustomTool[] } | null) {
  let pending = $state(false)
  let error = $state('')
  let report = $state.raw<ToolDiagnostics>()
  let refresh = $state(0)
  $effect(() => {
    void refresh
    // Track nested edits such as policy, agent and workspace. Capture the exact
    // values that initiated this probe even if the form changes while it runs.
    const args = $state.snapshot(inputs())
    report = undefined
    error = ''
    pending = !!args
    if (!args) return
    let cancelled = false
    const timer = setTimeout(async () => {
      try {
        const response = await api<ToolDiagnostics>('tool_diagnostics', args)
        if (!cancelled) report = response
      } catch (e) {
        if (!cancelled) error = String(e)
      } finally {
        if (!cancelled) pending = false
      }
    }, 75)
    return () => {
      clearTimeout(timer)
      cancelled = true
    }
  })
  return {
    get report() {
      return report
    },
    get pending() {
      return pending
    },
    get error() {
      return error
    },
    refresh() {
      refresh++
    },
  }
}

export function purpose(t: T, name: string) {
  const labels: Record<string, string> = {
    read_image: t('Просмотр изображения', 'View image'),
    read_file: t('Чтение файла', 'Read a file'),
    read_multiple_files: t('Чтение нескольких файлов', 'Read multiple files'),
    directory_tree: t('Дерево каталогов', 'Directory tree'),
    glob: t('Поиск файлов по шаблону', 'Match filenames'),
    search_content: t('Поиск по тексту', 'Search text'),
    write_file: t('Создание и перезапись файла', 'Write a file'),
    replace_in_file: t('Замена фрагмента', 'Replace text'),
    apply_changes: t('Серия правок в одном файле', 'Apply multiple edits to one file'),
    todowrite: t('Список задач', 'Task list'),
    ask_user_question: t('Вопрос пользователю', 'Ask a question'),
    run_bash: t('Команда Bash', 'Bash command'),
    run_python: t('Код Python', 'Python code'),
    fetch_url: t('Чтение страницы', 'Read web page'),
    web_search: t('Поиск DuckDuckGo', 'DuckDuckGo search'),
    download_file: t('Скачать новый файл', 'Download new file'),
  }
  return labels[name] ?? name
}

export function reasons(t: T, row: ToolSnapshot) {
  const labels: Record<string, string> = {
    agent_off: t('Агент выключен', 'Agent off'),
    not_selected: t('Выключен в профиле', 'Disabled in profile'),
    vision_unavailable: t('Выберите модель с проектором', 'Choose a model with a projector'),
    workspace_required: t('Выберите папку проекта', 'Choose a project folder'),
    invalid_workspace: t('Папка недоступна', 'Project folder unavailable'),
    sandbox_unavailable: t('Недоступна песочница Bubblewrap', 'Bubblewrap sandbox unavailable'),
    runner_unavailable: t('Нет интерпретатора', 'Interpreter unavailable'),
    network_unavailable: t('Недоступны утилиты curl или getent', 'curl or getent unavailable'),
    demo_unsupported: t('Недоступен в деморежиме', 'Unavailable in demo mode'),
  }
  return row.reasons.map((key) => labels[key] ?? key).join(' · ')
}

export function permission(t: T, row: ToolSnapshot) {
  return {
    allow_once: t('Ask · с учётом разрешений', 'Ask · saved permissions apply'),
    approve: 'Approve for me',
    full: t('Все в песочнице', 'Sandbox access'),
    host: t('Полный доступ с проверкой риска', 'Full access with risk review'),
    read: t('Чтение без запроса', 'Read without approval'),
    auto: t('Автоматически', 'Automatic'),
    answer: t('Запрос ответа', 'Asks for a reply'),
  }[row.permission]
}

export function parameters(t: T, row: ToolStatus) {
  const params = row.schema?.function.parameters
  if (!params) return '—'
  return (
    Object.keys(params.properties)
      .map((key) => key + (params.required?.includes(key) ? '' : '?'))
      .join(', ') || t('Без параметров', 'No parameters')
  )
}

export function access(t: T, row: ToolStatus) {
  const labels = [permission(t, row)]
  if (row.workspace) labels.push(t('Папка проекта', 'Project folder'))
  if (row.network) labels.push('HTTPS')
  if (row.runner) labels.push(row.runner === 'run_bash' ? 'Bash' : 'Python')
  return labels.join(' · ')
}

export function codeNotice(t: T, host = false) {
  if (host) return t(
    'Код запускается с правами вашей учётной записи. Доступны файлы компьютера и сеть. Лимит 30 с. Модель получает вывод программы.',
    'Code runs as your user with access to local files and the network. Timeout 30 s. The model receives the output.',
  )
  return t(
    'Запуск зависит от прав чата и сохранённых разрешений. Код может читать всю папку проекта в /work, включая скрытые файлы. Bubblewrap блокирует запись в проект и доступ к сети. Лимит 30 с. Модель получает вывод программы.',
    'Runs follow the chat mode and saved permissions. Code can read the entire project folder at /work, including hidden files. Bubblewrap blocks project writes and network access. Timeout 30 s. The model receives the output.',
  )
}

export function toolNotice(t: T, name: string, host = false) {
  if (name.startsWith('custom_') || ['run_bash', 'run_python'].includes(name)) return codeNotice(t, host)
  if (['fetch_url', 'download_file', 'web_search'].includes(name))
    return t(
      'Запросы зависят от прав чата и сохранённых разрешений. Поиск передаёт запрос на html.duckduckgo.com. Только HTTPS на порту 443, переходы по редиректам отключены. До 2 МиБ на ответ, до 64 КиБ текста для модели. Загрузка создаёт новый файл.',
      'Requests follow the chat mode and saved permissions. Search sends queries to html.duckduckgo.com. HTTPS on port 443 only, redirects blocked. Up to 2 MiB per response, 64 KiB of text returned to the model. Downloads create new files.',
    )
  if (name === 'todowrite')
    return t(
      'До 32 задач. Только одна задача может выполняться в данный момент.',
      'Up to 32 tasks. Only one task may be in progress.',
    )
  if (name === 'ask_user_question')
    return t(
      'До 8 вариантов. Вы можете ответить своим текстом или пропустить вопрос.',
      'Up to 8 options. You can enter a free-form reply or skip the question.',
    )
  if (['apply_changes', 'replace_in_file', 'write_file'].includes(name))
    return t(
      'Запись может пройти автоматически при наличии разрешения. Лимит файла для правок — 64 КиБ. Существующий файл агент должен целиком прочитать в текущем ходе.',
      'Authorized edits can run automatically. Files are limited to 64 KiB for editing. The agent must read the entire existing file in this turn first.',
    )
  const paths = t(
    'Пути отсчитываются от папки проекта. Скрытые пути и символические ссылки исключены.',
    'Paths are relative to the project folder. Hidden paths and symlinks are excluded.',
  )
  if (name === 'read_image') return paths + t(' До 8 МиБ. Изображение передаётся модели в текущем ходе.', ' Up to 8 MiB. The image is sent to the model for this turn.')
  if (name === 'read_file')
    return (
      paths +
      t(
        ' UTF-8 до 8 МиБ. Файлы больше 64 КиБ читаются по 8 КиБ. offset задаёт смещение в байтах. start_line и end_line задают строки с 1 включительно.',
        ' UTF-8 up to 8 MiB. Files over 64 KiB are read in 8 KiB chunks. Use offset in bytes or start_line and end_line for a 1-based inclusive line range.',
      )
    )
  if (name === 'read_multiple_files')
    return (
      paths +
      t(
        ' До 16 файлов UTF-8 по 8 МиБ. Для файлов больше 64 КиБ возвращается первый фрагмент до 8 КиБ. Общий лимит ответа — 64 КиБ.',
        ' Up to 16 UTF-8 files of up to 8 MiB each. Files over 64 KiB return the first 8 KiB at most. The total response is limited to 64 KiB.',
      )
    )
  return paths
}

export function fileResultLabel(t: T, name: string, status: string, result?: string) {
  if (!result) return
  if (status === 'ok' || status === 'imported') {
    const marker = '[File excerpt:'
    if (name === 'read_file' && result.startsWith(marker)) return t('Фрагмент', 'Excerpt')
    if (name === 'read_multiple_files' && result.includes(marker)) {
      try {
        const files = JSON.parse(result)
        if (Object.values(files).some((text) => typeof text === 'string' && text.startsWith(marker)))
          return t('Есть фрагменты', 'Includes excerpts')
      } catch {
        // Historical results may be plain text.
      }
    }
  }
  if (status !== 'error' && status !== 'imported') return
  if (
    ![
      'read_file',
      'read_image',
      'read_multiple_files',
      'directory_tree',
      'glob',
      'search_content',
      'write_file',
      'replace_in_file',
      'apply_changes',
      'download_file',
    ].includes(name)
  )
    return
  const code = /^Error:\s+(\w+)/.exec(result)?.[1]
  if (!code) return
  const reasons: Record<string, string> = {
    file_not_found: t('Файл не найден', 'File not found'),
    unsupported_file: t('Формат файла не поддерживается', 'Unsupported file'),
    file_too_large: t('Файл больше 8 МиБ', 'File exceeds 8 MiB'),
    invalid_offset: t('Неверное смещение', 'Invalid byte offset'),
    invalid_line_range: t('Неверный диапазон строк', 'Invalid line range'),
    expected_single_text_file_up_to_64_KiB: t(
      'Нужен текстовый файл до 64 КиБ',
      'Text file up to 64 KiB required',
    ),
    result_too_large: t('Результат больше 64 КиБ', 'Result exceeds 64 KiB'),
    read_file_required_before_edit: t('Сначала прочитайте файл', 'Read file before editing'),
    full_read_required_before_edit: t('Требуется полное чтение', 'Full read required'),
    permission_denied: t('Нет доступа', 'Permission denied'),
    workspace_changed: t('Папка проекта перемещена. Выберите её заново.', 'Project folder moved. Select it again.'),
    file_changed: t('Файл изменился. Откройте предпросмотр заново.', 'File changed. Preview it again.'),
  }
  if (Object.hasOwn(reasons, code)) return reasons[code]
}

export function visible(value: unknown) {
  const raw = typeof value === 'object' && value ? JSON.stringify(value) : String(value ?? '')
  return raw.replace(
    /[\u0000-\u0008\u000b-\u001f\u007f-\u009f\u061c\u200b-\u200f\u202a-\u202e\u2066-\u2069\ufeff]/g,
    (c) => '\\u' + c.charCodeAt(0).toString(16).padStart(4, '0'),
  )
}

export function statusLabel(t: T, status: string) {
  const values: Record<string, string> = {
    pending: t('Нужно разрешение', 'Permission required'),
    executing: t('Выполнение', 'Running'),
    ok: t('Готово', 'Done'),
    imported: t('Из истории', 'From history'),
    skipped: t('Пропущено', 'Skipped'),
    denied: t('Отклонено', 'Denied'),
    error: t('Ошибка выполнения', 'Execution failed'),
    cancelled: t('Отменено', 'Cancelled'),
    interrupted: t('Прервано', 'Interrupted'),
    question: t('Ожидает ответа', 'Awaiting reply'),
  }
  return values[status] ?? t('Исход неизвестен', 'Unknown result')
}
