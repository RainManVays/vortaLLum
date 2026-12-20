<script lang="ts">
  import SkillPicker from './SkillPicker.svelte'
  import AccessMode from './AccessMode.svelte'
  import ChatActions from './ChatActions.svelte'
  import type { SearchJump, ToolDecision } from './contract'
  import { Pin, ChevronUp, ChevronDown } from 'lucide-svelte'
  import Transfer from './Transfer.svelte'
  import { onMount, tick, untrack } from 'svelte'
  import { MediaQuery } from 'svelte/reactivity'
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
    X,
    Undo2,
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
    archive = $bindable(),
    removeChat,
    jump = $bindable(),
    moveHit,
    side,
    closeHistory,
    modelState,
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
    vision,
    toggleVision,
  }: {
    t: T
    visible: boolean
    chat: Chat
    drafts: ReturnType<typeof draftWriter>
    chats: Chat[]
    archive: boolean
    jump?: SearchJump
    moveHit: (by: number) => void
    removeChat: (id: string, token: string) => Promise<void>
    side: boolean
    closeHistory: () => void
    modelState: 'available' | 'loaded' | 'missing' | 'unknown'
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
    decide: (call: string, choice: ToolDecision) => void
    model: string
    report: (e: unknown) => void
    history: () => void
    settings: (key: string) => void
    models: () => void
    vision: boolean
    toggleVision?: () => Promise<void>
  } = $props()
  let feed: HTMLDivElement
  let editor: HTMLTextAreaElement
  let skills: SkillPicker
  let activeSkill = $state<string>()
  let skillHint = $derived(
    profiles?.skills?.enabled?.length ? t('  / или @ для выбора скилла', '  / or @ to choose a skill') : '',
  )
  let rename: HTMLDialogElement
  let insertion: HTMLDialogElement
  const narrow = new MediaQuery('(max-width: 1039px)')
  let drawer = $derived(visible && side && narrow.current)
  let panel = $state<HTMLElement>(null!)
  let origin: HTMLElement | null = null
  let attaching = $state(false)
  let discard = $state<string[]>([])
  let staged = $derived(chat.attachments ?? [])
  let files = $derived(staged.filter((file) => !discard.includes(file.id)))
  let images = $derived(files.filter((file) => file.mime.startsWith('image/')))
  let hasImages = $derived(images.length > 0)
  let bytes = $derived(files.reduce((sum, file) => sum + file.bytes, 0))
  let unsupported = $derived(hasImages && (!vision || images.length > 8))
  let blocked = $derived(busy || attaching || unsupported)
  let title = $state('')
  let stick = $state(untrack(() => !lastPosition(chat.id)))
  let current = $derived(chat.settings)
  let demo = $derived(current.engine === 'demo')
  let active = $derived(run?.chat === chat.id ? run : undefined)
  let decision = $derived(active?.question || active?.calls.some((call) => call.status === 'pending'))
  let nextLabel = $derived(t('Черновик следующего сообщения', 'Draft for the next message'))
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
  onMount(() => {
    if (visible && isEmpty && !drawer && document.activeElement === document.body)
      editor.focus({ preventScroll: true })
  })
  $effect.pre(() => {
    if (!drawer) return
    origin = document.activeElement instanceof HTMLElement ? document.activeElement : null
    tick().then(() => {
      if (drawer) panel.querySelector('input')?.focus()
    })
  })
  async function dismissHistory() {
    closeHistory()
    await tick()
    if (!visible || !editor?.isConnected) return
    const restore = origin?.isConnected && origin !== document.body ? origin : editor
    restore.focus({ preventScroll: true })
    if (document.activeElement !== restore) editor.focus({ preventScroll: true })
  }
  function historyKeys(e: KeyboardEvent) {
    if (!visible || !side || e.defaultPrevented || e.isComposing || document.querySelector('dialog[open]'))
      return
    if (e.key === 'Escape' && (drawer || (e.target instanceof Node && panel.contains(e.target)))) {
      e.preventDefault()
      if (e.repeat) return
      if (e.target === document.getElementById('history-search') && query) query = ''
      else if (drawer) dismissHistory()
      else editor.focus()
    } else if (drawer && e.key === 'Tab') {
      const items = [
        ...panel.querySelectorAll<HTMLElement>('button:enabled,input:enabled,a[href],summary'),
      ].filter((node) => node.tabIndex >= 0 && node.getClientRects().length)
      const index = items.indexOf(document.activeElement as HTMLElement)
      e.preventDefault()
      const next = index < 0 ? 0 : (index + (e.shiftKey ? -1 : 1) + items.length) % items.length
      items[next]?.focus()
    }
  }
  function focusDecision() {
    const target = feed.querySelector<HTMLElement>(
      active?.question ? '.question textarea' : '.tool.pending summary',
    )
    target?.focus({ preventScroll: true })
    target?.scrollIntoView({ block: 'center' })
  }
  function bottom() {
    stick = true
    if (feed) feed.scrollTop = feed.scrollHeight
  }
  $effect(() => {
    void messages.length
    void active?.seq
    if (stick && !isEmpty)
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
  type Draft = {
    text: string
    start: number
    end: number
    direction: HTMLTextAreaElement['selectionDirection']
  }
  let incoming = $state('')
  let undo = $state<Draft>()
  let before: Draft
  function prompt(text: string) {
    before = {
      text: chat.draft,
      start: editor.selectionStart,
      end: editor.selectionEnd,
      direction: editor.selectionDirection,
    }
    incoming = text
    if (!chat.draft) applyPrompt(true)
    else insertion.showModal()
  }
  async function restoreDraft(draft: Draft) {
    if (insertion.open) insertion.close()
    if (chat.draft !== draft.text) input(draft.text)
    await tick()
    if (!editor?.isConnected) return
    editor.focus({ preventScroll: true })
    editor.setSelectionRange(draft.start, draft.end, draft.direction)
  }
  function applyPrompt(replace: boolean) {
    const { text, start, end } = before
    const value = replace ? incoming : text.slice(0, start) + incoming + text.slice(end)
    const caret = (replace ? 0 : start) + incoming.length
    undo = before
    restoreDraft({ text: value, start: caret, end: caret, direction: 'none' })
  }
  function revertPrompt() {
    if (!undo) return
    restoreDraft(undo)
    undo = undefined
  }
  function attached(id: string, next: Attachment[]) {
    if (chat.id !== id) return
    chat.attachments = next
    discard = discard.filter((id) => next.some((file) => file.id === id))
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
    skills.close()
    const id = chat.id
    const text = chat.draft
    await drafts.wait(id)
    if (id !== chat.id || text !== chat.draft || blocked || !editor?.isConnected) return
    // Discard on Send so Undo needs no new file access, even for a draft reopened after a restart.
    if (discard.length) {
      attaching = true
      try {
        for (const attachment_id of discard) {
          const next = await api<Attachment[]>('remove_attachment', { id, attachment_id })
          attached(id, next)
          if (!editor?.isConnected || busy || text !== chat.draft) return
        }
      } catch (e) {
        report(e)
        return
      } finally {
        attaching = false
      }
    }
    if (blocked) return
    undo = undefined
    stick = true
    await send(text)
    editor?.focus()
  }
  function insertSkill(start: number, end: number, token: string) {
    const tail = editor.value.slice(end)
    const inserted = token + (tail ? '' : ' ')
    editor.setRangeText(inserted, start, end, 'end')
    if (tail.startsWith(' ')) editor.setSelectionRange(start + token.length + 1, start + token.length + 1)
    input(editor.value)
    editor.focus({ preventScroll: true })
  }
  function key(e: KeyboardEvent) {
    if (skills.handle(e)) return
    if (['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(e.key)) skills.close()
    if (undo && (e.ctrlKey || e.metaKey) && !e.shiftKey && e.code === 'KeyZ' && !e.isComposing) {
      e.preventDefault()
      revertPrompt()
      return
    }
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

<svelte:window onkeydowncapture={historyKeys} />
<div class="chat" class:parked={!visible} inert={!visible}>
  {#if side}
    {#if drawer}
      <button
        class="scrim"
        tabindex="-1"
        aria-label={t('Закрыть панель', 'Dismiss panel')}
        onclick={dismissHistory}
      ></button>
    {/if}
    <aside bind:this={panel} id="history-panel" aria-label={t('История', 'History')}>
      <div class="row">
        <button class="new grow" class:primary={!isEmpty} onclick={() => open()} title={newChat + ' · Ctrl+N'}
          ><Plus />{newChat}</button
        >
        {#if drawer}
          <button class="icon" aria-label={t('Закрыть историю', 'Close history')} onclick={dismissHistory}
            ><X /></button
          >
        {/if}
      </div>
      <label class="search"
        ><Search /><input
          id="history-search"
          type="search"
          placeholder={t('Поиск по истории', 'Search history')}
          bind:value={query}
        />{#if !query}<kbd>Ctrl K</kbd>{/if}</label
      >
      <div class="row">
        <span class="eyebrow grow"
          >{query
            ? t('Результаты', 'Results')
            : archive
              ? t('Архив', 'Archive')
              : t('Недавние', 'Recent')}</span
        >
        {#if !query && (archive || chats.some((item) => item.archived))}
          <button class="plain" onclick={() => (archive = !archive)}
            >{archive ? t('Недавние', 'Recent') : t('Архив', 'Archive')}</button
          >
        {/if}
      </div>
      <div class="history">
        {#each chats.filter((item) => query.trim() || !!item.archived === archive) as item (item.id)}
          <button
            class:selected={item.id === chat.id}
            aria-current={item.id === chat.id ? 'true' : undefined}
            title={item.snippet ? item.title + ' · ' + item.snippet : item.title}
            onclick={() => open(item.id, '', query)}
          >
            {#if item.id === run?.chat}<LoaderCircle class="spin" />{:else}<MessageSquare />{/if}
            {#if item.pinned}<Pin aria-label={t('Закреплён', 'Pinned')} />{/if}
            <span class="grow ellipsis"
              >{item.title || newChat}
              {#if query && item.title_match}<small class="found">{t('В названии', 'In title')}</small>{/if}
              {#if query && item.snippet}<small class="found">{item.snippet}</small>{/if}
            </span><small>{date(item.updated_at)}</small>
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
  <section class="grow" inert={drawer}>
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
      <ChatActions
        {chat}
        {t}
        busy={busy || attaching}
        {toggleVision}
        {model}
        loaded={modelState === 'loaded'}
        refresh={history}
        {removeChat}
        wait={() => drafts.wait(chat.id)}
        setArchive={(value) => (archive = value)}
      />
      {#if jump}
        <div class="row hits">
          <button
            class="icon"
            aria-label={t('Предыдущее совпадение', 'Previous match')}
            onclick={() => moveHit(-1)}><ChevronUp /></button
          >
          <span role="status">{jump.index + 1}/{jump.positions.length}</span>
          <button class="icon" aria-label={t('Следующее совпадение', 'Next match')} onclick={() => moveHit(1)}
            ><ChevronDown /></button
          >
          <button class="icon" aria-label={t('Снять фильтр', 'Clear filter')} onclick={() => (query = '')}
            ><X /></button
          >
        </div>
      {/if}
      <span class="grow"></span>
      {#if decision}
        <button class="jump" onclick={focusDecision}
          ><ArrowDown />{active?.question
            ? t('Агент ждёт ответа', 'Agent needs your answer')
            : t('Проверить действие', 'Review action')}</button
        >
      {:else if !side}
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
            ><Box /><span class="ellipsis"
              >{demo
                ? t('Демонстрационный режим', 'Demo mode')
                : modelState === 'missing'
                  ? t('Выбрать модель', 'Choose model')
                  : model}</span
            ><ArrowUpRight /></button
          >
          {#if !demo && modelState === 'available'}
            <span class="sub"
              >{t('Загрузится при первой отправке', 'Loads when you send the first message')}</span
            >
          {/if}
          <div class="suggestions">
            {#each starter as [Icon, label, text]}
              <button onclick={() => prompt(text)} title={text}><Icon />{label}</button>
            {/each}
          </div>
        </div>
      {:else}
        <div class="thread">
          <Transcript id={chat.id} {messages} bind:stick {jump} {query} clearJump={() => (jump = undefined)}>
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
                  {demo}
                  workspace={call.workspace ?? workspace}
                  runner={call.runner}
                  code={call.code}
                  risk={call.risk}
                  host={call.host}
                  via={call.via}
                  decision={call.decision}
                  name={call.name}
                  args={call.arguments}
                  diff={call.diff}
                  status={call.status}
                  result={call.text}
                  decide={(choice) => decide(call.call_id, choice)}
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
              {#if active.round}
                <div class="sub">{t('Раунд', 'Round')} {active.round.round}/{active.round.limit}</div>
              {/if}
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
      {#if !stick && !isEmpty && !decision}<button class="latest" onclick={bottom}
          ><ArrowDown />{t('К концу', 'Latest')}</button
        >{/if}
      <SkillPicker
        {t}
        bind:this={skills}
        bind:activeId={activeSkill}
        enabled={!!profiles?.skills?.enabled?.length}
        insert={insertSkill}
        manage={() => settings('skills')}
      />
      <div class="composer">
        <div class="extras">
          {#if undo}
            <button class="undo" onclick={revertPrompt}
              ><Undo2 />{t('Отменить вставку', 'Undo insertion')} · Ctrl+Z</button
            >
          {/if}
          {#if unsupported || discard.length}
            <div class="row vision error" role="status">
              {#if unsupported}
                <span class="grow"
                  >{images.length > 8 ? t('До 8 изображений за один ход.', 'Up to 8 images per turn.') : toggleVision ? t(
                    'Зрение отключено. Включите его в меню «⋯» у названия диалога или уберите изображения.',
                    'Vision is off. Enable it from the ⋯ menu by the chat title or remove the images.',
                  ) : t(
                    'Этот чат передаёт модели только текст. Уберите изображения для отправки.',
                    'This chat sends only text to the model. Remove images to send.',
                  )}</span
                >
                <button
                  disabled={busy || attaching}
                  onclick={() => {
                    discard = [...discard, ...images.map((image) => image.id)]
                    editor.focus()
                  }}>{t('Убрать изображения', 'Remove images')} ({images.length})</button
                >
              {:else}
                <span class="grow"
                  >{t('При отправке удалим изображения', 'Images will be removed on send')} · {discard.length}</span
                >
                <button disabled={busy || attaching} onclick={() => (discard = [])}
                  ><Undo2 />{t('Вернуть изображения', 'Restore images')}</button
                >
              {/if}
            </div>
          {/if}
          {#if hasImages && !unsupported}
            <div class="sub" role="status">{t('Изображения','Images')} · {images.length}
            </div>
          {/if}
          {#if files.length}
            <details open={files.length <= 3}>
              <summary
                title={t(
                  'Токены подсчитываются при отправке запроса.',
                  'Tokens are counted when you send the request.',
                )}
              >
                {t('Вложений', 'Attachments')} · {files.length} · {Math.ceil(bytes / 1024)}
                {t('КиБ', 'KiB')}
                {#if bytes >= 65536}
                  · {t('Подсчёт токенов при отправке', 'Tokens counted on send')}{/if}
              </summary>
              <AttachmentList {t} {files} remove={removeAttachment} busy={busy || attaching} />
              {#if !unsupported && !chat.draft.trim()}
                <p class="sub">
                  {t('Добавьте сообщение к вложениям.', 'Add a message for these attachments.')}
                </p>
              {/if}
            </details>
          {/if}
          {#if current.agent}
            <div class="scope row">
              {#if demo}
                <strong class:error={!!workspace}
                  >{workspace
                    ? t('Изменения на диске', 'Changes on disk')
                    : t('Учебный файл', 'Practice file')}</strong
                >
              {/if}
              <button class="plain" disabled={busy} onclick={pick} title={workspace || projectLabel}
                ><FolderOpen />
                <span class="ellipsis"
                  >{demo && !workspace
                    ? t('Виртуальный пример.txt', 'Virtual пример.txt')
                    : workspace
                      ? projectLabel
                      : t('Выбрать папку для файлов', 'Choose folder for file tools')}</span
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
                    : '…'}</button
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
        </div>
        {#if decision && chat.draft}
          <label for="chat-message" class="sub">{nextLabel}</label>
        {/if}
        <textarea
          id="chat-message"
          aria-autocomplete="list"
          aria-controls={activeSkill ? 'chat-skills' : undefined}
          aria-activedescendant={activeSkill}
          onblur={() => skills?.close()}
          onclick={() => skills.update(editor)}
          oncompositionend={() => skills.update(editor)}
          bind:this={editor}
          aria-label={decision ? nextLabel : t('Сообщение', 'Message')}
          rows="2"
          placeholder={decision
            ? nextLabel
            : current.agent
              ? t('Опишите задачу…', 'Describe a task…') + skillHint
              : t('Введите сообщение…', 'Type a message…') + skillHint}
          value={chat.draft}
          oninput={(e) => {
            undo = undefined
            input(e.currentTarget.value)
            if (!(e instanceof InputEvent && e.isComposing)) skills.update(editor)
          }}
          onkeydown={key}
        ></textarea>
        <div class="row toolbar">
          <Attachments
            {t}
            {vision}
            busy={busy || !visible || drawer}
            files={staged}
            id={chat.id}
            bind:attaching
            {attached}
          />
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
          {#if current.agent}
            <AccessMode
              {t}
              chatId={chat.id}
              {workspace}
              policy={current.policy}
              disabled={busy}
              change={(policy) => save({ ...current, policy })}
            />
          {/if}
          <Help {t} field="agent.tool" />
          {#if prompts.length}
            <select
              class="insert"
              aria-label={t('Вставить промпт', 'Insert prompt')}
              title={t('Вставить промпт', 'Insert prompt')}
              onchange={(e) => {
                const item = prompts.find((p) => p.id === e.currentTarget.value)
                if (item) prompt(item.text)
                e.currentTarget.value = ''
              }}
            >
              <option value="">{t('Промпт', 'Prompt')}</option>
              {#each prompts as item}<option value={item.id}>{item.name}</option>{/each}
            </select>
          {/if}
          <span class="grow"></span>
          {#if active}
            <button class="danger" disabled={stopping} onclick={stop} title={decision ? undefined : 'Esc'}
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

<dialog
  bind:this={insertion}
  aria-labelledby="insert-title"
  oncancel={(e) => {
    e.preventDefault()
    restoreDraft(before)
  }}
>
  <h2 id="insert-title">{t('Как вставить текст в черновик?', 'How should this text be inserted?')}</h2>
  <p class="sample-text">{incoming}</p>
  <footer>
    <button onclick={() => restoreDraft(before)}>{t('Отмена', 'Cancel')}</button>
    <button onclick={() => applyPrompt(true)}>{t('Заменить текст', 'Replace text')}</button>
    <button class="primary" onclick={() => applyPrompt(false)}
      >{t('Вставить в курсор', 'Insert at cursor')}</button
    >
  </footer>
</dialog>
<dialog bind:this={rename} aria-labelledby="rename-title">
  <form
    onsubmit={(e) => {
      e.preventDefault()
      renameChat()
    }}
  >
    <h2 id="rename-title">{t('Название диалога', 'Conversation title')}</h2>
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
    max-width: 19%;
    font-size: 0.8571rem;
  }
  .sample-text {
    white-space: pre-wrap;
    overflow: auto;
    max-height: 34vh;
    overflow-wrap: anywhere;
    padding: 10px;
    background: var(--surface-1);
  }
  dialog footer {
    flex-wrap: wrap;
  }
  .scrim {
    position: absolute;
    inset: 0;
    z-index: 4;
    width: 100%;
    border: 0;
    border-radius: 0;
    background: rgb(0 0 0 / 20%);
  }
  .scrim:hover {
    background: rgb(0 0 0 / 20%);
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
    flex: none;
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
  .history .found {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--text-2);
  }
  .hits {
    gap: 1px;
    font-size: 0.86rem;
    color: var(--accent-text);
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
  .jump {
    color: var(--accent-text);
    background: var(--accent-bg);
  }
  .feed {
    flex: 1;
    min-height: calc(4.65 * var(--chat-font-size, 15px) + 1px);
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
    max-width: min(85ch, 86%, calc(100% - 96px));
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
    display: flex;
    flex-direction: column;
    min-height: 0;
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
    container-type: inline-size;
    display: flex;
    flex-direction: column;
    min-height: 0;
    border: 1px solid var(--border-3);
    background: var(--surface-4);
    border-radius: 12px;
    padding: 12px;
  }
  .composer:focus-within {
    border-color: var(--accent-text);
  }
  .extras {
    min-height: 0;
    overflow: auto;
    overscroll-behavior: contain;
  }
  .extras:has(> *) {
    min-height: 40px;
    margin-bottom: 4px;
  }
  .extras summary {
    padding: 5px 3px;
    font-weight: 500;
  }
  .undo {
    font-size: 0.8571rem;
    margin-bottom: 3px;
  }
  .composer textarea {
    display: block;
    width: 100%;
    resize: vertical;
    min-height: max(36px, 1.55em);
    max-height: 24vh;
    border: none;
    outline: none;
    padding: 0 3px;
    font-size: var(--chat-font-size, 15px);
  }
  .vision {
    font-size: 0.9286rem;
    padding: 3px 6px;
    border-radius: 6px;
  }
  .toolbar {
    flex: none;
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
    font-size: 0.8571rem;
  }
  .scope button {
    font-size: 0.8571rem;
    padding-inline: 3px;
  }
  .scope button:last-child,
  .scope strong {
    flex: none;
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
  @container (max-width: 58rem) {
    .keys {
      display: none;
    }
    .toolbar .segment :global(svg) {
      display: none;
    }
    .toolbar .segment button {
      padding-inline: 8px;
    }
    .insert {
      max-width: 17%;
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
      padding-block: 5px;
    }
    .composer textarea {
      height: 1.55em;
    }
    .toolbar {
      margin-top: 3px;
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
      padding-block: 4px;
    }
  }
</style>
