<p align="center"><img src="assets/logo.png" width="104" alt="vortaLLum"></p>

# vortaLLum

[English](#english) · [Русский](#russian) · [MIT](LICENSE)

<a id="english"></a>
## English

**vortaLLum is a lightweight desktop client in development for local GGUF models.** The goal is to select a model, control how much GPU memory it uses, and review the actions it takes on your computer from one window.

This repository contains the initial settings, bilingual help, theme tokens and simulated protocol events. The desktop app and engine adapters are planned. There is no runnable desktop release yet.

### Planned workflow

1. **Choose a model.** Scan a folder, group split GGUF files and check projectors and templates. Use native [llama.cpp](https://github.com/ggml-org/llama.cpp) or [BigMoeOnEdge](https://github.com/Helldez/BigMoeOnEdge).
2. **Choose where it runs.** Compare CPU, hybrid and automatic placement. See the requested GPU budget, estimated allocation and measured process memory separately. An expert cache is one part of total VRAM use.
3. **Work in a project folder.** Stream replies, inspect proposed changes, approve a tool call, stop a task and reopen local history.
4. **Understand each control.** Hover over a setting or focus it with the keyboard to see what it changes, its units and when it takes effect.

The first target is Linux x86-64. The design uses Tauri 2, Rust, Svelte, TypeScript and SQLite. A single managed engine serves the active chat. The proposed comparison mode runs the same request on two profiles in sequence so they can share one GPU.

### Development milestones

- [x] Define starter defaults, English and Russian help, theme tokens and protocol examples.
- [ ] Connect a Tauri window to the simulated chat and approval flow.
- [ ] Add local history, tool permissions and recovery after interruption.
- [ ] Integrate both inference engines and validate memory use on real workloads.
- [ ] Package a Linux release and document measured results.

### Contributing

Issues and contributions are welcome in English and Russian. Keep both help catalogs in sync. Use synthetic examples in tests and keep credentials, chat history and local model files private. The offline checks below use Python 3.10+ and the standard library. They exercise the starter data without loading a model.

```bash
python3 -B -m unittest discover -s tests -v
```

<a id="russian"></a>
## Русский

**vortaLLum — лёгкое настольное приложение для работы с локальными моделями GGUF.** Цель проекта — дать пользователю возможность из одного окна выбирать модель, управлять расходом видеопамяти и проверять действия агента на компьютере.

Сейчас в репозитории есть начальные настройки, двуязычная справка, параметры оформления и искусственные примеры событий. Приложение и адаптеры движков предстоит разработать. Готового выпуска для установки пока нет.

### Как будет устроена работа

1. **Выберите модель.** Клиент найдёт веса в выбранной папке, объединит части GGUF и проверит проекторы и шаблоны. Запуск через [llama.cpp](https://github.com/ggml-org/llama.cpp) или [BigMoeOnEdge](https://github.com/Helldez/BigMoeOnEdge).
2. **Настройте размещение.** Выберите CPU, гибрид или автоматический режим. В окне будут видны заданная цель, прогноз и фактический расход VRAM. Кэш экспертов занимает лишь часть видеопамяти процесса.
3. **Работайте с проектом.** Читайте ответ по мере генерации, просматривайте правки до записи, подтверждайте действия и останавливайте задачи. История сохраняется локально.
4. **Изучайте настройки на месте.** Наведение или фокус с клавиатуры покажет назначение поля, единицы измерения и момент применения.

Первая целевая платформа — Linux x86-64. В основе проекта Tauri 2, Rust, Svelte, TypeScript и SQLite. Один процесс движка обслуживает активный чат. Для сравнения двух профилей на одной видеокарте предлагается выполнять один и тот же запрос по очереди.

### Этапы разработки

- [x] Подготовить начальные настройки, английскую и русскую справку, оформление и примеры протокола.
- [ ] Подключить окно Tauri к имитации чата и подтверждения действий.
- [ ] Реализовать историю, контроль доступа и восстановление после прерывания.
- [ ] Подключить оба движка и проверить память под реальной нагрузкой.
- [ ] Собрать выпуск для Linux и опубликовать результаты измерений.

### Участие

Можно писать и предлагать изменения на русском и английском языках. Обновляйте обе версии справки вместе. Используйте искусственные данные для тестов. Ключи, история чатов и локальные модели должны оставаться у пользователя. Проверки начальных данных требуют Python 3.10+ со стандартной библиотекой и работают без загрузки модели.

```bash
python3 -B -m unittest discover -s tests -v
```

## Repository guide · Состав репозитория

| Path · Путь | Purpose · Назначение |
|---|---|
| [seed/defaults.json](seed/defaults.json) | Initial settings · Начальные настройки |
| [seed/help.en.json](seed/help.en.json) · [seed/help.ru.json](seed/help.ru.json) | Field descriptions and effects · Назначение и последствия изменения полей |
| [seed/theme.css](seed/theme.css) | Light and dark themes · Светлая и тёмная темы |
| [fixtures](fixtures) | Engine responses, SSE fragments and UI events · Ответы движков, фрагменты SSE и события интерфейса |
| [tests](tests) | Offline checks · Автономные проверки |

[MIT License](LICENSE) © 2026 RainManVays
