<p align="center"><img src="assets/logo.png" width="88" alt=""></p>

# vortaLLum

A Linux desktop app for chatting with local GGUF models, built with **Rust** and Tauri.

Настольное приложение на **Rust** и Tauri для чата с локальными моделями GGUF на Linux.

[English](#english) · [Русский](#russian) · [Download / Скачать](https://github.com/RainManVays/vortaLLum/releases/tag/v0.7.0-rc.6) · [MIT](LICENSE)

## Screenshots / Скриншоты

| Chat · Чат | Token statistics · Статистика токенов |
|:---:|:---:|
| [![Chat with a local model](assets/chat-ru.png)](assets/chat-ru.png) | [![Input tokens, cache and generation speed](assets/attachment-ru.png)](assets/attachment-ru.png) |
| **Model profiles · Профили моделей** | **Context window · Окно контекста** |
| [![Model selection and memory estimate](assets/models-ru.png)](assets/models-ru.png) | [![Context window and reply limit](assets/profiles-ru.png)](assets/profiles-ru.png) |
| **Review edits · Согласование правок** | **Prompt library · Библиотека промптов** |
| [![Review a proposed file edit](assets/edit-ru.png)](assets/edit-ru.png) | [![System prompt and saved prompts](assets/prompts-ru.png)](assets/prompts-ru.png) |

<a id="english"></a>
## English

Chat with a model on your computer, ask questions about text files, or let an agent work in a project folder. Use Ask for approval to review edits before saving them. Type `/` or `@` to choose a connected skill. Each model can have its own RAM limit, context window, generation settings, system prompt and tools. Expand the statistics under a reply to see input and cached tokens, time to first token and generation speed.

### Get started

1. [Install the DEB or run the AppImage](#install). Both packages contain the client. You also need a compatible [llama.cpp](https://github.com/ggml-org/llama.cpp) or [BigMoeOnEdge](https://github.com/Helldez/BigMoeOnEdge) server and at least one GGUF model.
2. On first launch, check your hardware, select the trusted `llama-server` or `bmoe-server` executable, then choose your models folder. Select a model and confirm the launch settings. CPU mode is a good starting point.
3. Send a message or attach a text file with **Ctrl+O**. For example, ask the model to list the decisions in a meeting transcript. For images, choose a vision model with a compatible GGUF projector. You can also attach selected video frames using FFmpeg.

Use **Models** to choose a model for the current chat. In **Settings**, choose global defaults or override individual fields for a model. Click the context counter to adjust the context window and reply limit.

Open **More → Model bench** to compare two models or settings on the same prompt. Each run can use skills and agent tools.

**Privacy and access.** Chats and attachments are stored locally in plain text. TRACE logs include conversation content. Review saved chat permissions in the composer. In new chats, Ask for approval is the default. In Full access, enabled commands run with your Linux account permissions, including access outside the project and to the network. The app asks about detected risks. Detection can miss risky commands. Use this mode only in trusted chats. Web tools send data to external sites.

<a id="russian"></a>
## Русский

Общайтесь с моделью на своём компьютере, задавайте вопросы по текстовым файлам или поручите агенту работу в папке проекта. В режиме Ask for approval можно проверить правки перед сохранением. Для выбора подключённого скилла введите `/` или `@`. Для каждой модели можно задать лимит RAM, окно контекста, параметры генерации, системный промпт и набор инструментов. Под ответом раскрывается статистика входных и кешированных токенов, времени до первого токена и скорости генерации.

### Первый запуск

1. [Установите DEB или запустите AppImage](#install). В оба пакета входит клиент. Отдельно понадобятся совместимый сервер [llama.cpp](https://github.com/ggml-org/llama.cpp) или [BigMoeOnEdge](https://github.com/Helldez/BigMoeOnEdge) и хотя бы одна модель GGUF.
2. В мастере настройки проверьте оборудование, укажите путь к доверенному исполняемому файлу `llama-server` или `bmoe-server` и папке с моделями. Выберите модель и подтвердите параметры запуска. Для начала подойдёт режим CPU.
3. Отправьте сообщение или прикрепите текстовый файл через **Ctrl+O**. Например, попросите модель выписать решения из протокола встречи. Для изображений выберите модель со зрением и совместимым проектором GGUF. С помощью FFmpeg можно прикрепить выбранные кадры видео.

В разделе **Модели** выберите модель для текущего чата. В **Настройках** задайте общие параметры или измените отдельные поля для конкретной модели. Чтобы изменить окно контекста и лимит ответа, нажмите на счётчик контекста.

Откройте **Ещё → Стенд моделей**, чтобы сравнить две модели или настройки на одном запросе. Для каждого варианта можно выбрать скиллы и инструменты агента.

**Данные и доступ.** История и вложения хранятся локально в открытом виде. В режиме TRACE в журнал попадает переписка. Проверяйте сохранённые разрешения в меню рядом с полем ввода. В новых чатах действует Ask for approval. В режиме Full access включённые команды получают права вашей учётной записи Linux, включая доступ к сети и файлам за пределами проекта. При обнаружении риска приложение запросит подтверждение. Проверка может пропустить опасную команду. Включайте этот режим только в доверенных чатах. Веб-инструменты передают данные внешним сайтам.

<a id="rc-070"></a>
<a id="install"></a>
## Installation / Установка

**[0.7.0-rc.6](https://github.com/RainManVays/vortaLLum/releases/tag/v0.7.0-rc.6) · Pre-release / Предварительная версия**

Linux x86-64 · glibc 2.39+ · GTK 3 · WebKitGTK 4.1 · Zenity

Download one package and its SHA-256 file to the same folder. Run the corresponding commands there. Both packages are unsigned.

Скачайте один пакет и его файл SHA-256 в одну папку. Выполните в ней команды для выбранного варианта. Оба пакета без цифровой подписи.

### [DEB](https://github.com/RainManVays/vortaLLum/releases/download/v0.7.0-rc.6/vortallum_0.7.0-rc.6_amd64.deb) · [SHA-256](https://github.com/RainManVays/vortaLLum/releases/download/v0.7.0-rc.6/vortallum_0.7.0-rc.6_amd64.deb.sha256)

```bash
sha256sum --check vortallum_0.7.0-rc.6_amd64.deb.sha256 && sudo apt install ./vortallum_0.7.0-rc.6_amd64.deb
vortallum
```

### [AppImage](https://github.com/RainManVays/vortaLLum/releases/download/v0.7.0-rc.6/vortaLLum-0.7.0-rc.6-x86_64.AppImage) · [SHA-256](https://github.com/RainManVays/vortaLLum/releases/download/v0.7.0-rc.6/vortaLLum-0.7.0-rc.6-x86_64.AppImage.sha256)

```bash
sha256sum --check vortaLLum-0.7.0-rc.6-x86_64.AppImage.sha256 &&
  chmod +x vortaLLum-0.7.0-rc.6-x86_64.AppImage &&
  ./vortaLLum-0.7.0-rc.6-x86_64.AppImage
```

Without FUSE, add `--appimage-extract-and-run` to the launch command.

Если FUSE недоступен, добавьте к команде запуска `--appimage-extract-and-run`.

Before upgrading, close the app and back up your profile. Both packages share the same data folder.

Перед обновлением закройте приложение и сохраните копию профиля. Оба пакета используют общую папку данных.

```text
${XDG_DATA_HOME:-$HOME/.local/share}/vortallum
```

<a id="build"></a>
## Build from source / Сборка из исходников

**Rust + Tauri** · **Svelte + TypeScript**

Linux · Rust toolchain · Node.js + npm · Python 3.11+ (build scripts / скрипты сборки) · C/C++ · pkg-config · GTK 3 + WebKitGTK 4.1 development files

```bash
./scripts/build.sh
./vortallum.sh
```
