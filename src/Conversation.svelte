<script lang="ts">
  import Transfer from './Transfer.svelte'
  import { tick, untrack } from 'svelte'
  import Transcript from './Transcript.svelte'
  import { lastPosition, type draftWriter } from './session.svelte'
  import {
    Plus,
    Search,
    MessageSquare,
    FolderOpen,
    Pencil,
    ArrowUp,
    Square,
    ArrowDown,
    LoaderCircle,
    FileText,
    FilePenLine,
    ShieldCheck,
    Lightbulb,
    Code,
    RotateCw,
    CornerDownLeft,
    MessageCircle,
    BookOpen,
    ListChecks,
    ArrowUpRight,
    Box,
  } from 'lucide-svelte'
  import type { Chat, Settings, Profiles, Attachment } from './contract'
  import type { T } from './help'
  import { api, engineName, modelName } from './backend'
  import { indexCalls, type Run, type Stored } from './run'
  import logo from '../src-tauri/icons/icon.png'
  import Tool from './Tool.svelte'
  import ToolSnapshot from './ToolSnapshot.svelte'
  import ToolAvailability from './ToolAvailability.svelte'
  import { monitorTools } from './toolInfo.svelte'
  import TokenStats from './TokenStats.svelte'
  import Answer from './Answer.svelte'
  import Help from './Help.svelte'
  import Attachments from './Attachments.svelte'
  import AttachmentList from './AttachmentList.svelte'

  let {
    t,
    visible,
    chat,
    drafts,
    chats,
    side,
    query = $bindable(),
    open,
    save,
    send,
    stop,
    stopping,
    busy,
    run,
    runName,
    decide,
    answer,
    profiles,
    prompts,
    model,
    report,
    history,
    settings,
    models,
  }: {
    t: T
    visible: boolean
    chat: Chat
    drafts: ReturnType<typeof draftWriter>
    chats: Chat[]
    side: boolean
    query: string
    open: (id?: string, initialDraft?: string, search?: string) => Promise<void>
    save: (s: Settings) => Promise<void>
    send: (text: string) => Promise<void>
    stop: () => void
    stopping: boolean
    busy: boolean
    run?: Run
    runName: string
    answer: (call: string, value: string | null) => void
    profiles?: Profiles
    prompts: Profiles['prompts']
    decide: (call: string, allow: boolean) => void
    model: string
    report: (e: unknown) => void
    history: () => void
    settings: (key: string) => void
    models: () => void
  } = $props()
  let feed: HTMLDivElement
  let editor: HTMLTextAreaElement
  let rename: HTMLDialogElement
  let attaching = $state(false)
  let files = $derived(chat.attachments ?? [])
  let hasImages = $derived(files.some((f) => f.mime.startsWith('image/')))
  let blocked = $derived(busy || attaching || hasImages)
  let title = $state('')
  let stick = $state(untrack(() => !lastPosition(chat.id)))
  let current = $derived(chat.settings)
  let demo = $derived(current.engine === 'demo')
  let active = $derived(run?.chat === chat.id ? run : undefined)
  let messages = $derived((chat.messages ?? []) as Stored[])
  let workspace = $derived(current.workspace)
  let availability: ToolAvailability
  const diagnostics = monitorTools(() =>
    current.agent ? { settings: current, tools_catalog: profiles?.tools_catalog ?? [] } : null,
  )
  let localTools = $derived(
    diagnostics.report?.tools.filter((tool) => tool.available).map((tool) => tool.name) ?? [],
  )
  let calls = $derived(indexCalls(messages))
  let starter = $derived(
    current.agent
      ? (
          [
            [ListChecks, t('Составить план', 'Make a plan'), t('Составь план', 'Make a plan'), 'todowrite'],
            [
              MessageCircle,
              t('Уточнить задачу', 'Clarify the task'),
              t('Задай вопрос', 'Ask a question'),
              'ask_user_question',
            ],
            [
              FileText,
              t('Прочитать файл', 'Read a file'),
              t('Прочитай пример.txt', 'Read пример.txt'),
              'read_file',
            ],
            [
              FilePenLine,
              t('Предложить правку', 'Propose an edit'),
              t('Замени 42 на 43 в пример.txt', 'Replace 42 with 43 in пример.txt'),
              'replace_in_file',
            ],
          ] as const
        ).filter((item) => localTools.includes(item[3]))
      : ([
          [
            Lightbulb,
            t('Объяснить тему', 'Explain a topic'),
            t(
              'Объясни простыми словами, как работает локальная языковая модель.',
              'Explain how a local language model works in simple terms.',
            ),
          ],
          [
            Code,
            t('Написать код', 'Write code'),
            t(
              'Напиши функцию Python для поиска дубликатов в списке. Покажи тесты.',
              'Write a Python function that finds duplicates in a list. Include tests.',
            ),
          ],
          [
            MessageCircle,
            t('Задать вопрос', 'Ask a question'),
            t('Чем отличаются RAM и VRAM?', 'How do RAM and VRAM differ?'),
          ],
        ] as const),
  )
  let newChat = $derived(t('Новый диалог', 'New chat'))
  let isEmpty = $derived(!messages.length && !active)
  let projectLabel = $derived(
    workspace?.split('/').filter(Boolean).at(-1) || t('Папка проекта', 'Project folder'),
  )
  const localTime = $derived(
    new Intl.DateTimeFormat(t('ru', 'en'), { hour: '2-digit', minute: '2-digit', hour12: false }),
  )
  const localDate = $derived(new Intl.DateTimeFormat(t('ru', 'en'), { day: 'numeric', month: 'short' }))
  const date = (n: number) => localDate.format(n * 1000)
  function bottom() {
    stick = true
    if (feed) feed.scrollTop = feed.scrollHeight
  }
  $effect(() => {
    void messages.length
    void active?.seq
    if (stick)
      tick().then(() => {
        if (stick && feed?.isConnected) bottom()
      })
  })
  function input(text: string) {
    chat.draft = text
    drafts.input(chat.id, text)
  }
  async function pick() {
    const owner = chat
    try {
      const path = await api<string | null>('pick_folder')
      if (path && chat === owner && editor?.isConnected && !busy)
        await save({ ...current, workspace: path, policy: 'ask_each' })
    } catch (e) {
      report(e)
    }
  }
  function prompt(text: string) {
    input(text)
    editor.focus()
  }
  function attached(id: string, next: Attachment[]) {
    if (chat.id !== id) return
    chat.attachments = next
    editor?.focus()
  }
  async function removeAttachment(attachment_id: string) {
    if (busy || attaching) return
    const id = chat.id
    attaching = true
    try {
      attached(id, await api<Attachment[]>('remove_attachment', { id, attachment_id }))
    } catch (e) {
      report(e)
    } finally {
      attaching = false
    }
  }
  async function submit() {
    if (!chat.draft.trim() || blocked) return
    const id = chat.id
    await drafts.wait(id)
    if (id !== chat.id || blocked || !editor?.isConnected) return
    stick = true
    await send(chat.draft)
    editor?.focus()
  }
  function key(e: KeyboardEvent) {
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault()
      if (!e.repeat) submit()
    }
  }
  async function renameChat() {
    if (!title.trim()) return
    try {
      const owner = chat
      const next = title.trim()
      await api('edit_chat', { id: owner.id, patch: { title: next } })
      if (chat !== owner || !rename?.isConnected) return
      chat.title = next
      rename.close()
      history()
    } catch (e) {
      report(e)
    }
  }
</script>

<div class="chat" class:parked={!visible} inert={!visible}>
  {#if side}
    <aside>
      <button class="primary new" onclick={() => open()} title={newChat + ' · Ctrl+N'}
        ><Plus />{newChat}</button
      >
      <label class="search"
        ><Search /><input
          id="history-search"
          type="search"
          placeholder={t('Поиск по истории', 'Search history')}
          bind:value={query}
        />{#if !query}<kbd>Ctrl K</kbd>{/if}</label
      >
      <div class="eyebrow">{query ? t('Результаты', 'Results') : t('Недавние', 'Recent')}</div>
      <div class="history">
        {#each chats as item (item.id)}
          <button
            class:selected={item.id === chat.id}
            title={item.title}
            onclick={() => open(item.id, '', query)}
          >
            {#if item.id === run?.chat}<LoaderCircle class="spin" />{:else}<MessageSquare />{/if}
            <span class="grow ellipsis">{item.title || newChat}</span><small>{date(item.updated_at)}</small>
          </button>
        {:else}
          <p class="sub">{t('Ничего не найдено', 'No results')}</p>
        {/each}
      </div>
      <Transfer
        {t}
        {chat}
        busy={busy || attaching}
        refresh={() => {
          query = ''
          history()
        }}
        {open}
      />
      <button class="project" disabled={busy} title={workspace || projectLabel} onclick={pick}>
        <FolderOpen /><span class="ellipsis">{projectLabel}</span><ArrowUpRight />
      </button>
    </aside>
  {/if}
  <section class="grow">
    <div class="lead">
      <h2 class="ellipsis">{chat.title || newChat}</h2>
      <button
        class="icon"
        title={t('Переименовать', 'Rename')}
        aria-label={t('Переименовать', 'Rename')}
        onclick={() => {
          title = chat.title
          rename.showModal()
        }}><Pencil /></button
      >
      <span class="grow"></span>
      {#if !side}
        <button class="plain" onclick={() => open()} title="Ctrl+N"><Plus />{newChat}</button>
      {/if}
      <button class="plain" onclick={() => settings('prompts')}><BookOpen />{t('Промпты', 'Prompts')}</button>
    </div>
    <div class="feed" bind:this={feed}>
      {#if isEmpty}
        <div class="welcome">
          <img src={logo} alt="" />
          <h1>
            {current.agent
              ? t('Что сделать в проекте?', 'What should we work on?')
              : t('Чем могу помочь?', 'How can I help?')}
          </h1>
          <button class="plain" onclick={models}
            ><Box /><span class="ellipsis">{demo ? t('Демонстрационный режим', 'Demo mode') : model}</span
            ><ArrowUpRight /></button
          >
          <div class="suggestions">
            {#each starter as [Icon, label, text]}
              <button onclick={() => prompt(text)} title={text}><Icon />{label}</button>
            {/each}
          </div>
        </div>
      {:else}
        <div class="thread">
          <Transcript id={chat.id} {messages} bind:stick>
            {#snippet children(msg)}
              {@const at = msg.created_at == null ? undefined : new Date(msg.created_at * 1000)}
              {#if msg.role === 'user'}
                <article class="user">
                  <div>
                    {msg.content}{#if msg.attachments?.length}<AttachmentList
                        {t}
                        files={msg.attachments}
                      />{/if}{#if msg.run_status && ['failed', 'interrupted', 'cancelled'].includes(msg.run_status)}
                      <small class="outcome"
                        >{msg.run_status === 'failed'
                          ? t('Ошибка', 'Failed')
                          : msg.run_status === 'cancelled'
                            ? t('Остановлено', 'Cancelled')
                            : t('Прервано', 'Interrupted')}</small
                      >
                    {/if}
                  </div>
                  {#if at}<time title={at.toLocaleString(t('ru', 'en'))} datetime={at.toISOString()}
                      >{localTime.format(at)}</time
                    >{/if}
                  <button
                    class="icon"
                    title={t('В черновик', 'Reuse prompt')}
                    aria-label={t('В черновик', 'Reuse prompt')}
                    onclick={() => prompt(msg.content)}><RotateCw /></button
                  >
                </article>
                {#if msg.run_id && active?.id === msg.run_id && active.tool_diagnostics}
                  <ToolSnapshot {t} report={active.tool_diagnostics} calls={active.calls} live />
                {:else if msg.tool_diagnostics}
                  <ToolSnapshot
                    {t}
                    report={msg.tool_diagnostics}
                    calls={calls.byRun.get(msg.run_id ?? '') ?? []}
                  />
                {/if}
              {:else if msg.role === 'tool'}
                {#if !active || msg.run_id !== active.id}<Tool {t} {...calls.details(msg)} />{/if}
              {:else if msg.role === 'assistant' && msg.content}
                <article>
                  <div class="author">
                    <img src={logo} alt="" />vortaLLum
                    {#if msg.profile?.preset}<span class="sub ellipsis" title={msg.profile.preset}
                        >{modelName(undefined, msg.profile.preset)} · {engineName(msg.profile.engine, t)} · {msg
                          .profile.context}</span
                      >{/if}
                    {#if at}<time title={at.toLocaleString(t('ru', 'en'))} datetime={at.toISOString()}
                        >{localTime.format(at)}</time
                      >{/if}
                    {#if msg.partial}<span class="sub">{t('Неполный ответ', 'Partial answer')}</span>{/if}
                  </div>
                  <Answer {t} text={msg.content} />
                </article>
              {/if}
              {#if msg.usage && (!active || msg.run_id !== active.id)}
                <TokenStats {t} usage={msg.usage} />
              {/if}
            {/snippet}
          </Transcript>
          {#if active}
            <article>
              <div class="author">
                <img src={logo} alt="" />vortaLLum
                <span class="sub">{demo ? t('Демо', 'Demo') : active.model}</span>
              </div>
              {#if active.reasoning}<details>
                  <summary>{t('Размышления', 'Thinking')}</summary>
                  <p>{active.reasoning}</p>
                </details>{/if}
              {#each active.calls.filter((c) => c.status !== 'question') as call (call.call_id)}
                <Tool
                  {t}
                  workspace={call.workspace ?? workspace}
                  runner={call.runner}
                  code={call.code}
                  decision={call.decision}
                  name={call.name}
                  args={call.arguments}
                  diff={call.diff}
                  status={call.status}
                  result={call.text}
                  decide={(allow) => decide(call.call_id, allow)}
                />
              {/each}
              {#if active.question}
                {@const q = active.question}
                <form
                  class="panel question"
                  onsubmit={(e) => {
                    e.preventDefault()
                    if (q.text.trim()) answer(q.call_id, q.text.trim())
                  }}
                >
                  <strong>{q.question}</strong>
                  <div class="row">
                    {#each q.options as option}<button
                        type="button"
                        disabled={q.sending}
                        aria-pressed={q.text === option}
                        onclick={() => (q.text = option)}>{option}</button
                      >{/each}
                  </div>
                  <textarea
                    rows="2"
                    aria-label={t('Ваш ответ', 'Your answer')}
                    bind:value={q.text}
                    disabled={q.sending}
                    placeholder={t(
                      'Напишите ответ или выберите вариант',
                      'Type your answer or choose an option',
                    )}
                  ></textarea>
                  <div class="row">
                    <button class="primary" disabled={!q.text.trim() || q.sending}
                      >{t('Ответить', 'Answer')}</button
                    >
                    <button type="button" disabled={q.sending} onclick={() => answer(q.call_id, null)}
                      >{t('Пропустить', 'Skip')}</button
                    >
                  </div>
                </form>
              {/if}
              {#if active.text}<Answer {t} text={active.text} streaming />{/if}
              {#if active.usage}<TokenStats {t} usage={active.usage} live />{/if}
              {#if active.phase !== 'approval' && !active.question}<div class="row sub progress">
                  <LoaderCircle class="spin" />{runName}
                </div>{/if}
            </article>
          {/if}
        </div>
      {/if}
    </div>
    <div class="composer-wrap">
      {#if !stick && !isEmpty}<button class="latest" onclick={bottom}
          ><ArrowDown />{t('К концу', 'Latest')}</button
        >{/if}
      {#if current.agent}
        <div class="scope row">
          <button class="plain" disabled={busy} onclick={pick} title={workspace || projectLabel}
            ><FolderOpen />
            <span class="ellipsis"
              >{demo && !workspace
                ? t('Виртуальный пример.txt', 'Virtual пример.txt')
                : workspace || t('Выбрать папку для файлов', 'Choose folder for file tools')}</span
            >
          </button>
          <button
            class="plain"
            aria-label={t('Инструменты', 'Tools')}
            aria-haspopup="dialog"
            title={t('Проверить доступность инструментов', 'Check tool availability')}
            onclick={() => availability.show()}
            ><ShieldCheck />{t('Инструменты', 'Tools')} · {diagnostics.report
              ? localTools.length + ' / ' + diagnostics.report.tools.length
              : diagnostics.error
                ? '!'
                : '…'} · {current.policy === 'read'
              ? t('Чтение в папке', 'Read in folder')
              : t('Спрашивать каждый раз', 'Ask every time')}</button
          >
        </div>
      {:else if demo}
        <p class="sub">
          {t(
            'Демо повторит ваш текст. Для проверки доступа к файлу выберите «Агент».',
            'Demo echoes your text. Select Agent to try a file operation.',
          )}
        </p>
      {/if}
      <div class="composer">
        {#if files.length}
          <AttachmentList {t} {files} remove={removeAttachment} busy={busy || attaching} />
          {#if hasImages}
            <p class="vision error" role="status">
              {t(
                'Картинки сохранены в черновике. Поддержка Vision пока недоступна. Уберите изображения перед отправкой.',
                'Images are saved in the draft. Vision is currently unavailable. Remove images before sending.',
              )}
            </p>
          {:else if !chat.draft.trim()}
            <p class="sub">{t('Добавьте сообщение к вложениям.', 'Add a message for these attachments.')}</p>
          {/if}
        {/if}
        <textarea
          bind:this={editor}
          aria-label={t('Сообщение', 'Message')}
          rows="2"
          placeholder={current.agent
            ? t('Опишите задачу…', 'Describe a task…')
            : t('Введите сообщение…', 'Type a message…')}
          value={chat.draft}
          oninput={(e) => input(e.currentTarget.value)}
          onkeydown={key}
        ></textarea>
        <div class="row toolbar">
          <Attachments {t} busy={busy || !visible} {files} id={chat.id} bind:attaching {attached} />
          <div class="segment" role="group" aria-label={t('Режим', 'Mode')}>
            <button
              disabled={busy}
              aria-pressed={!current.agent}
              onclick={() => save({ ...current, agent: false })}><MessageCircle />{t('Чат', 'Chat')}</button
            >
            <button
              disabled={busy}
              aria-pressed={current.agent}
              onclick={() => save({ ...current, agent: true })}><ShieldCheck />{t('Агент', 'Agent')}</button
            >
          </div>
          <Help {t} field="agent.tool" />
          {#if prompts.length}
            <select
              class="insert"
              aria-label={t('Вставить промпт', 'Insert prompt')}
              onchange={(e) => {
                const item = prompts.find((p) => p.id === e.currentTarget.value)
                if (item) prompt([chat.draft, item.text].filter(Boolean).join('\n'))
                e.currentTarget.value = ''
              }}
            >
              <option value="">{t('Вставить промпт', 'Insert prompt')}</option>
              {#each prompts as item}<option value={item.id}>{item.name}</option>{/each}
            </select>
          {/if}
          <span class="grow"></span>
          {#if active}
            <button class="danger" disabled={stopping} onclick={stop} title="Esc"
              ><Square />{t('Остановить', 'Stop')}</button
            >
          {:else}
            <span class="keys sub">Shift + <CornerDownLeft /> {t('новая строка', 'new line')}</span>
            <button
              class="primary send"
              disabled={blocked || !chat.draft.trim()}
              onclick={submit}
              title="Enter"
            >
              {t('Отправить', 'Send')}<ArrowUp />
            </button>
          {/if}
        </div>
      </div>
    </div>
  </section>
</div>

<ToolAvailability {t} {diagnostics} {current} bind:this={availability} manage={() => settings('agent')} />

<dialog bind:this={rename}>
  <form
    onsubmit={(e) => {
      e.preventDefault()
      renameChat()
    }}
  >
    <h2>{t('Название диалога', 'Conversation title')}</h2>
    <input required maxlength="200" bind:value={title} aria-label={t('Название', 'Title')} />
    <footer>
      <button type="button" onclick={() => rename.close()}>{t('Отмена', 'Cancel')}</button>
      <button class="primary" type="submit">{t('Сохранить', 'Save')}</button>
    </footer>
  </form>
</dialog>

<style>
  .insert {
    width: auto;
    max-width: 22%;
    font-size: 0.8571rem;
  }
  .question {
    display: grid;
    gap: 12px;
    margin: 12px 0;
    padding: 16px;
    overflow-wrap: anywhere;
  }
  .question .row {
    flex-wrap: wrap;
  }
  .question button {
    max-width: 100%;
    white-space: normal;
    height: auto;
  }
  .question textarea {
    width: 100%;
    min-height: 64px;
  }
  .chat.parked {
    position: absolute;
    inset: 0;
    visibility: hidden;
    pointer-events: none;
  }
  .chat,
  section,
  aside {
    height: 100%;
    display: flex;
    min-height: 0;
  }
  section,
  aside {
    flex-direction: column;
  }
  aside {
    width: var(--sidebar);
    background: var(--surface-1);
    border-right: 1px solid var(--border-1);
    padding: 16px;
    gap: 12px;
  }
  .new {
    min-height: 36px;
    font-size: 1rem;
  }
  .eyebrow {
    margin: 10px 0 0 4px;
  }
  .history {
    flex: 1;
    overflow: auto;
    margin: 0 -5px;
  }
  .history button,
  .project {
    padding: 10px 9px;
    width: 100%;
    justify-content: flex-start;
    text-align: left;
    border-color: transparent;
    background: transparent;
    color: var(--text-3);
    font-size: 0.9286rem;
    font-weight: 470;
    gap: 9px;
  }
  .history button.selected,
  .history button.selected:hover {
    background: var(--accent-bg);
    color: var(--accent-text);
    border-color: transparent;
    font-weight: 570;
  }
  .history small {
    font-size: 0.7857rem;
    white-space: nowrap;
    font-weight: 420;
  }
  .project {
    background: var(--surface-2);
    border-color: var(--border-1);
  }
  .project :global(svg:last-child) {
    margin-left: auto;
  }
  section {
    min-width: 0;
    background: var(--surface-3);
  }
  .lead {
    gap: 4px;
    padding-block: 6px;
    min-height: 48px;
  }
  .lead button {
    min-width: min-content;
    font-size: 0.9286rem;
  }
  .lead .icon :global(svg) {
    width: 14px;
    height: 14px;
  }
  .feed {
    flex: 1;
    min-height: 0;
    overflow: auto;
    scrollbar-gutter: stable;
    overflow-anchor: none;
  }
  .thread,
  .composer-wrap {
    margin-inline: clamp(14px, 1.8vw, 36px);
    min-width: 0;
  }
  .thread {
    padding-top: 18px;
  }
  .welcome {
    min-height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    padding: 20px;
    gap: 4px;
    text-align: center;
  }
  .welcome img {
    width: 64px;
    height: 64px;
    border-radius: 17px;
    margin-bottom: 12px;
  }
  .welcome h1 {
    font-size: clamp(1.643rem, 2.4vw, 2.143rem);
    letter-spacing: -0.9px;
    margin: 0;
  }
  .welcome .plain {
    max-width: 95%;
    font-weight: 420;
    font-size: 0.9286rem;
  }
  .welcome .plain :global(svg) {
    width: 15px;
  }
  .suggestions {
    display: flex;
    justify-content: center;
    flex-wrap: wrap;
    gap: 10px;
    margin-top: 22px;
  }
  .suggestions button {
    font-size: 0.9286rem;
    min-height: 38px;
    border-radius: 8px;
    background: var(--surface-4);
    font-weight: 480;
    padding: 8px 13px;
  }
  .suggestions button:hover {
    background: var(--accent-bg);
    border-color: var(--accent);
  }
  .suggestions :global(svg) {
    color: var(--accent-text);
  }
  article {
    margin-bottom: 20px;
    overflow-wrap: anywhere;
    font-size: var(--chat-font-size, 15px);
    line-height: 1.55;
  }
  .user {
    display: flex;
    align-items: center;
    gap: 8px;
    justify-content: flex-start;
    flex-direction: row-reverse;
    margin-top: 8px;
  }
  .user div {
    max-width: min(86%, calc(100% - 96px));
    background: var(--surface-2);
    border-radius: 11px;
    padding: 10px 15px;
    white-space: pre-wrap;
  }
  time {
    font-size: 0.7857rem;
    font-weight: 400;
    color: var(--text-3);
    white-space: nowrap;
  }
  .outcome {
    display: block;
    color: var(--text-3);
    font-size: 0.8571rem;
    margin-top: 3px;
  }
  .user .icon {
    opacity: 0;
  }
  .user:hover .icon,
  .user .icon:focus {
    opacity: 1;
  }
  .author {
    font-size: 0.9286rem;
    font-weight: 620;
    display: flex;
    gap: 8px;
    align-items: center;
    margin-bottom: 10px;
  }
  .author img {
    width: 22px;
    height: 22px;
    border-radius: 6px;
  }
  .author .sub {
    font-weight: 400;
  }
  .progress {
    margin: 14px 0;
  }
  details {
    color: var(--text-3);
    font-size: 0.9286rem;
  }
  .composer-wrap {
    padding: 8px 0 20px;
    position: relative;
  }
  .latest {
    position: absolute;
    top: -35px;
    left: 50%;
    transform: translateX(-50%);
    font-size: 0.8571rem;
    background: var(--surface-4);
  }
  .composer {
    border: 1px solid var(--border-3);
    background: var(--surface-4);
    border-radius: 12px;
    padding: 12px;
  }
  .composer:focus-within {
    border-color: var(--accent-text);
  }
  .composer textarea {
    display: block;
    width: 100%;
    resize: vertical;
    min-height: 44px;
    max-height: 24vh;
    border: none;
    outline: none;
    padding: 0 3px;
    font-size: var(--chat-font-size, 15px);
  }
  .vision {
    font-size: 0.9286rem;
    padding: 6px 10px;
    border-radius: 6px;
  }
  .toolbar {
    flex-wrap: wrap;
    margin-top: 8px;
    gap: 5px;
  }
  .toolbar .segment :global(svg) {
    width: 15px;
    height: 15px;
  }
  .toolbar .segment button:disabled {
    opacity: 0.85;
  }
  .keys {
    display: flex;
    gap: 4px;
    align-items: center;
    font-size: 0.7857rem;
    margin-right: 8px;
  }
  .keys :global(svg) {
    width: 12px;
    height: 12px;
  }
  button.send {
    min-height: 34px;
    padding-inline: 14px;
  }
  .scope {
    justify-content: space-between;
    margin-bottom: 4px;
  }
  .scope button {
    font-size: 0.8571rem;
    padding-inline: 3px;
  }
  .scope button:last-child {
    flex: 0 1 auto;
  }
  dialog input {
    width: 100%;
  }
  @media (max-width: 1039px) {
    aside {
      position: absolute;
      z-index: 5;
      left: 0;
      top: 0;
    }
  }
  @media (max-width: 1120px) {
    .keys {
      display: none;
    }
  }
  @media (max-width: 546px) {
    .lead {
      padding-inline: 10px;
    }
    .lead .plain {
      padding-inline: 4px;
      gap: 5px;
    }
    .toolbar .send {
      margin-left: auto;
    }
  }
  @media (max-height: 630px) {
    article:last-child {
      margin-bottom: 6px;
    }
    .composer {
      padding-block: 7px;
    }
    .welcome img {
      width: 48px;
      height: 48px;
      border-radius: 12px;
      margin: 0;
    }
    .suggestions {
      margin-top: 8px;
    }
    .composer-wrap {
      padding-bottom: 10px;
    }
  }
</style>
