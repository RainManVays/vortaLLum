import { invoke } from '@tauri-apps/api/core'
import type { Settings, Model, Profiles } from './contract'
import type { T } from './help'

export function api<R>(op: string, args: Record<string, unknown> = {}): Promise<R> {
  return invoke<R>('api', { op, args })
}
export function engineName(id: string, t: T) {
  return id === 'native' ? 'llama.cpp' : id === 'bigmoe' ? 'BigMoeOnEdge' : t('Демо', 'Demo')
}
export function modeName(id: string, t: T) {
  return id === 'cpu' ? 'CPU' : id === 'hybrid' ? t('Гибрид', 'Hybrid') : t('Авто', 'Auto')
}
export function memory(mib: number | null | undefined, t: T) {
  if (mib == null) return '—'
  return mib < 1024
    ? Math.round(mib) + ' ' + t('МиБ', 'MiB')
    : +(mib / 1024).toFixed(2) + ' ' + t('ГиБ', 'GiB')
}
export function modelName(model: Model | undefined, id: string) {
  const name = model?.name || id
  return name
    .replace(/^qwen(\d)/i, 'Qwen $1')
    .replace(/-(\d+(?:\.\d+)?)b(?=-|$)/i, ' $1B')
    .replace(/-instruct/i, ' Instruct')
    .replace(/-q(\d)$/i, ' Q$1')
}
export function projector(model: Model | undefined, config: Settings) {
  const files = model?.projectors
  return config.projector_file ? files?.find((p) => p.file === config.projector_file) : files?.[0]
}
export function setVisionOverride(
  profiles: Profiles, defaults: Settings, catalog: Model[], id: string,
  key: 'vision_mode' | 'projector_file', value: string,
) {
  // Presets such as Qwen3.6 and Qwen3.6 Think share the same GGUF.
  const path = catalog.find((m) => m.id === id)?.path
  const ids = key === 'vision_mode' && path ? catalog.filter((m) => m.path === path).map((m) => m.id) : [id]
  const next = { ...profiles.overrides }
  for (const preset of ids) {
    const layer = { ...next[preset] }
    if (value === (profiles.common[key] ?? defaults[key])) delete layer[key]
    else Object.assign(layer, { [key]: value })
    if (Object.keys(layer).length) next[preset] = layer
    else delete next[preset]
  }
  profiles.overrides = next
}
export const reloadKeys: (keyof Settings)[] = [
  'preset',
  'mode',
  'engine',
  'threads',
  'context',
  'vram_target_mib',
  'reserve_mib',
  'ram_limit_mib',
  'gpu_id',
  'gpu_layers',
  'ram_expert_mib',
  'gpu_expert_mib',
  'moe_stream',
  'models_root',
  'vision_mode',
  'projector_file',
]
export function profileChanged(a: Settings, b: Settings) {
  return reloadKeys.some((k) => a[k] !== b[k])
}

export function errorHint(message: string, t: T) {
  const hints: Record<string, string> = {
    skill_unavailable: t(
      'Скилл недоступен. Проверьте папку в настройках скиллов.',
      'Skill unavailable. Check the skills folder in Settings.',
    ),
    invalid_skill_text: t('Проверьте размер и кодировку SKILL.md.', 'Check SKILL.md size and encoding.'),
    skills_too_large: t(
      'Скиллы занимают более 128 КиБ. Отключите часть в настройках.',
      'Skills exceed 128 KiB. Disable some in Settings.',
    ),
    file_changed: t('Файл изменился. Откройте предпросмотр заново.', 'File changed. Preview it again.'),
    invalid_path: t('Выберите локальный файл с допустимым путём.', 'Choose a valid local path.'),
    invalid_format: t('Проверьте расширение файла.', 'Check the file extension.'),
    invalid_json: t('Проверьте содержимое JSON.', 'Check the JSON contents.'),
    invalid_history: t('Выберите JSON истории.', 'Choose a history JSON file.'),
    too_large: t('Файл превышает лимит размера.', 'File exceeds the size limit.'),
    unreadable: t('Не удалось прочитать файл.', 'Could not read the file.'),
    settings_conflict: t(
      'Настройки изменились в другом окне. Откройте приложение заново.',
      'Settings changed in another window. Reopen the app.',
    ),
    runtime_changed: t(
      'Сервер изменился. Откройте «Движок и память» в настройках и повторите настройку сервера.',
      'Server changed. Open Engine & memory in Settings to repeat server setup.',
    ),
    runtime_missing: t(
      'Проверьте установку движка или выберите другой профиль.',
      'Check the engine installation or switch profiles.',
    ),
    vision_unavailable: t('Сервер не подтвердил поддержку изображений. Проверьте проектор.', 'Server did not confirm vision. Check the projector.'),
    wrong_projector: t('Сервер загрузил другой проектор. Проверьте выбор в папке моделей.', 'The server loaded a different projector. Check the selection in Model folder.'),
    invalid_projector: t('Проверьте путь к проектору и повторите сканирование.', 'Check the projector path and scan again.'),
    projector_missing: t('Проектор отсутствует. Повторите сканирование папки моделей.', 'Projector missing. Rescan the model folder.'),
    image_limit: t('До 8 изображений за один ход.', 'Up to 8 images per turn.'),
    models_root: t('Проверьте путь к папке моделей.', 'Check the model folder path.'),
    missing_part: t('Проверьте комплект GGUF в разделе «Модели».', 'Check the GGUF set under Models.'),
    invalid_config: t('Проверьте параметры текущего профиля.', 'Check the current profile settings.'),
    port_busy: t(
      'Порт занят. Закройте конфликтующее приложение или выберите другой движок.',
      'Port in use. Close the conflicting application or choose another engine.',
    ),
    ram_limit_unavailable: t(
      'Лимит RAM недоступен. Проверьте пользовательскую сессию systemd и контроллер памяти cgroup v2. Для запуска без лимита очистите поле в настройках модели.',
      'RAM limit unavailable. Check your systemd user session and cgroup v2 memory controller. Clear the model RAM limit to run without it.',
    ),
    ram_limit_possible_oom: t(
      'Сервер остановлен. Возможно, исчерпан лимит RAM. Уменьшите контекст или кэш экспертов либо увеличьте лимит.',
      'Server killed, possibly due to the RAM limit. Reduce context or expert cache size, or raise the limit.',
    ),
    load_failed: t(
      'Ошибка загрузки. Проверьте файлы и профиль модели.',
      'Loading failed. Check the model files and profile.',
    ),
    out_of_memory: t(
      'Проверьте бюджет памяти, уменьшите контекст или выберите CPU.',
      'Check the memory budget, reduce the context or switch to CPU.',
    ),
    gpu_selection_required: t(
      'Выберите одну видеокарту в настройках движка.',
      'Select a GPU under Engine & memory.',
    ),
    gpu_unavailable: t(
      'Видеокарта недоступна. Выберите другую карту или режим CPU.',
      'GPU unavailable. Choose a different GPU or CPU mode.',
    ),
    gpu_telemetry_unavailable: t(
      'Не удалось получить данные GPU. Проверьте драйвер или выберите CPU.',
      'GPU readings unavailable. Check the driver or choose CPU mode.',
    ),
    vram_target_invalid: t(
      'Бюджет превышает объём памяти выбранной карты.',
      'The budget exceeds the selected GPU capacity.',
    ),
    vram_reserve_low: t('Свободной видеопамяти меньше резерва.', 'Available VRAM is below the reserve.'),
    ram_low: t(
      'Для полной загрузки может не хватить RAM. Проверьте лимит, контекст и режим загрузки экспертов.',
      'Full residency may exceed the RAM budget. Check the limit, context and expert streaming settings.',
    ),
    ram_telemetry_unavailable: t('Нет показаний RAM.', 'RAM readings unavailable.'),
    vram_low: t('Мало свободной видеопамяти.', 'Free VRAM is low.'),
    vram_reduced: t('Бюджет ограничен доступной видеопамятью.', 'Budget limited by free VRAM.'),
    server_exited: t(
      'Сервер остановился. Проверьте память и профиль.',
      'Server exited. Check memory and the profile.',
    ),
    vram_target_exceeded: t(
      'Расход VRAM превысил цель. Уменьшите число слоёв на GPU или контекст.',
      'VRAM is over target. Reduce GPU layers or context.',
    ),
    context_full: t(
      'Контекст заполнен. Уменьшите вложения, увеличьте окно или начните новый диалог.',
      'Context full. Reduce attachments, increase context or start a new chat.',
    ),
    busy: t('Дождитесь завершения активной задачи.', 'Wait for the active task to finish.'),
    round_limit: t(
      'Агент достиг лимита раундов. Проверьте последние вызовы инструментов. Для продолжения можно увеличить лимит в разделе «Права и инструменты».',
      'The agent reached its round limit. Check the latest tool calls. You can raise the limit in Permissions & tools.',
    ),
    reasoning_limit: t(
      'Модель израсходовала все токены ответа на рассуждения. Увеличьте лимит ответа (max_tokens) и повторите запрос.',
      'The model used all reply tokens for reasoning. Increase the reply limit (max_tokens) and retry.',
    ),
    empty_reply: t(
      'Модель вернула пустой ответ. Переформулируйте запрос или проверьте настройки модели.',
      'The model returned an empty reply. Rephrase your request or check the model settings.',
    ),
    worker_unavailable: t(
      'Операционная система не смогла создать рабочий поток. Освободите ресурсы и повторите попытку.',
      'The operating system could not create a worker thread. Free up system resources and retry.',
    ),
    streaming_declined: t(
      'BigMoeOnEdge отклонил подгрузку экспертов. Проверьте доступную память и выберите режим «Авто» или другую модель.',
      'BigMoeOnEdge declined expert streaming. Check available memory and select Auto or another model.',
    ),
    streaming_unconfirmed: t(
      'BigMoeOnEdge не подтвердил подгрузку экспертов. Проверьте версию сервера и режим в диагностике.',
      'BigMoeOnEdge did not confirm expert streaming. Check the server version and mode in Diagnostics.',
    ),
    malformed_stream: t(
      'Движок вернул некорректный ответ. Проверьте шаблон и модель.',
      'Malformed engine response. Check the model and template.',
    ),
    invalid_workspace: t('Укажите доступную папку проекта.', 'Choose an accessible project folder.'),
    unsupported_capability: t(
      'Проверьте возможности модели и движка.',
      'Check the model and engine capabilities.',
    ),
    stale_decision: t('Срок действия запроса истёк.', 'This request has expired.'),
    timeout: t(
      'Время ожидания истекло. Проверьте состояние движка.',
      'Request timed out. Check engine status.',
    ),
  }
  return hints[message.split(':')[0]] ?? ''
}
