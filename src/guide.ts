import type { Settings } from './contract'
import type { T } from './help'

// This is the same offline text that readers can open in the offline guide.
// Each paragraph is independent so small contexts can use the best matching ones.
export function manual(t: T) {
  const chapters: { id: string; title: string; topic?: string; text: string; keywords: string }[] = []
  function add(id: string, title: string, keywords: string, ru: string, en: string, topic?: string) {
    chapters.push({ id, title, topic, text: t(ru, en), keywords })
  }
  add(
    'setup',
    t('Первый запуск', 'First launch'),
    'старт запуск установка сервер setup server start',
    'При первом запуске пройдите четыре шага. Проверьте оборудование, затем сервер и режим, укажите папку GGUF и выберите модель с параметрами. На каждом шаге нажмите «Проверить», затем «Далее». После последней проверки нажмите «Запустить vortaLLum». Для начала подойдут небольшая модель и CPU. Откройте «Модели», выберите пресет и нажмите «Выбрать и загрузить» или отправьте первый вопрос в чат. После первого запуска доступен режим Демо. Для команды «Спросить модель» нужна загруженная модель. Руководство доступно в настройках.',
    'First launch has four steps. Check hardware, then the server and placement, choose the GGUF folder and configure the model. Press Check and Next on each step. After the last check press Launch vortaLLum. Try a small model on CPU. Open Models, choose a preset and click Choose and load or send the first chat message. Demo is available after setup. Ask model requires a loaded model. The offline guide is in Settings.',
    t('Как начать работу', 'Getting started'),
  )
  add(
    'setup',
    t('Первый запуск', 'First launch'),
    'bmoe-server llama-server server сборка версия путь setup',
    'Укажите абсолютный путь к доверенному локальному файлу llama-server или bmoe-server. «Проверить» запускает его для определения версии и устройств. Выберите поддерживаемый режим CPU, Авто или Гибрид. Доступность GPU зависит от сборки и оборудования. Если файл сервера изменился, завершите активную задачу и откройте «Настройки» → «Движок и память» → «Повторить настройку сервера».',
    'Enter an absolute path to a trusted local llama-server or bmoe-server executable. Check runs it to inspect version and devices. Choose a supported mode from CPU, Auto and Hybrid. GPU availability depends on the build and hardware. If the server file changes, finish the active task and use Settings → Engine & memory → Repeat server setup.',
    t('Проверка сервера', 'Server check'),
  )
  add(
    'model',
    t('Папка моделей', 'Model folder'),
    'gguf сканир каталог пропал scan missing directory',
    'В настройках укажите абсолютный путь к локальным весам или перетащите папку. Нажмите Enter в поле пути или «Сканировать». Сверьте имена файлов в списке. Для составной модели нужны все части GGUF. Проверьте путь и доступ к файлам. Модели показывают размер, контекст, число частей и сообщения об ошибках.',
    'Enter an absolute path to local weights in Settings or drop a folder. Press Enter in the path field or click Scan, then check the file names. A split model needs all GGUF parts. Check file paths and permissions. Models shows size, context, part count and problems.',
  )
  add(
    'models',
    t('Модели', 'Models'),
    'пресет поиск выбор загрузить просмотреть enter chat select load preview',
    'В разделе «Модели» введите часть названия. Стрелками выберите строку и нажмите Enter для просмотра. Сверьте модель чата и открытую карточку над кнопками. «Выбрать для чата» и Ctrl+S сохраняют изменения профилей и назначают модель этому диалогу. «Выбрать и загрузить» дополнительно запускает загрузку. «Выгрузить» относится к модели, указанной на кнопке.',
    'In Models, type part of a name. Use the arrow keys to highlight a row and press Enter to preview it. Compare the preview and the current chat model above the buttons. Use for chat and Ctrl+S save the profile changes and assign that model to this chat. Choose and load also starts loading. Unload applies to the model named on its button.',
    t('Выбор модели для чата', 'Choosing a model for chat'),
  )
  add(
    'models',
    t('Модели', 'Models'),
    'профил конфиг приоритет сброс рекоменд общая индивидуальн наслед preset override settings config reset',
    'Приоритет источников от высшего к низшему — «Своё значение», «Из настроек модели», «По умолчанию», заводское значение. Откройте «Профиль модели» и выберите модель. Правки действуют во всех чатах с ней. «Сбросить» возвращает значение одного поля. Перед командой «Сбросить весь профиль» проверьте список полей. До сохранения можно нажать «Вернуть профиль».',
    'Values come from Custom, Model recommendation, Defaults and factory settings in that order. Choose Model profile and a model to edit all its chats. Reset restores one field. Review the fields before resetting an entire profile. Use Restore profile to undo this before saving.',
    t('Модели и профили', 'Models and profiles'),
  )
  add(
    'models',
    t('Модели', 'Models'),
    'сохранить отменить отложить применения изменения apply cancel save deferred',
    'Откройте настройки через Ctrl+,. Внизу формы нажмите «Изменения» для просмотра списка и перехода к полям. Если есть ошибка, нажмите «Исправить» для перехода к полю или Ctrl+S. Кнопка «Сохранить» и Ctrl+S применяют правки со всех вкладок. При выходе можно остаться, сохранить или отбросить изменения. Смена движка, размещения или контекста требует перезагрузки модели. Во время генерации выберите «Применить после ответа». При сбое откройте «Вернуть черновик». Логотип возвращает в чат.',
    'Press Ctrl+, for settings. Choose Changes at the bottom to review and jump to edits. If there is an error, choose Fix or press Ctrl+S to jump to the field. Save or Ctrl+S applies edits across tabs. When leaving, stay, save or discard changes. Engine, placement or context changes require a reload. During generation use Apply after reply. If it fails choose Restore draft. Click the logo to return to chat.',
    t('Применение настроек', 'Applying settings'),
  )
  const context = t('Контекст и ответ', 'Context & reply')
  add(
    'chat',
    context,
    'контекст окно токен длина резерв ответа ctx context max_tokens token budget',
    'Окно — 512–262144 токенов в пределах контекста обучения выбранной модели. Кнопки 4K–128K задают кратные 1024. Лимит ответа — от 1 до размера окна минус 1. Для окна 8192 и ответа 1024 остаётся 7168 для истории, промптов, запроса и инструментов. Увеличение окна требует больше памяти. При переполнении сократите ввод, число инструментов или резерв ответа.',
    'Window size is 512–262144 tokens within the model training limit. Buttons 4K–128K use multiples of 1024. Maximum reply is 1 to window size minus 1. With 8192 and a 1024 reply, 7168 tokens remain for history, prompts, input and tools. Larger windows need more memory. On overflow shorten input, use fewer tools or reduce the reply reserve.',
    t('Сколько текста поместится', 'How much text fits'),
  )
  add(
    'chat',
    context,
    'temperature top_p top_k min_p температура кандидаты случайность sampling',
    'Температура 0–2, ниже — устойчивее. Для точных ответов попробуйте 0,2. Top P 0–1 отбирает по суммарной вероятности, Top K 0–2147483647 ограничивает число кандидатов, Min P 0–1 отсекает слабые варианты относительно лидера. Пустое необязательное значение оставляет выбор движку. Ноль передаётся явно. Откройте «Дополнительные параметры генерации» для Top P, Top K и Min P. Изменения действуют со следующего запроса.',
    'Temperature is 0–2. Lower is steadier. Try 0.2 for precise answers. Top P 0–1 filters by cumulative probability, Top K 0–2147483647 caps candidates, Min P 0–1 filters relative to the most likely token. A blank optional value leaves the choice to the engine. Zero is passed explicitly. Open Advanced generation settings for Top P, Top K and Min P. Changes apply on the next request.',
    t('Как сделать ответы стабильнее', 'Making replies more consistent'),
  )
  add(
    'chat',
    context,
    'seed thinking reasoning repeat_penalty presence_penalty повтор штраф размышл',
    'Штраф повторов 0,001–100. Значение 1 нейтрально. Слишком высокий штраф искажает код. Штраф за присутствие от −2 до 2 влияет на повторное использование токенов. Seed — целое от −1 до 4294967295. Для сравнения попробуйте 42. Режим размышлений зависит от модели и шаблона и может занять часть лимита ответа.',
    'Repeat penalty is 0.001–100, neutral at 1. Excessive penalties can damage code. Presence penalty from −2 to 2 affects token reuse. Seed is an integer from −1 to 4294967295. Try 42 for comparisons. Reasoning depends on model and template and may consume part of the reply budget.',
    t('Что делать с повторами', 'Managing repetition'),
  )
  add(
    'prompts',
    t('Инструкции и промпты', 'Instructions & prompts'),
    'системная инструкция библиотека prompt system library',
    'Задайте системную инструкцию профиля, например «Отвечай кратко». Введите имя и нажмите «Добавить в библиотеку». Запись появится в чате после сохранения настроек. В разделе «Изменить промпт» можно переименовать и отредактировать запись. «Вставить в профиль» копирует текст в поле профиля. «Записать из профиля» заменяет текст в библиотеке после подтверждения. В чате «Вставить промпт» добавляет текст в черновик. Учитывайте длину инструкций при расчёте контекста.',
    'Enter a profile system instruction such as “Keep replies concise”. Name it, choose Add to library and save settings to use it in chat. Choose Edit prompt to rename the entry and edit its text. Insert into profile copies text to the profile field. Copy from profile replaces the entry after confirmation. Insert prompt adds text to the chat draft. Include instruction length in your context budget.',
  )
  const memory = t('Движок и память', 'Engine & memory')
  add(
    'memory',
    memory,
    'RAM лимит сервер память бюджет NVMe SSD systemd cgroup limit server streaming',
    'Лимит RAM сервера задаётся в МиБ по умолчанию или для выбранной модели. Например, 6144 МиБ дают 6 ГиБ. После перезагрузки модели Linux ограничивает память сервера и его дочерних процессов через systemd и cgroup v2, swap сервера отключён. Внизу видны расход группы и лимит, в диагностике отдельно указан RSS процесса. Для чтения экспертов из GGUF на SSD в BigMoeOnEdge выберите «Поток экспертов» или доверьте выбор режиму «Авто». Оставьте место для контекста и общих весов. Слишком низкий лимит может остановить сервер. Очистите поле для снятия лимита.',
    'Set the server RAM limit in MiB by default or for one model. For example, 6144 MiB gives 6 GiB. Reloading applies a Linux systemd cgroup v2 limit to the server and its children with swap disabled. The status bar shows group usage and limit. Diagnostics also shows process RSS. In BigMoeOnEdge select Stream experts to read experts from GGUF on SSD, or use Auto for planner placement. Leave room for context and shared weights. A low limit may stop the server. Clear the field to remove the limit.',
    t('Как ограничить RAM сервера', 'Limiting server RAM'),
  )
  add(
    'memory',
    memory,
    'движок llama cpu gpu hybrid авто режим режимы простой idle unload server engine',
    'Выберите llama.cpp или BigMoeOnEdge. CPU использует оперативную память. Гибрид распределяет модель между CPU и GPU. Авто позволяет движку выбрать размещение, расход может превысить гибридную цель. Таймер простоя общий, 0–86400 с, по умолчанию 900. Значение 0 отключает автоматическую выгрузку.',
    'Choose llama.cpp or BigMoeOnEdge. CPU uses system memory. Hybrid shares placement between CPU and GPU. Auto lets the engine choose placement and may exceed the hybrid target. The shared idle timer is 0–86400 seconds, default 900. Zero disables automatic unload.',
    t('Как выбрать движок и режим загрузки', 'Choosing an engine and placement'),
  )
  add(
    'memory',
    memory,
    'потоки процессор ядра threads cpu logical smt hyperthread',
    'Потоки CPU в режиме «Авто» соответствуют доступным приложению логическим процессорам. Например, у 8 ядер с SMT их может быть 16. Введите от 1 до доступного числа потоков. Чтобы оставить ресурсы другим программам, попробуйте меньше потоков и сравните скорость после загрузки модели.',
    'Auto CPU threads uses the logical processors available to the app. For example, 8 cores with SMT may give 16. Enter from 1 to the available thread count. To leave resources for other applications, try fewer threads and compare speed after reloading.',
    t('Сколько потоков CPU использовать', 'Choosing CPU threads'),
  )
  add(
    'memory',
    memory,
    'память видеокарта ускоритель цель резерв VRAM GPU CUDA memory reserve target budget',
    'Для гибрида выберите доступную карту CUDA с выделенной памятью. Цель VRAM в МиБ — от 1 до ёмкости карты. Резерв от 0 до цели минус 1 МиБ. Бюджет равен меньшему из цели и свободной памяти за вычетом резерва. При цели 10240 и резерве 384 останется до 9856 МиБ. Сверьте оценку с пиком в диагностике. При нехватке уменьшите окно, число GPU-слоёв или кэш.',
    'For Hybrid select an available CUDA card with dedicated memory. VRAM target is 1 MiB up to card capacity. Reserve is 0 to target minus 1 MiB. Budget is the lower of target and free memory less reserve. Target 10240 and reserve 384 give at most 9856 MiB. Compare estimates with measured peak in Diagnostics. Reduce window, GPU layers or cache if memory runs low.',
    t('Как выбрать видеокарту и задать цель VRAM', 'Choosing a GPU and VRAM target'),
  )
  add(
    'memory',
    memory,
    'BigMoeOnEdge moe cache эксперты экспертов кэш слои layers streaming RAM overlap',
    'BigMoeOnEdge в гибриде принимает 0–1000 слоёв на GPU, пустое поле означает 1. В «Авто» число слоёв и поток экспертов определяет планировщик. Кэш экспертов в RAM — 0–131072 МиБ. В гибриде кэш GPU ограничен целью за вычетом резерва. Кэш на GPU отключает Overlap I/O. Проверьте фактический режим после загрузки.',
    'BigMoeOnEdge Hybrid accepts 0–1000 GPU layers. Blank means 1. In Auto the planner chooses layers and expert streaming. RAM expert cache is 0–131072 MiB. Hybrid GPU cache is limited to target less reserve. GPU caching disables Overlap I/O. Check actual mode after loading.',
    t('Как настроить кэш экспертов', 'Configuring expert caches'),
  )
  add(
    'metrics',
    t('Диагностика', 'Diagnostics'),
    'BigMoeOnEdge SSE streaming_declined streaming_unconfirmed эксперты чтение cache_hit_pct read_mib подгрузка',
    'Подгрузка экспертов означает чтение весов по мере необходимости. SSE передаёт части ответа в чат при любом режиме загрузки. В диагностике показаны фактический режим и доступные данные плана «Авто». Раскройте статистику ответа для объёма чтения и доли попаданий в кэш экспертов по каждому вызову. Кэш токенов входа учитывается отдельно.',
    'Expert streaming loads weights on demand. SSE delivers reply chunks regardless of the loading mode. Diagnostics shows the actual mode and available Auto plan details. Expand reply statistics to see read volumes and expert cache hits per call. Cached input tokens are tracked separately.',
    t('Как проверить подгрузку экспертов', 'Checking expert streaming'),
  )
  const agent = t('Права и инструменты', 'Permissions & tools')
  add(
    'agent',
    agent,
    'round_limit round limit rounds лимит раундов агент',
    'Лимит раундов в разделе «Права и инструменты» задаёт число обращений к модели за один запрос, включая итоговый ответ. Допустимо от 1 до 128, по умолчанию 24. Выберите общие настройки или профиль модели. На стенде в режиме Agent лимит задаётся отдельно для A и B.',
    'Round limit in Permissions & tools sets the number of model calls per request, including the final reply. Choose 1 to 128, default 24, globally or per model. The bench uses separate limits for A and B in Agent mode.',
    t('Сколько раундов разрешить', 'Setting a round limit'),
  )
  add(
    'agent',
    agent,
    'Ask Approve Full access Always allow разрешения права агент доступ отозвать подтверждение permissions tools',
    'Права агента действуют в одном чате. Ask for approval запрашивает разрешение с учётом сохранённых решений. Approve for me автоматически читает проект и применяет точечные правки. Простые ls и cat файла могут выполняться через встроенное чтение. В Full access включённые Bash, Python и свои команды работают с правами пользователя, включая личные файлы и сеть. Перед распознанным опасным действием приложение запросит разовое подтверждение. Проверка может пропустить риск. Новые чаты и смена папки возвращают Ask.',
    'Agent permissions apply to one chat. Ask for approval honors saved grants. Approve for me reads and edits project files automatically. Simple ls and cat commands can use built-in readers. In Full access, enabled Bash, Python and custom commands run as your user with access to personal files and the network. Detected risks require one-time approval. Detection can miss dangerous commands. New chats and folder changes reset to Ask.',
    t('Как выбрать режим доступа', 'Choosing permissions'),
  )
  add(
    'agent',
    agent,
    'Always allow Ask разрешить всегда один раз отозвать права permissions revoke',
    '«Разрешить всё в песочнице» разрешает правки, изолированные команды и веб-инструменты. Доступ к компьютеру включается отдельно в меню прав. Режим сохраняется после перезапуска. Для отдельного инструмента есть своя кнопка. Чтение и поиск охватывают папку, правки привязаны к файлу, сетевые вызовы — к точным параметрам запроса. Для Bash можно разрешить все команды в песочнице этого чата. Для Python и пользовательских инструментов должны совпасть код и интерпретатор. Для отзыва откройте список сохранённых разрешений в меню прав или «Настройки» → «Права и инструменты». Чтобы вернуть все запросы, выберите «Спрашивать» и отзовите сохранённые разрешения.',
    '“Allow all in sandbox” enables edits, sandboxed commands and web tools. Enable host access separately from the permissions menu. This persists across restarts. A separate button saves permission for just the named tool. Reads and searches cover the folder, edits apply to the same file, and web calls require identical parameters. You can allow all sandboxed Bash commands in this chat. Python and custom tools require identical code and interpreter. Revoke permissions from the permissions menu or Settings → Permissions & tools. To restore all prompts, select Ask and revoke saved permissions.',
    t('Как проверить сохранённые разрешения', 'Reviewing saved permissions'),
  )
  add(
    'agent',
    agent,
    'доступ инструмент вызов недоступ агент tool agent permission workspace папка проект',
    'Включите «Агент» в чате и нужные инструменты в профиле. Откройте «Инструменты» над полем ввода. Список объясняет доступность при следующем запросе. Раскройте строку под отправленным сообщением, чтобы увидеть переданные инструменты и вызовы. Модель сама решает, вызывать ли инструмент. Без папки в стандартном профиле доступны план todowrite и вопрос ask_user_question.',
    'Enable Agent in chat and select tools in the profile. Tools above the editor explains availability for the next request. Expand the row below a sent message to see tools supplied and calls. The model decides whether to call them. Without a project folder the default profile offers todowrite and ask_user_question.',
    t('Почему инструмент недоступен', 'Checking tool availability'),
  )
  add(
    'agent',
    agent,
    'read_file read_multiple_files glob search_content directory_tree write_file replace_in_file apply_changes запись чтение файлы поиск фрагмент строки edit excerpt offset start_line end_line',
    'Укажите рабочую папку. Режим Approve for me разрешает чтение и поиск по всей папке. Скрытые пути и ссылки исключены. read_file читает UTF-8 до 8 МиБ. Файлы больше 64 КиБ выдаются фрагментами до 8 КиБ. Для продолжения передайте next_offset как offset в байтах. Можно выбрать строки через start_line и end_line, нумерация с 1, обе границы включены. read_multiple_files принимает до 16 путей. Лимит результата — 64 КиБ. Для правок доступны файлы до 64 КиБ после полного чтения в текущем ходе. Проверяйте изменения перед выдачей разрешения. Подключённая папка реальна и в демо.',
    'Choose a project folder. Approve for me allows reading and searching the entire folder. Hidden paths and symlinks are excluded. read_file accepts UTF-8 files up to 8 MiB. Files over 64 KiB return excerpts up to 8 KiB. Pass next_offset as the byte offset to continue. Use start_line and end_line for a 1-based inclusive line range. read_multiple_files accepts up to 16 paths. The result limit is 64 KiB. Editing requires a full read in the current turn and a file up to 64 KiB. Review the diff before granting permission. Selected folders are real even in Demo.',
    t('Какие файлы видит агент', 'Files the agent can access'),
  )
  add(
    'agent',
    agent,
    'процессор CPU /proc/cpuinfo песочница команда код ядра bash python custom_ nproc sandbox bubblewrap run_bash run_python',
    'Чтобы узнать модель CPU, включите run_bash, выберите папку и попросите агента проверить /proc/cpuinfo. Для числа доступных потоков подходит nproc. Команда lscpu требует недоступный в песочнице /sys. Проверьте bwrap, prlimit и интерпретатор. «Добавить инструмент» создаёт фиксированную программу Bash или Python 3 с именем custom_… и описанием до 512 байт, код до 16 КиБ. Включите инструмент отдельно. В песочнице видна вся папка /work, включая скрытые файлы. Сеть и запись в проект отключены. Full access даёт командам доступ к файлам и сети с правами пользователя. Лимит 30 с. Вывод получит модель.',
    'To identify the CPU, enable run_bash, choose a folder and ask the agent to check /proc/cpuinfo. Use nproc for the available thread count. The sandbox lacks /sys, which lscpu needs. Check bwrap, prlimit and the interpreter. Add tool creates a fixed Bash or Python 3 program named custom_… with a description up to 512 bytes and source up to 16 KiB. Enable separately. In the sandbox the whole project including hidden files is readable at /work. Network and project writes are disabled. Full access runs commands as your user with filesystem and network access. Timeout 30 s. The model receives output.',
    t('Как запускать команды', 'Running commands'),
  )
  add(
    'agent',
    agent,
    'сеть интернет поиск скачивание web_search fetch_url download_file network duckduckgo',
    'Сетевые функции включаются отдельно. Перед каждым разрешением проверьте адрес и содержимое. Поиск передаёт запрос html.duckduckgo.com. Доступны публичные HTTPS-адреса на порту 443 без перенаправлений. До 2 МиБ на ответ и до 64 КиБ текста для модели. Загрузка создаёт новый файл в проекте.',
    'Enable network tools separately. Review address and data before each approval. Search sends queries to html.duckduckgo.com. Only public HTTPS endpoints on port 443 without redirects are allowed. Responses are limited to 2 MiB and text returned to the model to 64 KiB. Downloads create new project files.',
    t('Как разрешить сетевые запросы', 'Enabling web requests'),
  )
  add(
    'skills',
    t('Скиллы', 'Skills'),
    'skill.md скилл навык подключить инструкция',
    'Выберите доверенную папку с SKILL.md или подпапками, до 32 папок. Обновите список, проверьте источники и отметьте файлы по одному или по результатам поиска. В поле ввода наберите / или @ и часть названия либо описания. Выберите строку мышью, стрелками и Enter или Tab. Esc закрывает список. Например, @russian-text. В текущий запрос попадут только упомянутые скиллы. Без упоминаний действуют все подключённые скиллы. Лимит на запрос — 128 КиБ. Удаление папки из поиска сохраняет файлы на диске.',
    'Choose trusted folders containing SKILL.md or subfolders, up to 32 roots. Refresh the list, review sources and enable files individually or as filtered matches. In chat type / or @ followed by part of a name or description. Select with a click, or use arrows and Enter or Tab. Esc closes the list. For example, @russian-text. Only mentioned skills apply to this request. With no mentions, all enabled skills apply. Combined limit 128 KiB per request. Removing a folder from search preserves files on disk.',
  )
  add(
    'logging',
    t('Журналы', 'Logs'),
    'журнал лог логирование история диагностика ротация log logging debug trace warn error info',
    'По умолчанию выбран уровень INFO. ERROR, WARN, INFO и DEBUG записывают технические события. TRACE требует подтверждения и может сохранять личные данные, запросы, ответы, рассуждения, вызовы и результаты. Проверьте журнал перед передачей. TRACE может записывать и вопросы к модели из справки. Для временной диагностики можно отключить запись через 15 минут. Ротация файлов — 1–128 МиБ, по умолчанию 5. Хранить от 1 до 30 файлов, включая текущий, по умолчанию 3. Старейший файл удаляется при превышении лимита.',
    'The default level is INFO. ERROR, WARN, INFO and DEBUG record technical events. TRACE requires consent and may record personal data, requests, replies, reasoning, calls and results. Review logs before sharing. TRACE may also capture questions from Ask model. A 15-minute time limit is available. Rotation size is 1–128 MiB, default 5. Keep 1–30 files including the current file, default 3. The oldest is removed above the limit.',
  )
  add(
    'view',
    t('Язык и оформление', 'Language & appearance'),
    'тема цвет язык локализация шрифт размер font theme language locale size',
    'Выберите системный язык, русский или English. Тема — системная, светлая или тёмная. Шрифт чата от 12 до 26 px, по умолчанию 15. Шрифт интерфейса от 12 до 20 px, по умолчанию 14. Предпросмотр действует сразу. «Вернуть тему и шрифты» восстанавливает сохранённое оформление. Язык ответа можно указать в промпте.',
    'Choose system language, Russian or English and a system, light or dark theme. Chat font is 12–26 px, default 15. Interface font is 12–20 px, default 14. Changes preview immediately. Restore theme and fonts restores the saved appearance. Specify the reply language in a prompt.',
  )
  add(
    'metrics',
    t('Диагностика', 'Diagnostics'),
    'оборудование диагностика RAM CPU GPU PID порт нагрузка скорость hardware performance telemetry',
    'Нажмите «Обновить показатели» и проверьте время замера. Сверьте число ядер и логических процессоров, свободную RAM, доступные GPU и их память. Оценка до загрузки приблизительна. У готового сервера проверьте версию, PID, порт, загруженный контекст и пик VRAM. Прочерк означает отсутствие измерения. При ошибке загрузки проверьте файлы модели и уменьшите расход памяти.',
    'Choose Refresh readings and check the timestamp. Check cores and logical processors, free RAM, visible GPUs and memory. Preload estimates are approximate. On a ready server check version, PID, port, loaded context and peak VRAM. A dash means no reading. If loading fails check model files and reduce memory usage.',
    t('Как проверить нагрузку', 'Checking resource usage'),
  )
  add(
    'metrics',
    t('Диагностика', 'Diagnostics'),
    'скорость время токены ток/с TTFT cache prefill token speed latency',
    'Нижняя строка показывает использование окна последнего вызова. С 75 % цифры жёлтые, с 90 % красные. Раскройте статистику ответа для времени до первого токена и скоростей обработки и генерации. Вход включает кэш. Старые ходы вне окна остаются в истории.',
    'The bottom bar shows window usage for the last call. Numbers turn yellow at 75% and red at 90%. Expand response statistics for time to first token and processing and generation rates. Input includes cache. Older omitted turns stay in history.',
    t('Статистика ответа', 'Response statistics'),
  )
  add(
    'about',
    t('О приложении', 'About'),
    'версия лицензия обновления сборка commit license changelog version',
    'Проверьте версию, дату сборки UTC и коммит Git. Кнопка копирует эти сведения. Пометка dirty означает локальные изменения во время сборки. LICENSE и CHANGELOG.md открываются локально.',
    'Check version, UTC build time and Git commit. Copy details copies these values. The dirty suffix denotes local changes during the build. LICENSE and CHANGELOG.md open locally.',
  )
  add(
    'files',
    t('Чат, вложения и история', 'Chat, files and history'),
    'вложения изображение документ прикрепить импорт экспорт история клавиши attachment image history import export vision mmproj проектор видео кадры video frames read_image',
    'Enter отправляет текст, Shift+Enter добавляет строку. Ctrl+N создаёт чат, Ctrl+K открывает поиск. Esc сначала очищает строку поиска. Меню у названия позволяет закрепить, архивировать и удалить диалог. Для вложений используйте Ctrl+O или перетаскивание и подтвердите выбор из папки. До 16 файлов и 16 МиБ суммарно, тексты UTF-8 до 1 МиБ суммарно. Подходящий проектор загружается вместе с моделью. Файл можно выбрать в «Папке моделей». В меню «⋯» у заголовка диалога можно отключить и включить зрение для всех чатов с этой моделью. Смена режима перезагрузит активную модель. При включённом зрении доступны до 8 изображений по 8 МиБ или кадры видео по отметкам в секундах. Для чтения из проекта включите read_image. Через «Импорт и экспорт» доступны JSON vortaLLum и экспорт Markdown.',
    'Enter sends text and Shift+Enter adds a line. Ctrl+N starts a chat and Ctrl+K searches history. Escape clears the search first. Use the menu by the title to pin, archive or delete a chat. Attach with Ctrl+O or drop files and confirm folder selections. Up to 16 files, 16 MiB total and 1 MiB total UTF-8 text. A compatible projector loads with the model. Select the file in Model folder. Toggle vision for all chats with this model from the ⋯ menu by the title. This reloads the active model. Attach up to 8 images of 8 MiB each or select video frames by time in seconds. Enable read_image to view project images. Import and export supports vortaLLum JSON and Markdown export.',
  )
  return chapters
}

export function selectGuide(t: T, section: string, question: string, draft: Settings, limit: number) {
  const chapters = manual(t)
  const words = (value: string) =>
    (value.toLowerCase().match(/[\p{L}\p{N}_]+/gu) ?? []).filter((word) => word.length > 2)
  const terms = new Set(words(question))
  const ranked = chapters
    .map((chapter) => {
      const candidates = words(chapter.keywords + ' ' + chapter.title + ' ' + (chapter.topic ?? ''))
      let score = chapter.id === section ? 4 : 0
      for (const term of terms) {
        const prefix = term.slice(0, 5)
        if (candidates.includes(term)) score += 10
        else if (candidates.some((word) => word.startsWith(prefix))) score += 7
        else if (term.length >= 4 && chapter.text.toLowerCase().includes(prefix)) score++
      }
      return { ...chapter, score }
    })
    .sort((a, b) => b.score - a.score)
  const heading = chapters.find((item) => item.id === section)?.title ?? section
  let text =
    t(
      'vortaLLum. Объясни настройку, предложи значение и укажи, где его изменить. Опирайся на руководство. Открыт раздел ',
      'vortaLLum. Explain the setting, suggest a value and say where to edit it. Use this guide. Current section ',
    ) +
    heading +
    '.'
  // Do not include prompt text, local paths, command sources, or chat history.
  if (limit >= 900)
    text +=
      ' ' +
      t('В черновике', 'Draft') +
      ' · ' +
      [
        draft.engine,
        draft.mode,
        'CPU ' + draft.threads,
        'context ' + draft.context,
        'max_tokens ' + draft.max_tokens,
        'temperature ' + draft.temperature,
        'agent ' + draft.agent,
        'round_limit ' + draft.round_limit,
        'policy ' + draft.policy,
        'tools ' + draft.tools.length,
        ...(draft.ram_limit_mib ? ['RAM limit ' + draft.ram_limit_mib + ' MiB'] : []),
        'VRAM ' + draft.vram_target_mib + ' MiB',
        'reserve ' + draft.reserve_mib + ' MiB',
      ].join(', ') +
      '.'
  for (const chapter of ranked) {
    const next = '\n\n' + (chapter.topic ?? chapter.title) + '\n' + chapter.text
    if (text.length + next.length <= limit) text += next
    else if (chapter === ranked[0]) {
      const part = next.slice(0, Math.max(0, limit - text.length - 1))
      text +=
        part.slice(
          0,
          part.lastIndexOf('.') > part.length / 2 ? part.lastIndexOf('.') + 1 : part.lastIndexOf(' '),
        ) + '…'
    }
  }
  return text
}
