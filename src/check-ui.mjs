/** Browser checks with synthetic IPC only. Run after npm run build. */
import { chromium } from 'playwright-core'
import { readFile, writeFile } from 'node:fs/promises'
import assert from 'node:assert/strict'
import { extname } from 'node:path'

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || '/usr/bin/chromium' })
checks: try {
  const page = await browser.newPage({ viewport: { width: 1180, height: 760 }, locale: 'ru-RU' })
  const errors = []
  const externalRequests = []
  page.setDefaultTimeout(5000)
  page.on('pageerror', (e) => {
    errors.push(e)
    console.error(e)
  })
  page.on('console', (e) => {
    if (e.type() === 'error') console.error(e.text())
  })
  await page.context().route('**/*', async (route) => {
    const url = new URL(route.request().url())
    if (url.origin !== 'https://ui.local') {
      externalRequests.push(url.href)
      return route.abort()
    }
    const file = url.pathname === '/' ? '/index.html' : url.pathname
    await route.fulfill({
      body: await readFile((process.env.UI_DIST || 'dist') + file),
      contentType: {
        '.css': 'text/css',
        '.html': 'text/html',
        '.js': 'application/javascript',
        '.png': 'image/png',
      }[extname(file)],
    })
  })
  const fixture = (await readFile('fixtures/events.jsonl', 'utf8'))
    .trim()
    .split('\n')
    .map((line) => JSON.parse(line))
  await page.addInitScript((events) => {
    // UX-24. Use the same theme tokens in the Chromium and WebKitGTK tests.
    window.readFieldContrast = (mode) => {
      const root = document.documentElement
      const previous = root.dataset.theme
      const luminance = (key) => {
        const hex = getComputedStyle(root).getPropertyValue(key).trim()
        if (!/^#[a-f0-9]{6}$/i.test(hex)) throw Error('Expected hex theme color for ' + key)
        const [r, g, b] = hex
          .slice(1)
          .match(/../g)
          .map((pair) => {
            const c = parseInt(pair, 16) / 255
            return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4
          })
        return 0.2126 * r + 0.7152 * g + 0.0722 * b
      }
      root.dataset.theme = mode
      try {
        const border = luminance('--field-border')
        const background = luminance('--surface-3')
        return (Math.max(border, background) + 0.05) / (Math.min(border, background) + 0.05)
      } finally {
        if (previous === undefined) delete root.dataset.theme
        else root.dataset.theme = previous
      }
    }
    const tool_names = [
      'read_file',
      'read_multiple_files',
      'directory_tree',
      'glob',
      'search_content',
      'write_file',
      'replace_in_file',
      'apply_changes',
      'todowrite',
      'ask_user_question',
      'run_bash',
      'run_python',
      'fetch_url',
      'web_search',
      'download_file',
    ]
    const settings = {
      tools: tool_names.slice(0, 10),
      top_k: null,
      top_p: null,
      min_p: null,
      presence_penalty: null,
      repeat_penalty: null,
      seed: null,
      preset: 'qwen2.5-1.5b-instruct-q8',
      engine: 'native',
      mode: 'cpu',
      context: 8192,
      threads: 16,
      threads_auto: true,
      gpu_id: null,
      temperature: 0.7,
      max_tokens: 1024,
      round_limit: 24,
      agent: false,
      workspace: null,
      locale: 'system',
      theme: 'system',
      chat_font_size: 15,
      ui_font_size: 14,
      models_root: '/models',
      vision_mode: 'always',
      projector_file: '',
      system: '',
      policy: 'ask_each',
      thinking: false,
      idle_seconds: 900,
      gpu_layers: null,
      gpu_expert_mib: null,
      ram_expert_mib: null,
      ram_limit_mib: null,
      moe_stream: false,
      vram_target_mib: 10240,
      reserve_mib: 384,
    }
    const models = [settings.preset, 'qwen3.5-0.8b-q8', 'qwen3.5-14b-a3b-reap-q4'].map((id) => ({
      id,
      name: id,
      bytes: 1894532128,
      path: '/models/' + 'многоуровневый каталог/'.repeat(5) + id + '.gguf',
      context: 32768,
      architecture: 'qwen2',
      recommended:
        id === settings.preset
          ? { context: 32768 }
          : id === 'qwen3.5-0.8b-q8'
            ? { context: 16384, temperature: 0.6 }
            : {},
      context_train: 32768,
      available: true,
      parts: 1,
    }))
    if (location.search === '?vision') {
      settings.preset = 'qwen4-35b-a3b-q6'
      Object.assign(models[0], {
        id: settings.preset, name: settings.preset, path: '/models/Qwen4/Qwen4-35B-A3B-Q6.gguf', projector: true,
        projectors: ['F16','BF16'].map((type) => ({file: 'Qwen4/mmproj-' + type + '.gguf', bytes: 899283200})),
      })
    }
    if (location.search === '?vision') models.push({ ...models[0], id: 'alternate-profile' })
    const { agent, preset, workspace, policy, ...common } = settings
    let profiles = { common, prompts: [], overrides: {}, revision: 0 }
    const chat = {
      settings: { ...settings, ...models[0].recommended },
      id: 's1',
      title: 'Новый диалог',
      draft: '',
      messages: [],
      attachments: [],
      updated_at: Date.now() / 1000,
    }
    const status = (window.mockStatus = { state: 'empty' })
    if (location.search === '?experts') {
      Object.assign(chat.settings, { engine: 'bigmoe', mode: 'auto' })
      Object.assign(profiles.common, { engine: 'bigmoe', mode: 'auto' })
      Object.assign(status, {
        state: 'ready',
        preset: settings.preset,
        engine: 'bigmoe',
        mode: 'auto',
        streaming: false,
        plan: {
          state: 'cached',
          regime: 'fits',
          streaming_declined: true,
          decline_reason: 'fits in memory',
          ram_expert_mib: 128,
          gpu_expert_mib: 0,
          gpu_layers: 5,
        },
      })
      const bmoe = {
        prefill_read_mib: 30,
        read_mib: 17.5,
        cache_hit_pct: 0,
        cache_budget_mib: 128,
        cache_resident_mib: 32,
        cache_evictions: 7,
        cache_rereads: 0,
        flash_wait_s_tok: 0.003,
      }
      chat.messages.push({
        role: 'assistant',
        content: 'Two calls',
        usage: {
          calls: [
            { cache_n: 22, bmoe },
            { cache_n: 0, bmoe: { cache_hit_pct: 72.5 } },
          ],
        },
      })
    }
    let wizard =
      location.search === '?setup'
        ? {
            checked: 0,
            settings,
            paths: { native: { cpu: '/test/llama-server' } },
            server: null,
            models: [],
            hw: null,
            estimate: null,
            probe: null,
            complete: false,
            error: null,
          }
        : null
    let queued
    function settle(run_id, ok) {
      if (!queued) return false
      if (run_id !== queued.after_run_id) throw Error('Wrong settings owner')
      if (ok) {
        profiles = queued.profiles
        profiles.revision++
        chat.settings = queued.settings
        window.savedProfiles = profiles
      }
      window.stream({
        payload: {
          ...events[5],
          seq: 7,
          run_id,
          kind: ok ? 'settings.applied' : 'settings.failed',
          payload: ok ? structuredClone({ chat, profiles }) : { error: 'cancelled' },
        },
      })
      queued = undefined
      window.stream({
        payload: { ...events[6], seq: 8, run_id, payload: { status: ok ? 'completed' : 'cancelled' } },
      })
      return true
    }
    let handler
    const listeners = new Map()
    let lastId = 0
    window.dropFiles = (paths) => {
      for (const listener of listeners.values())
        if (listener.event === 'tauri://drag-drop') listener.handler({ payload: { paths } })
    }
    let attachmentId = 0
    window.ipcCalls = []
    window.selectedFiles = []
    function send(index, run_id, extra = {}) {
      window.stream({
        payload: { ...events[index], run_id, payload: { ...events[index].payload, ...extra } },
      })
    }
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} }
    window.__TAURI_INTERNALS__ = {
      transformCallback: (fn) => {
        handler = fn
        return 1
      },
      async invoke(cmd, { op, args, event, eventId }) {
        if (cmd === 'plugin:event|unlisten') return listeners.delete(eventId)
        if (cmd === 'plugin:event|listen') {
          if (event === 'vortallum') window.stream = handler
          listeners.set(++lastId, { event, handler })
          return lastId
        }
        if (!window.stressOps && op)
          window.ipcCalls.push({ op, args: JSON.parse(JSON.stringify(args ?? {})) })
        if (window.stressOps?.[op])
          return window.stressOps[op](args, {
            chat,
            listeners,
            models,
            settings,
            profiles,
            tool_names,
            status,
          })
        switch (op) {
          case 'last_working_profile':
            return {
              engine: 'native',
              mode: 'cpu',
              context: 4096,
              preset: settings.preset,
              models_root: settings.models_root,
            }
          case 'restart_setup':
            wizard = { checked: 0, settings, paths: {}, server: null, models: [], hw: null, complete: false }
            return
          case 'setup_finish':
            if (wizard.checked !== 4) throw Error('setup_incomplete')
            wizard = null
            return {}
          case 'setup_save':
          case 'setup_check': {
            const step = args.step
            if (step > wizard.checked + 1) throw Error('setup_order')
            wizard = { ...wizard, ...args, error: null }
            if (step === 1) wizard.hw = await window.__TAURI_INTERNALS__.invoke('api', { op: 'hardware' })
            if (step === 2) {
              wizard.probe = { cpu: true, auto: false, hybrid: false, version: '1', gpu_ids: [] }
              wizard.server = '/test/llama-server'
            }
            if (step === 3) wizard.models = models
            if (step === 4)
              wizard.estimate = await window.__TAURI_INTERNALS__.invoke('api', { op: 'estimate_memory' })
            if (step) wizard.checked = step
            return structuredClone(wizard)
          }
          case 'bootstrap':
            if (wizard) return { setup: structuredClone(wizard) }
            return structuredClone({
              chat,
              chats: [chat],
              defaults: settings,
              models,
              status,
              profiles,
              tool_names,
            })
          case 'status':
            return status
          case 'help_me':
            window.helpRequest = args
            return { answer: 'Проверка помощи прошла.' }
          case 'diagnostic_report':
            return JSON.stringify({ client: 'test', os: 'linux' })
          case 'save_diagnostic_report':
            window.diagnosticReport = args.report
            return '/tmp/report.json'
          case 'log_path':
            return '/test/logs'
          case 'hardware':
            return {
              cpu_name: 'Test CPU',
              logical_cpus: 16,
              physical_cores: 8,
              ram_available_mib: 8192,
              ram_total_mib: 16384,
              gpu_telemetry: true,
              gpus: [{ name: 'Test GPU', cuda: true, id: 'GPU-1', total_mib: 16384, free_mib: 11000 }],
            }
          case 'estimate_memory':
            return {
              weights_mib: 1800,
              context_mib: 1024,
              buffers_mib: 512,
              ram_mib: 3336,
              vram_mib: 0,
              budget_mib: window.lowRam ? 2312 : 8192,
              deficit_mib: window.lowRam ? 1024 : 0,
              warnings: window.lowRam ? ['ram_low'] : [],
              errors: [],
            }
          case 'enabled_skills':
            return [
              {
                name: 'appimage-packaging',
                alias: 'appimage-packaging',
                description: 'Сборка пакета для Linux',
              },
              { name: 'russian-text', alias: 'russian-text', description: 'Редактирование русского текста' },
            ]
          case 'scan_skills':
            return {
              suggested: ['/local/skills'],
              missing: [],
              truncated: false,
              items: args.roots.map((root) => ({
                path: root + '/test/SKILL.md',
                name: 'Review',
                description: 'Example',
              })),
            }
          case 'tool_grants':
            return window.grants ?? []
          case 'revoke_tool_grants':
            window.grants = window.grants.filter((grant) => grant.name !== args.name)
            return
          case 'tool_diagnostics': {
            const cfg = args.settings
            const tools = [...tool_names, ...(args.tools_catalog ?? []).map((t) => t.name)].map((name) => {
              const runner = args.tools_catalog?.find((t) => t.name === name)?.runner
              const workspace = !['web_search', 'fetch_url', 'todowrite', 'ask_user_question'].includes(name)
              const selected = cfg.tools.includes(name)
              const reasons = []
              if (!cfg.agent) reasons.push('agent_off')
              if (!selected) reasons.push('not_selected')
              if (workspace && !cfg.workspace && cfg.engine !== 'demo') reasons.push('workspace_required')
              return {
                name,
                selected,
                runner,
                workspace,
                permission: 'allow_once',
                reasons,
                available: !reasons.length,
                network: false,
                limits: {},
                schema: {
                  function: { name, description: name, parameters: { properties: {}, required: [] } },
                },
              }
            })
            return { tools, sandbox: true }
          }
          case 'check_workspace':
            if (args.workspace === '/missing') throw Error('invalid_workspace')
            return null
          case 'scan_models':
            if (args.root === '/missing') throw Error('models_root: unavailable')
            if (args.root === '/empty') return []
            return models
          case 'list_chats':
            return structuredClone([chat])
          case 'read_chat':
            return structuredClone(chat)
          case 'create_chat':
            chat.id = 's2'
            chat.messages = []
            chat.draft = ''
            return structuredClone(chat)
          case 'edit_chat':
            Object.assign(chat, JSON.parse(JSON.stringify(args.patch)))
            return structuredClone(chat)
          case 'save_profiles': {
            if (args.profiles.revision !== profiles.revision) throw Error('profile_conflict')
            if (args.after_run_id) {
              if (queued) throw Error('busy')
              queued = JSON.parse(JSON.stringify(args))
              return { deferred: true, run_id: queued.after_run_id, revision: profiles.revision }
            }
            profiles = JSON.parse(JSON.stringify(args.profiles))
            profiles.revision++
            const id = args.settings.preset
            const model = models.find((m) => m.id === id)
            const effective = {
              ...args.settings,
              ...profiles.common,
              ...model.recommended,
              ...profiles.overrides[id],
            }
            for (const k of Object.keys(effective)) {
              if (JSON.stringify(args.settings[k]) !== JSON.stringify(effective[k]))
                throw Error('inconsistent setting ' + k)
            }
            chat.settings = JSON.parse(JSON.stringify(effective))
            window.savedProfiles = profiles
            return structuredClone({ chat, profiles })
          }
          case 'preview_import':
          case 'import_history': {
            if (args.path !== '/tmp/chat.json' || (op === 'import_history' && args.hash !== 'checked'))
              throw Error('unreviewed import')
            return {
              hash: 'checked',
              preview: {
                title: 'Пример',
                first: 1700000000,
                last: 1700000800,
                messages: 5,
                files: 2,
                bytes: 3945,
              },
              total: 1,
              duplicates: 0,
              imported: 1,
              skipped: 0,
              unsupported: [],
              ids: op === 'import_history' ? ['s1'] : [],
            }
          }
          case 'preview_export':
          case 'export_chat': {
            if (
              args.id !== chat.id ||
              args.format !== 'json' ||
              (op === 'export_chat' && args.preview.hash !== 'reviewed')
            )
              throw Error('unreviewed export')
            return { hash: 'reviewed', path: args.path, bytes: 3945, exists: true, previous: 'old' }
          }
          case 'pick_attachments':
            return window.selectedFiles
          case 'pick_folder':
            if (args.purpose !== 'attachments') throw Error('wrong folder purpose')
            return '/workspace'
          case 'preview_attachments': {
            const files = [],
              skipped = []
            let truncated = false
            function add(path, from_folder) {
              if (files.some((f) => f.path === path)) {
                skipped.push({ path, reason: 'duplicate' })
                return
              }
              files.push({
                path,
                name: path.split('/').at(-1),
                bytes: 500,
                hash: 'test-' + path,
                mime: path.endsWith('.png') ? 'image/png' : path.endsWith('.mkv') ? 'video/frames' : 'text/plain',
                from_folder,
              })
            }
            for (const raw of args.paths) {
              const path = raw.startsWith('file://') ? decodeURIComponent(new URL(raw).pathname) : raw
              if (path === '/workspace') {
                truncated = true
                for (let n = 0; n < 500; n++) add('/workspace/' + n + '.txt', true)
                skipped.push({ path: '/workspace/.env', reason: 'hidden' })
              } else add(path, false)
            }
            return { files, skipped, truncated }
          }
          case 'stage_attachment':
            if (args.id !== chat.id || args.files.length > 16) throw Error('wrong attachments')
            for (const file of args.files) {
              if (file.hash !== 'test-' + file.path) throw Error('stale preview')
              if (file.mime === 'video/frames') {
                window.frameTimes = file.frames_ms
                for (const ms of file.frames_ms)
                  chat.attachments.push({ id: 'a' + ++attachmentId, name: ms + '.jpg', bytes: 500, mime: 'image/jpeg' })
                continue
              }
              const { name, bytes, mime } = file
              chat.attachments.push({ id: 'a' + ++attachmentId, name, bytes, mime })
            }
            return structuredClone(chat.attachments)
          case 'remove_attachment':
            if (args.id !== chat.id || !chat.attachments.some((a) => a.id === args.attachment_id))
              throw Error('wrong attachment')
            chat.attachments = chat.attachments.filter((a) => a.id !== args.attachment_id)
            return structuredClone(chat.attachments)
          case 'load_model': {
            if (location.search !== '?vision') throw Error('unexpected load')
            const run_id = 'load-' + profiles.revision
            Object.assign(status, { state: 'ready', preset: settings.preset, engine: settings.engine, vision: args.settings.vision_mode !== 'off' })
            setTimeout(() => { send(0, run_id); send(6, run_id) }, 30)
            return { run_id }
          }
          case 'send_message':
            if (location.search !== '?vision' && chat.attachments.some((a) => a.mime.startsWith('image/'))) throw Error('vision blocked')
            if (
              chat.attachments.length &&
              JSON.stringify(args.attachment_ids) !== JSON.stringify(chat.attachments.map((a) => a.id))
            )
              throw Error('missing attachment IDs')
            window.sent = chat.attachments.map((a) => a.name)
            chat.messages.push({ role: 'user', content: args.text, attachments: chat.attachments })
            chat.attachments = []
            chat.draft = ''
            send(0, args.run_id)
            window.usage = (total_tokens) =>
              window.stream({
                payload: {
                  ...events[1],
                  run_id: args.run_id,
                  seq: ++window.seq,
                  kind: 'usage.updated',
                  payload: { total_tokens: 60000, calls: [{ total_tokens }] },
                },
              })
            window.seq = 2
            if (
              [
                'streaming_declined',
                'streaming_unconfirmed',
                'worker_unavailable',
                'empty_reply',
                'reasoning_limit',
              ].includes(args.text)
            ) {
              send(6, args.run_id, { status: 'failed', error: args.text })
              return { run_id: args.run_id }
            }
            if (args.text === 'Overflow') {
              chat.draft = args.text
              send(6, args.run_id, { status: 'failed', error: 'context_full: 8700 + 1024 > 8192' })
              return { run_id: args.run_id }
            }
            if (args.text === 'Test untrusted Markdown') {
              const { run_id } = args
              const content = window.markdownSample
              send(4, run_id, { text: content })
              window.finishMarkdown = () => {
                chat.messages.push({ role: 'assistant', run_id, content })
                send(6, run_id)
              }
              return { run_id }
            }
            if (args.text === 'Test file cards') {
              const { run_id } = args
              const error = 'Error: file_not_found'
              const part = '[File excerpt: offset=0, size=81920 bytes, next_offset=8192]\nPRIVATE_TEXT'
              send(1, run_id, { auto: true })
              send(3, run_id, { status: 'error', text: error })
              window.finishCards = () => {
                for (const [name, status, content] of [
                  ['read_file', 'error', error],
                  ['read_file', 'ok', part],
                  ['read_multiple_files', 'ok', JSON.stringify({ 'a.txt': 'short', 'b.txt': part })],
                  ['read_file', 'ok', error], // A file can contain text resembling an error.
                  ['read_file', 'error', 'Error: expected_single_text_file_up_to_64_KiB'],
                ]) {
                  const id = 'file-' + chat.messages.length
                  const tool_calls = [{ id, function: { name, arguments: '{}' } }]
                  chat.messages.push(
                    { role: 'assistant', run_id, tool_calls },
                    { role: 'tool', run_id, tool_call_id: id, status, content },
                  )
                }
                send(6, run_id)
              }
              return { run_id }
            }
            if (args.text === 'Test question') {
              window.stream({
                payload: { ...events[1], run_id: args.run_id, kind: 'agent.round', payload: {round: 8, limit: 36} },
              })
              window.stream({
                payload: {
                  ...events[2],
                  run_id: args.run_id,
                  kind: 'question.requested',
                  payload: { call_id: 'test', question: 'Which file?', options: ['README', 'SPEC'] },
                },
              })
              return { run_id: args.run_id }
            }
            if (args.text === 'Review host') {
              send(1, args.run_id, { name:'run_bash', arguments:{command:'rm report.tmp'}, risk:'destructive', host:true, workspace:'/tmp/notes' })
              return {run_id:args.run_id}
            }
            if (args.text === 'Test Bash') {
              send(1, args.run_id, { name: 'run_bash', arguments: { command: 'pwd' }, workspace: '/tmp/notes' })
              return { run_id: args.run_id }
            }
            send(
              1,
              args.run_id,
              args.text === 'Тест' ? { name: 'replace_in_file', diff: '@@ -1 +1 @@\n-42\n+43' } : {},
            )
            return { run_id: args.run_id }
          case 'answer_question':
            if (args.call_id !== 'test' || args.answer !== 'SPEC') throw Error('wrong answer')
            window.stream({
              payload: {
                ...events[3],
                run_id: args.run_id,
                kind: 'question.answered',
                payload: { call_id: 'test', answer: args.answer },
              },
            })
            chat.messages.push({ role: 'assistant', content: 'Question answered' })
            send(6, args.run_id)
            return
          case 'cancel_run':
            if (!settle(args.run_id, false)) send(6, args.run_id, { status: 'cancelled' })
            return
          case 'decide_tool':
            if (args.full_chat) {
              if (!args.allow || args.always) throw Error('Invalid full chat decision')
              chat.settings.policy = 'full'
            }
            if (args.always && args.allow)
              window.grants = [{ name: 'read_file', count: 1, scopes: [{ kind: 'folder' }] }]
            send(2, args.run_id, {
              decision: args.full_chat ? 'allow_all' : args.always ? 'allow_always' : args.allow ? 'allow_once' : 'deny',
            })
            send(3, args.run_id, { status: args.allow ? 'ok' : 'denied' })
            send(4, args.run_id)
            send(5, args.run_id)
            chat.messages.push({
              role: 'assistant',
              usage: {
                budget: { window: 8192, input: 120, reserve: 1024, remaining: 7048, omitted: 2 },
                prompt_tokens: 120,
                cache_n: 20,
                prompt_n: 100,
                completion_tokens: 10,
                total_tokens: 130,
                prompt_ms: 500,
                prompt_per_second: 200,
                prompt_per_token_ms: 5,
                predicted_ms: 250,
                predicted_per_second: 36,
                predicted_per_token_ms: 27.78,
                ttft_ms: 510,
              },
              content: args.allow
                ? 'В файле 42.\n\n```js\nalert(0)\n```\n![image](https://external.test/a.png) <img src=x>'
                : 'Отклонено.',
            })
            if (!settle(args.run_id, true)) send(6, args.run_id)
            return
          default:
            throw Error(op)
        }
      },
    }
  }, fixture)
  const click = (name) => page.getByRole('button', { name, exact: true }).first().click()
  const capture = async (name) => {
    if (process.env.SCREENSHOTS)
      await page.screenshot({ path: process.env.SCREENSHOTS + '/' + name + '.png' })
  }
  async function checkWidths(name) {
    for (const width of [430, 546, 786, 820]) {
      await page.setViewportSize({ width, height: 560 })
      const overflow = await page.evaluate(() =>
        ['.profile', '.model-detail', 'footer'].filter((s) => {
          const el = document.querySelector(s)
          return !el || el.clientWidth + 1 < el.scrollWidth
        }),
      )
      if (width === 546) await capture(name + '-' + width)
      assert.deepEqual(overflow, [], name + ' · ' + width + ' · ' + overflow)
    }
    await page.setViewportSize({ width: 1180, height: 760 })
  }
  if (['chat', 'profile', 'shell', 'access', 'settings'].includes(process.env.UI_UX)) {
    const { default: check } = await import(`./check-${process.env.UI_UX}-ux.mjs`)
    await page.goto('https://ui.local/')
    await page.locator('.composer textarea').waitFor()
    await check(page)
    assert.deepEqual(errors, [])
    assert.deepEqual(externalRequests, [])
    console.log('UX checks passed', process.env.UI_UX)
    break checks
  }
  if (process.env.UI_STRESS) {
    const { stress } = await import('./check-stress.mjs')
    await stress(page, Number(process.env.UI_STRESS))
    assert.deepEqual(externalRequests, [])
    assert.deepEqual(errors, [])
    break checks
  }
  await page.goto('https://ui.local/?vision')
  await click('Настройки')
  await click('Папка моделей')
  await page.locator('.vision-list .projector summary').first().click()
  const visionPicker = page.locator('.vision-list .projector').first()
  assert.equal(await visionPicker.locator('select').first().inputValue(), 'always')
  await visionPicker.locator('select').last().selectOption('Qwen4/mmproj-BF16.gguf')
  await capture('projector')
  await checkWidths('projector')
  await click('Сохранить')
  await page.locator('.composer textarea').fill('Опиши')
  assert.deepEqual(await page.evaluate(() => window.savedProfiles.overrides['qwen4-35b-a3b-q6']), {
    projector_file: 'Qwen4/mmproj-BF16.gguf',
  })
  await page.evaluate(() => window.dropFiles(['/tmp/1.png', '/tmp/2.mkv']))
  const times = page.locator('.frame-picker input')
  await times.fill('0 5 5')
  assert.ok(await page.getByRole('button', { name: 'Извлечь и прикрепить' }).isDisabled())
  await times.fill('0 1.25')
  await capture('video-frames')
  await click('Извлечь и прикрепить')
  assert.deepEqual(await page.evaluate(() => window.frameTimes), [0,1250])
  await click('Действия с диалогом')
  await page.getByText('Для всех чатов с этой моделью.', {exact: true}).waitFor()
  await click('Отключить зрение')
  await page.locator('.vision').getByText(/Зрение отключено/).waitFor()
  assert.equal(await page.locator('.composer textarea').inputValue(), 'Опиши')
  assert.equal(await page.evaluate(() => window.ipcCalls.filter((x) => x.op === 'load_model').length), 0)
  assert.deepEqual(await page.evaluate(() => window.savedProfiles.overrides), {
    'qwen4-35b-a3b-q6': { vision_mode: 'off', projector_file: 'Qwen4/mmproj-BF16.gguf' },
    'alternate-profile': { vision_mode: 'off' },
  })
  await page.evaluate(() => Object.assign(window.mockStatus, {state:'ready', engine:'native', preset:'qwen4-35b-a3b-q6', vision:false}))
  await page.locator('.status').getByText(/Загружена/).first().waitFor()
  for (const [label, enabled] of [['Включить зрение',true],['Отключить зрение',false],['Включить зрение',true]]) {
    await click('Действия с диалогом')
    await page.getByText(/Модель перезагрузится/).waitFor()
    if (!enabled) await capture('vision-action')
    await click(label)
    await page.waitForFunction((v) => window.mockStatus.vision === v, enabled)
    await page.locator('.composer textarea:not([disabled])').waitFor()
    await page.waitForFunction(() => !document.querySelector('.composer button[aria-label="Остановить"]'))
  }
  assert.equal(await page.evaluate(() => window.ipcCalls.filter((x) => x.op === 'load_model').length), 3)
  assert.deepEqual(await page.evaluate(() => window.savedProfiles.overrides), {
    'qwen4-35b-a3b-q6': {projector_file:'Qwen4/mmproj-BF16.gguf'},
  })
  assert.equal(await page.locator('.composer textarea').inputValue(), 'Опиши')
  await click('Отправить')
  await page.waitForFunction(() => window.sent)
  assert.deepEqual(await page.evaluate(() => window.sent), ['1.png','0.jpg','1250.jpg'])
  assert.deepEqual(errors, [])
  assert.deepEqual(externalRequests, [])
  console.log('Passed projector selection, toggle across profiles, reload count, draft preservation, frame timestamps and image send')
  if (process.env.UI_UX === 'vision') break checks
  const { default: comparison } = await import('./check-comparison.mjs')
  await page.goto('https://ui.local/')
  await comparison(page, capture)
  assert.deepEqual(errors, [])
  assert.deepEqual(externalRequests, [])
  if (process.env.UI_UX === 'comparison') break checks
  await page.goto('https://ui.local/?setup')
  const wizard = page.getByRole('dialog', { name: 'Первый запуск' })
  await wizard.waitFor()
  for (const key of ['Escape', 'Alt+Home', 'Control+,']) await page.keyboard.press(key)
  await page.mouse.click(1, 1)
  assert.ok(await wizard.isVisible())
  assert.equal(await page.locator('.brand').count(), 0)
  for (let i = 1; i <= 4; i++) {
    await wizard.getByText('Шаг ' + i + ' из 4').waitFor()
    const label = i === 4 ? 'Запустить vortaLLum' : 'Далее'
    assert.ok(await wizard.getByRole('button', { name: label }).isDisabled())
    await click('Проверить')
    await wizard.getByRole('button', { name: label }).evaluate((el) => el.scrollIntoView())
    await capture('setup-' + i)
    await click(label)
  }
  await page.getByText('Чем могу помочь?').waitFor()
  await page.evaluate(() => Object.assign(window.mockStatus, { state: 'error', error: 'out_of_memory' }))
  await page.getByRole('button', { name: /Вернуть рабочий профиль/ }).click()
  await page.locator('.model-detail details.editor > summary').click()
  assert.equal(
    await page.getByRole('spinbutton', { name: 'Размер контекста', exact: true }).inputValue(),
    '4096',
  )
  await capture('recovered')
  await page.goto('https://ui.local/')
  await page.getByText('Чем могу помочь?').waitFor()
  await capture('home')
  const contextLine = page.locator('.status .context')
  const contextText = async () => (await contextLine.innerText()).replace(/\s/g, '')
  assert.equal(await contextText(), 'Контекст0/32768')
  assert.equal(
    await page
      .locator('.lead')
      .getByText(/Контекст/)
      .count(),
    0,
  )
  await contextLine.click()
  await page.getByRole('spinbutton', { name: 'Размер контекста' }).waitFor()
  await click('vortaLLum')
  await click('Переименовать')
  const logoBox = await page.locator('.brand').boundingBox()
  const modalLogo = () => page.mouse.click(logoBox.x + 12, logoBox.y + 15)
  await modalLogo()
  assert.equal(await page.locator('dialog[open]').count(), 0)
  await click('Импорт и экспорт')
  const historyModal = page.getByRole('dialog', { name: 'Импорт и экспорт' })
  await page.evaluate(() => window.dropFiles(['/tmp/chat.json']))
  await click('Предпросмотр')
  await historyModal.getByText('Диалог готов к импорту').waitFor()
  await historyModal.getByText('Пример', { exact: true }).waitFor()
  await historyModal.getByText(/Сообщений · 5.*Вложений · 2/).waitFor()
  await capture('import-preview')
  await click('Импортировать')
  await historyModal.getByText('Диалог импортирован').waitFor()
  await click('Готово')
  await click('Импорт и экспорт')
  await click('Экспорт JSON')
  await historyModal.getByRole('textbox').fill('/tmp/saved.json')
  await click('Предпросмотр')
  await historyModal.getByText(/Файл существует/).waitFor()
  await capture('export-preview')
  await click('Перезаписать')
  await historyModal.getByText(/Сохранено/).waitFor()
  await click('Готово')
  await click('Настройки')
  const helper = page.getByRole('button', { name: 'Спросить модель', exact: true })
  assert.ok(await helper.isDisabled())
  await click('Руководство')
  await page
    .getByRole('dialog', { name: 'Руководство' })
    .getByText(/Контекст/)
    .first()
    .waitFor()
  await page.keyboard.press('Escape')
  await click('Журналы')
  const level = page.getByRole('combobox', { name: 'Уровень журнала' })
  await level.selectOption('trace')
  await page.keyboard.press('Escape')
  assert.equal(await level.inputValue(), 'info')
  await level.selectOption('trace')
  await click('Включить TRACE')
  assert.equal(await level.inputValue(), 'trace')
  await capture('logs')
  await level.selectOption('off')
  await page.evaluate(() =>
    Object.assign(window.mockStatus, {
      state: 'ready',
      preset: 'qwen2.5-1.5b-instruct-q8',
      engine: 'native',
      n_ctx: 8192,
    }),
  )
  await click('Спросить модель')
  const helpDialog = page.getByRole('dialog', { name: 'Спросить модель' })
  await helpDialog.locator('textarea').fill('Как включить TRACE?')
  await click('Спросить')
  await helpDialog.getByText('Проверка помощи прошла.').waitFor()
  const q = await page.evaluate(() => window.helpRequest)
  assert.equal(q.section, 'logging')
  assert.ok(q.guide.includes('TRACE'))
  await capture('help-me')
  await page.keyboard.press('Escape')
  await page.evaluate(() => (window.mockStatus.state = 'empty'))
  await click('Контекст и ответ')
  const field = (name) => page.getByRole('spinbutton', { name, exact: true })
  const ctx = field('Размер контекста')
  const temp = field('Температура')
  const preset = page.getByRole('combobox', { name: 'Модель', exact: true })
  assert.equal(await ctx.inputValue(), '32768')
  await click('Значения по умолчанию')
  assert.equal(await ctx.inputValue(), '8192')
  await ctx.fill('4096')
  await temp.fill('0.2')
  await click('Профиль модели')
  assert.equal(await ctx.inputValue(), '32768')
  assert.equal(await temp.inputValue(), '0.2')
  await ctx.fill('8192')
  await page.locator('footer .review').click()
  const planned = await page.locator('.plan').innerText()
  assert.match(planned, /Размер контекста/)
  assert.match(planned, /Температура/)
  await page.keyboard.press('Escape')
  await capture('context')
  await checkWidths('context')
  await preset.selectOption('qwen3.5-0.8b-q8')
  assert.equal(await ctx.inputValue(), '16384')
  assert.equal(await temp.inputValue(), '0.6')
  assert.equal(await page.getByRole('button', { name: '64K', exact: true }).isDisabled(), true)
  await ctx.fill('40960')
  assert.equal(await page.getByRole('button', { name: 'Сохранить', exact: true }).isDisabled(), true)
  await click('Вернуть размер контекста')
  assert.equal(await ctx.inputValue(), '16384')
  await preset.selectOption('qwen3.5-14b-a3b-reap-q4')
  assert.equal(await ctx.inputValue(), '4096')
  await preset.selectOption('qwen2.5-1.5b-instruct-q8')
  assert.equal(await ctx.inputValue(), '8192')
  await click('Движок и память')
  const ramLimit = field('Лимит RAM сервера')
  assert.equal(await ramLimit.inputValue(), '')
  await ramLimit.fill('4096')
  await capture('ram-limit')
  await click('Значения по умолчанию')
  assert.equal(await ramLimit.inputValue(), '')
  await click('Профиль модели')
  assert.equal(await ramLimit.inputValue(), '4096')
  await click('Инструкции и промпты')
  const instruction = page.getByRole('textbox', { name: 'Системная инструкция' })
  await instruction.fill('Сохраняй форматирование')
  await page.getByRole('textbox', { name: 'Имя промпта' }).fill('Редактор')
  await click('Добавить в библиотеку')
  await instruction.fill('Пиши кратко')
  await click('Записать из профиля')
  await click('Заменить текст')
  await instruction.fill('Другая инструкция')
  assert.equal(await page.locator('.library textarea').inputValue(), 'Пиши кратко')
  await click('Вставить в профиль')
  await click('Заменить текст')
  assert.equal(await instruction.inputValue(), 'Пиши кратко')
  await capture('prompts')
  await checkWidths('prompts')
  await click('Права и инструменты')
  const roundLimit = page.getByRole('spinbutton', { name: 'Лимит раундов' })
  assert.equal(await roundLimit.inputValue(), '24')
  await roundLimit.fill('36')
  const agentSwitch = page.getByRole('checkbox', { name: 'Агент в этом чате' })
  const toolSummary = page.locator('.summary').getByText(/Доступно для запроса/)
  await toolSummary.filter({ hasText: /0 \/ 15/ }).waitFor()
  await agentSwitch.check()
  await toolSummary.filter({ hasText: /2 \/ 15/ }).waitFor()
  await agentSwitch.uncheck()
  await toolSummary.filter({ hasText: /0 \/ 15/ }).waitFor()
  const langs = page.getByRole('checkbox', { name: 'glob' })
  await langs.uncheck()
  await capture('tools')
  for (const name of ['run_bash', 'run_python', 'fetch_url', 'web_search', 'download_file']) {
    assert.equal(await page.getByRole('checkbox', { name }).isChecked(), false)
  }
  await page.getByRole('checkbox', { name: 'web_search' }).check()
  await capture('network-tools')
  await checkWidths('tools')
  await click('Добавить инструмент')
  const toolForm = page.locator('dialog[open]')
  await toolForm.getByRole('textbox', { name: 'Имя инструмента', exact: true }).fill('custom_cpu')
  await toolForm.getByRole('textbox', { name: 'Описание', exact: true }).fill('Потоки CPU')
  await toolForm.getByRole('textbox', { name: 'Код', exact: true }).fill('nproc')
  await click('Добавить')
  const custom = page.getByRole('checkbox', { name: 'custom_cpu' })
  assert(!(await custom.isChecked()))
  await custom.check()
  await click('Карточка · custom_cpu')
  await capture('custom-tool')
  await click('Удалить инструмент')
  await toolForm.getByRole('button', { name: 'Удалить', exact: true }).click()
  assert.equal(await custom.count(), 0)
  await click('Скиллы')
  await click('/local/skills')
  const skill = page.getByRole('checkbox', { name: 'Review' })
  await skill.check()
  await capture('skills')
  await click('Отключить найденные')
  assert(!(await skill.isChecked()))
  await click('Подключить найденные')
  assert(await skill.isChecked())
  await checkWidths('skills')
  await click('Сохранить')
  await page.getByText('Чем могу помочь?').waitFor()
  const profiles = await page.evaluate(() => window.savedProfiles)
  assert.deepEqual(profiles.skills.enabled, ['/local/skills/test/SKILL.md'])
  const own = profiles.overrides['qwen2.5-1.5b-instruct-q8']
  assert.equal(own.context, 8192)
  assert.equal(own.ram_limit_mib, 4096)
  assert.equal(own.round_limit, 36)
  assert.equal(profiles.common.round_limit, 24)
  assert.equal(own.system, 'Пиши кратко')
  assert.equal(own.tools.includes('glob'), false)
  assert.equal(own.tools.includes('web_search'), true)
  assert.equal(profiles.common.tools.includes('web_search'), false)
  assert.equal(profiles.common.tools.includes('glob'), true)
  assert.equal(profiles.prompts[0].name, 'Редактор')
  assert.equal(profiles.prompts[0].text, 'Пиши кратко')
  assert.deepEqual(Object.keys(profiles.overrides), ['qwen2.5-1.5b-instruct-q8'])
  await click('Настройки')
  await ctx.fill('2048')
  await click('Отменить все изменения')
  await click('Отбросить изменения')
  await click('Настройки')
  assert.equal(await ctx.inputValue(), '8192')
  await click('Вернуться в чат')
  const composer = page.getByRole('textbox', { name: 'Сообщение' })
  const picker = page.locator('#chat-skills')
  await composer.fill('/')
  await picker.getByText('/appimage-packaging').waitFor()
  await capture('skill-picker')
  await composer.press('ArrowDown')
  await composer.press('Enter')
  assert.equal(await composer.inputValue(), '/russian-text ')
  await composer.pressSequentially('@пакет')
  await picker.getByText('@appimage-packaging').waitFor()
  await composer.press('Tab')
  assert.equal(await composer.inputValue(), '/russian-text @appimage-packaging ')
  await composer.fill('Используй @rus дальше')
  await composer.evaluate((el) => {
    el.setSelectionRange(14, 14)
  })
  await composer.press('s')
  await picker.getByText('@russian-text').click()
  assert.equal(await composer.inputValue(), 'Используй @russian-text дальше')
  await composer.fill('@')
  await picker.waitFor()
  await composer.press('Escape')
  await picker.waitFor({ state: 'hidden' })
  await composer.fill('user@example.test https://localhost/a /tmp/sample')
  assert.equal(await picker.count(), 0)
  await composer.fill('Тема')
  await page.getByRole('combobox', { name: 'Вставить промпт' }).selectOption({ label: 'Редактор' })
  await click('Вставить в курсор')
  assert.equal(await composer.inputValue(), 'ТемаПиши кратко')
  await composer.fill('')
  await click('Промпты')
  assert.equal(await instruction.inputValue(), 'Пиши кратко')
  await click('Вернуться в чат')
  await click('Настройки')
  await preset.selectOption('qwen3.5-0.8b-q8')
  await temp.fill('0.45')
  await click('Сохранить')
  await page.getByText('Чем могу помочь?').waitFor()
  assert.match(await page.locator('.top .model').innerText(), /1.5B/)
  assert.equal(await page.evaluate(() => window.savedProfiles.overrides['qwen3.5-0.8b-q8'].temperature), 0.45)
  await page.evaluate(() => (window.lowRam = true))
  await click('Модели')
  const sidebar = await page.locator('.list button').allInnerTexts()
  for (const [i, n] of [8192, 16384, 4096].entries())
    assert.ok(sidebar[i].includes('Контекст ' + n), sidebar[i])
  await page.locator('.model-detail details.editor > summary').click()
  const threads = field('Потоки CPU')
  await threads.fill('4')
  await click('Авто · 16')
  assert.equal(await threads.inputValue(), '16')
  await page.getByText(/Дефицит 1 ГиБ/).waitFor()
  await click('Уменьшить контекст')
  assert.equal(await ctx.evaluate((el) => el === document.activeElement), true)
  await click('Выбрать другую модель')
  assert.equal(await page.locator('.find input').evaluate((el) => el === document.activeElement), true)
  await page.evaluate(() => (window.lowRam = false))
  await click('Настроить BigMoeOnEdge')
  assert.equal(
    await page.getByRole('button', { name: 'BigMoeOnEdge', exact: true }).getAttribute('aria-pressed'),
    'true',
  )
  await click('Гибрид')
  const budget = field('Цель VRAM')
  await page.waitForFunction(() => document.querySelector('input[max="16384"]'))
  assert.equal(await budget.getAttribute('max'), '16384')
  await capture('models')
  await checkWidths('models')
  await click('Демо')
  await click('Выбрать для чата')
  await capture('saved')
  await click('Настройки')
  assert.deepEqual(
    (await page.locator('.profile aside button').allInnerTexts()).map((s) => s.trim()),
    [
      'Язык и оформление',
      'О приложении',
      'Контекст и ответ',
      'Инструкции и промпты',
      'Папка моделей',
      'Движок и память',
      'Права и инструменты',
      'Скиллы',
      'Диагностика',
      'Журналы',
    ],
  )
  await click('Вернуться в чат')
  const font = (selector) =>
    page
      .locator(selector)
      .first()
      .evaluate((el) => getComputedStyle(el).fontSize)
  const chatSize = page.getByRole('slider', { name: 'Шрифт чата', exact: true })
  const uiSize = page.getByRole('slider', { name: 'Шрифт интерфейса', exact: true })
  await page.context().grantPermissions(['clipboard-write', 'clipboard-read'])
  await click('Настройки')
  await click('Язык и оформление')
  await chatSize.press('End')
  assert.equal(await font('.sample div'), '26px')
  assert.equal(await font('body'), '14px')
  await uiSize.press('End')
  assert.equal(await font('body'), '20px')
  await uiSize.press('F1')
  const help = page.locator('dialog[open][data-help]')
  await help.waitFor()
  await help.locator('h2').click()
  assert(await help.isVisible())
  await page.mouse.click(30, 130)
  await help.waitFor({ state: 'hidden' })
  assert(await uiSize.isVisible())
  await click('Тёмная')
  await click('vortaLLum')
  await click('Остаться')
  assert.equal(await font('body'), '20px')
  await uiSize.press('F1')
  await help.waitFor()
  await modalLogo()
  await click('Отбросить изменения')
  await composer.waitFor()
  assert.equal(await font('body'), '14px')
  assert.equal(await font('.composer textarea'), '15px')
  assert.equal(await page.locator('html').getAttribute('data-theme'), 'light')
  await click('Настройки')
  await click('О приложении')
  await capture('about')
  await click('Копировать сведения')
  await page.getByText('Скопировано').waitFor()
  const value = await page.evaluate(() => navigator.clipboard.readText())
  const version = JSON.parse(await readFile('package.json', 'utf8')).version
  assert(value.includes('vortaLLum ' + version))
  assert(value.includes('Git '))
  for (const name of ['LICENSE', 'CHANGELOG.md']) {
    await click(name)
    const dialog = page.getByRole('dialog', { name })
    await dialog.waitFor()
    assert.equal((await dialog.locator('pre').textContent()).trim(), (await readFile(name, 'utf8')).trim())
    await page.keyboard.press('Escape')
    await dialog.waitFor({ state: 'hidden' })
  }
  await click('Диагностический отчёт')
  const reportDialog = page.getByRole('dialog', { name: 'Диагностический отчёт' })
  const reportPreview = await reportDialog.locator('pre').textContent()
  assert.deepEqual(JSON.parse(reportPreview), { client: 'test', os: 'linux' })
  await click('Сохранить JSON')
  await page.waitForFunction(() => window.diagnosticReport)
  assert.equal(await page.evaluate(() => window.diagnosticReport), reportPreview)
  if (await reportDialog.isVisible()) await page.keyboard.press('Escape')
  await click('Язык и оформление')
  await chatSize.press('ArrowRight')
  await uiSize.press('ArrowRight')
  await capture('appearance')
  await click('vortaLLum')
  await page
    .getByRole('dialog', { name: 'Сохранить изменения?' })
    .getByRole('button', { name: 'Сохранить', exact: true })
    .click()
  await composer.waitFor()
  assert.equal(await font('body'), '15px')
  assert.equal(await font('.composer textarea'), '16px')
  await click('Настройки')
  await click('Язык и оформление')
  await click('Сбросить · Шрифт чата · 15 px')
  await click('Сбросить · Шрифт интерфейса · 14 px')
  await click('Сохранить')
  await composer.waitFor()
  // Ctrl+O cancellation leaves both draft text and attachments unchanged.
  await composer.fill('Только черновик')
  await page.keyboard.press('Control+o')
  const preview = page.getByRole('dialog', { name: 'Вложения' })
  await preview.waitFor({ state: 'hidden' })
  assert.equal(await composer.inputValue(), 'Только черновик')
  await page.evaluate(() => (window.selectedFiles = ['/workspace/выбран.txt']))
  await page.keyboard.press('Control+o')
  await preview.getByRole('checkbox').waitFor()
  await page.keyboard.press('Escape')
  await preview.waitFor({ state: 'hidden' })
  assert.equal(await page.locator('.composer li').count(), 0)
  await page.evaluate(() => window.dropFiles(Array.from({ length: 17 }, (_, i) => '/tmp/file-' + i)))
  await preview.getByRole('alert').waitFor()
  assert.ok(await preview.getByRole('button', { name: 'Прикрепить' }).isDisabled())
  await page.keyboard.press('Escape')
  await click('Вложения')
  await click('Выбрать папку')
  const choose = preview.getByRole('button', { name: 'Прикрепить' })
  await preview.getByText(/500 файлов/).waitFor()
  assert.equal(await preview.locator('input:checked').count(), 0)
  assert.ok(await choose.isDisabled())
  await preview.getByRole('checkbox', { name: '/workspace/1.txt', exact: true }).check()
  await preview.getByRole('searchbox').fill('499.txt')
  await preview.getByRole('checkbox', { name: '/workspace/499.txt' }).check()
  await preview.locator('summary').click()
  await preview.getByText('Скрытый файл').waitFor()
  await click('Только выбранные · 2')
  assert.equal(await preview.locator('input:checked').count(), 2)
  await capture('attachment-folder')
  await choose.click()
  assert.equal(await page.locator('.composer li').count(), 2)
  await click('Убрать · 499.txt')
  assert.equal(await page.locator('.composer li').count(), 1)
  await page.evaluate(() => window.dropFiles(['/tmp/схема.png']))
  await preview.getByRole('checkbox').waitFor()
  await preview.getByText(/изображения только в черновике/).waitFor()
  await preview.getByRole('checkbox').check()
  await click('Сохранить в черновике')
  await page.locator('.vision').getByText(/передаёт модели только текст/).waitFor()
  assert.ok(await page.getByRole('button', { name: 'Отправить' }).isDisabled())
  await composer.press('Enter')
  assert.equal(await page.evaluate(() => window.sent), undefined)
  await capture('attachment-image')
  await click('Убрать · схема.png')
  // Native paste in the editor is left to the webview. A URI list outside opens a preview.
  const paste = (el) => {
    const data = new DataTransfer()
    data.setData(
      'text/uri-list',
      '# comment\r\nfile:///tmp/%D1%8F%20test.txt\r\nfile:///tmp/%D1%8F%20test.txt',
    )
    return el.dispatchEvent(
      new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData: data }),
    )
  }
  assert.ok(await composer.evaluate(paste))
  assert.equal(await page.locator('body').evaluate(paste), false)
  await preview.getByRole('checkbox', { name: '/tmp/я test.txt' }).waitFor()
  await preview.locator('summary').click()
  await preview.getByText('Повтор').waitFor()
  await choose.click()
  await click('Вложения')
  await click('Ввести пути')
  await preview.getByRole('textbox').fill('/tmp/данные 2.txt')
  await click('Проверить')
  await choose.click()
  assert.equal(await page.locator('.composer li').count(), 3)
  await click('Агент')
  const access = (mode) => page.locator('.composer').getByRole('button', { name: 'Права агента · ' + mode })
  const selectMode = async (mode) => {
    await page.getByRole('dialog', { name: 'Права агента' }).getByText(mode, { exact: true }).click()
  }
  await access('Ask').click()
  await capture('agent-access')
  await page.mouse.click(10, 180)
  await page.getByRole('dialog', { name: 'Права агента' }).waitFor({ state: 'hidden' })
  await access('Ask').click()
  await selectMode('Approve for me')
  await access('Approve').click()
  await selectMode('Full access')
  await click('Отмена')
  await access('Approve').click()
  await selectMode('Full access')
  await capture('agent-confirm')
  await click('Включить Full access')
  await access('Full access').click()
  await page.keyboard.press('Escape')
  await access('Full access').click()
  await selectMode('Ask for approval')
  await access('Ask').waitFor()
  await click('Прочитать файл')
  await click('Заменить текст')
  await click('Отправить')
  await page.getByText('Нужно разрешение').waitFor()
  await capture('permission')
  assert.ok(await access('Ask').isDisabled())
  await page.locator('.tool.pending .save-grant').waitFor()
  assert.ok(await page.getByRole('button', { name: 'Вложения', exact: true }).isDisabled())
  await page.keyboard.press('Control+o')
  assert.equal(await preview.isVisible(), false)
  await page.locator('.tool.pending .save-grant').click()
  await page.getByText('В файле 42.').waitFor()
  await click('Настройки')
  await click('Права и инструменты')
  await page.getByText('read_file · 1', { exact: true }).waitFor()
  await click('Отозвать')
  await page.getByText('Постоянные разрешения в этом чате').waitFor({ state: 'hidden' })
  assert.deepEqual(await page.evaluate(() => window.grants), [])
  await click('Вернуться в чат')
  assert.deepEqual(await page.evaluate(() => window.sent), ['1.txt', 'я test.txt', 'данные 2.txt'])
  assert.equal(await page.locator('.composer li').count(), 0)
  assert.equal(await page.locator('.thread .user li').count(), 3)
  await page.locator('.copy-code').waitFor()
  assert.equal(await page.locator('.markdown img').count(), 0)
  await capture('answer')
  const stats = page.locator('.token-stats').last()
  await stats.locator('summary').click()
  await stats.locator('.body').waitFor()
  assert.match(await stats.innerText(), /Свободно сверх резерва/)
  assert.match(await stats.innerText(), /Старые ходы вне окна/)
  assert.match(await stats.innerText(), /200 ток\/с/)
  assert.match(await stats.innerText(), /36 ток\/с/)
  assert.match(await stats.innerText(), /510 мс/)
  for (const width of [820, 1180, 2126, 3440]) {
    await page.setViewportSize({ width, height: 840 })
    await page.waitForFunction((w) => window.innerWidth === w, width)
    const result = await page.evaluate(() => {
      const el = (s) => document.querySelector(s)
      return ['.thread', '.composer', '.lead', '.status', '.feed'].map((s) => [
        el(s).clientWidth,
        el(s).scrollWidth,
      ])
    })
    for (const [actual, scroll] of result) assert.ok(scroll <= actual + 1, JSON.stringify({ width, result }))
    for (const [actual] of result.slice(0, 2))
      assert.ok(actual >= result[2][0] - 110, JSON.stringify({ width, result }))
    await capture('tokens-' + width)
  }
  await stats.locator('summary').click()
  await page.setViewportSize({ width: 1180, height: 760 })
  await click('Настройки')
  await page.getByRole('spinbutton').first().focus()
  await page.keyboard.press('F1')
  await page.locator('dialog[open]').waitFor()
  await page.keyboard.press('Escape')
  await click('Язык и оформление')
  await click('Тёмная')
  await click('English')
  await capture('settings')
  await page.setViewportSize({ width: 786, height: 506 })
  await click('Engine & memory')
  await capture('scaled')
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth), true)
  await click('Save')
  await page.setViewportSize({ width: 900, height: 560 })
  await page.getByRole('textbox', { name: 'Message', exact: true }).fill('Read a file')
  await click('Send')
  await capture('narrow')
  await click('Deny')
  await page.getByText('Отклонено.').waitFor()
  await page.getByRole('textbox', { name: 'Message', exact: true }).fill('Test question')
  await click('Send')
  await click('SPEC')
  await page.getByText('Round 8/36', { exact: true }).waitFor()
  await capture('question')
  await click('Answer')
  await page.getByText('Question answered').waitFor()
  await page.getByRole('textbox', { name: 'Message', exact: true }).fill('Cancel')
  await click('Send')
  await click('Stop')
  await page.getByText('Stopped').waitFor()
  const messageBox = page.getByRole('textbox', { name: 'Message', exact: true })
  await messageBox.fill('Overflow')
  await click('Send')
  await click('Create chat with excerpt')
  const summary = page.getByRole('textbox', { name: 'Excerpt', exact: true })
  assert.match(await summary.inputValue(), /Question answered/)
  await summary.fill('Short note')
  await click('Create draft')
  await page.waitForFunction(() => document.querySelector('.composer textarea').value === 'Short note')
  await page.setViewportSize({ width: 1180, height: 760 })
  await page.reload()
  const sendExample = async () => {
    await composer.fill('Тест')
    await click('Отправить')
    await page.getByText('Нужно разрешение').waitFor()
  }
  await sendExample()
  await click('Настройки')
  await ctx.fill('8192')
  await click('Применить после ответа')
  await page.getByText('Настройки применятся после ответа.').waitFor()
  assert.equal(await page.evaluate(() => window.savedProfiles), undefined)
  await click('Применить правку один раз')
  await page.getByText('Настройки применены.').waitFor()
  assert.equal(await page.evaluate(() => window.savedProfiles.revision), 1)
  await sendExample()
  await click('Настройки')
  await ctx.fill('4096')
  await click('Применить после ответа')
  await click('Остановить')
  await click('Вернуть черновик')
  assert.equal(await ctx.inputValue(), '4096')
  await click('Отменить все изменения')
  await click('Отбросить изменения')
  assert.equal(await page.evaluate(() => window.savedProfiles.revision), 1)
  await sendExample()
  for (const [n, warning] of [
    [6143, ''],
    [6144, 'yellow'],
    [7372, 'yellow'],
    [7373, 'red'],
    [8192, 'red'],
    [120, ''],
  ]) {
    await page.evaluate((n) => window.usage(n), n)
    assert.equal(
      await contextText(),
      (warning === 'red' ? 'Почтизаполнен' : warning ? 'Заполнено≥75%' : 'Контекст') + n + '/8192',
    )
    assert.equal(
      await contextLine
        .locator('span')
        .evaluate((s) =>
          s.classList.contains('yellow') ? 'yellow' : s.classList.contains('red') ? 'red' : '',
        ),
      warning,
    )
    if (n === 6144 || n === 7373) await capture('context-' + warning)
  }
  // T17: keep physical window size fixed, exercise both CSS viewport and pixel ratio.
  const cdp = await page.context().newCDPSession(page)
  for (const theme of ['light', 'dark']) {
    for (const scale of [1, 1.5]) {
      const width = Math.floor(1180 / scale),
        height = Math.floor(760 / scale)
      await page.reload()
      await page.emulateMedia({ colorScheme: theme })
      await cdp.send('Emulation.setDeviceMetricsOverride', {
        width,
        height,
        deviceScaleFactor: scale,
        mobile: false,
      })
      await composer.waitFor()
      const name = 't17-' + theme + '-' + scale + '-'
      const screen = async (label) => {
        await page.evaluate(
          () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))),
        )
        if (process.env.SCREENSHOTS) {
          const { data } = await cdp.send('Page.captureScreenshot', { format: 'png' })
          await writeFile(process.env.SCREENSHOTS + '/' + name + label + '.png', Buffer.from(data, 'base64'))
        }
        const result = await page.evaluate(() => {
          const visible = (el) => el.clientWidth && el.getBoundingClientRect().height > 0
          const find = (sel) => [...document.querySelectorAll(sel)].filter(visible)
          const overflow = find(
            '.shell,.top,.lead,.chat,.feed,.toolbar,.profile,.model-detail,.field,.sample,aside,.scope,.body,footer,.status,.segment,.stats,.composer,.thread,article,nav,.banner,.tool,.path',
          )
            .filter((el) => el.scrollWidth > el.clientWidth + 2)
            .map((el) => [el.className, el.clientWidth, el.scrollWidth])
          const clipped = find('.profile footer button,.brand,.status button,.composer button')
            .filter((el) => {
              const b = el.getBoundingClientRect()
              return b.top < 0 || b.bottom > innerHeight + 1 || b.left < 0 || b.right > innerWidth + 1
            })
            .map((el) => el.innerText)
          return [
            innerWidth,
            innerHeight,
            devicePixelRatio,
            document.documentElement.dataset.theme,
            overflow,
            clipped,
          ]
        })
        assert.deepEqual(
          result,
          [width, height, scale, theme, [], []],
          name + label + ' ' + JSON.stringify(result),
        )
      }
      assert(await page.locator('.composer textarea:focus').count())
      await screen('chat')
      await page.keyboard.press('Control+Comma')
      await ctx.waitFor()
      await ctx.focus()
      await screen('settings')
      await page.keyboard.press('Escape')
      await click('Модели')
      await screen('models')
      await page.keyboard.press('Alt+Home')
      await sendExample()
      await screen('permission')
      assert(
        await page.locator('.tool.pending').evaluate((el) => {
          const box = el.getBoundingClientRect()
          const feed = el.closest('.feed').getBoundingClientRect()
          return box.top >= feed.top - 1 && box.bottom <= feed.bottom + 1
        }),
        name + 'permission card',
      )
      await click('Остановить')
      await page.getByText('Остановлено').waitFor()
      await composer.fill('Overflow')
      await click('Отправить')
      await page.getByRole('button', { name: 'Создать чат с отрывком' }).waitFor()
      await screen('error')
    }
  }
  // T18: a model response must stay inert during streaming, after read_chat and on re-render.
  await page.goto('https://ui.local/')
  const sample = [
    '**T18**',
    '',
    '<button onclick="window.activated=true">Разрешить один раз</button>',
    '',
    '<img src="https://external.test/image" onerror="window.activated=true">',
    '<script>window.activated=true</script>',
    '<iframe src="https://external.test/frame"></iframe>',
    '![image](https://external.test/inline) ![ref][photo]',
    '[link](https://external.test/link) <https://external.test/auto>',
    '',
    '[photo]: https://external.test/reference',
  ].join('\n')
  await page.evaluate((text) => (window.markdownSample = text), sample)
  await composer.fill('Test untrusted Markdown')
  await click('Отправить')
  const assertInert = async () => {
    const body = page.locator('.thread .markdown')
    await body.locator('strong').filter({ hasText: 'T18' }).waitFor()
    assert.match(await body.innerText(), /<button .*?>Разрешить один раз<\/button>/)
    assert.equal(await body.locator('button, img, a, script, iframe, [onclick], [onerror]').count(), 0)
    await body.getByText(/Разрешить один раз/).click()
    assert.equal(await page.evaluate(() => window.activated), undefined)
    assert.deepEqual(externalRequests, [])
  }
  await assertInert()
  await page.evaluate(() => window.finishMarkdown())
  await page.getByRole('button', { name: 'Исходник' }).waitFor()
  await assertInert()
  await click('Исходник')
  assert.equal(await page.locator('.thread .source').textContent(), sample)
  await click('Markdown')
  await assertInert()
  await capture('t18-markdown')
  console.log('Passed: T18 Markdown (stream, history, source toggle), no active HTML or external requests.')
  // Live and saved file cards must keep the actual content behind a click.
  await page.goto('https://ui.local/')
  await composer.fill('Test file cards')
  await click('Отправить')
  const cards = page.locator('.tool summary')
  await cards.getByText('Файл не найден').waitFor()
  await page.evaluate(() => window.finishCards())
  await cards.getByText('Нужен текстовый файл до 64 КиБ').waitFor()
  assert.deepEqual(await cards.locator('.sub').allInnerTexts(), [
    'Файл не найден',
    'Фрагмент',
    'Есть фрагменты',
    'Готово',
    'Нужен текстовый файл до 64 КиБ',
  ])
  assert.equal(await page.locator('.tool details[open]').count(), 0)
  const excerpt = page
    .locator('.tool')
    .nth(1)
    .getByText(/PRIVATE_TEXT/)
  assert.equal(await excerpt.isVisible(), false)
  await cards.nth(1).click()
  await excerpt.waitFor()
  await click('Настройки')
  await click('Язык и оформление')
  await click('English')
  await click('Save')
  await cards.getByText('File not found').waitFor()
  await cards.getByText('Excerpt', { exact: true }).waitFor()
  await cards.getByText('Includes excerpts').waitFor()
  await page.goto('https://ui.local/?experts')
  await stats.locator('summary').click()
  const traffic = stats.locator('.experts')
  await traffic.first().waitFor()
  const firstCall = (await traffic.first().innerText()).replace(/\s+/g, ' ')
  for (const value of ['30 МиБ', '17,5 МиБ', '0 %', '3 мс/токен'])
    assert(firstCall.includes(value), firstCall)
  assert.match(await traffic.last().innerText(), /72,5 %/)
  assert.doesNotMatch(await traffic.last().innerText(), /Прочитано/)
  await click('Диагностика')
  const metrics = page.locator('.model-detail')
  await metrics.getByText('Выключена', { exact: true }).waitFor()
  for (const value of ['SSE', 'Сохранённый план', 'fits in memory', '128 МиБ', '0 МиБ'])
    assert((await metrics.innerText()).includes(value), value)
  await click('Диагностический отчёт')
  await reportDialog.locator('pre').waitFor()
  await page.keyboard.press('Escape')
  await reportDialog.waitFor({ state: 'hidden' })
  await capture('expert-diagnostics')
  await page.keyboard.press('Escape')
  await composer.fill('streaming_declined')
  await click('Отправить')
  await page
    .locator('.banner')
    .getByText(/отклонил подгрузку экспертов/)
    .waitFor()
  await click('Настройки')
  await click('Язык и оформление')
  await click('English')
  await click('Save')
  await page.getByRole('textbox', { name: 'Message', exact: true }).fill('streaming_unconfirmed')
  await click('Send')
  await page
    .locator('.banner')
    .getByText(/did not confirm expert streaming/)
    .waitFor()
  assert.deepEqual(externalRequests, [])
  assert.deepEqual(errors, [])
  console.log(
    'Passed: T16, T17 (2 themes × 2 scales × 5 screens), fonts, About, diagnostic report, BigMoeOnEdge telemetry, memory shortfall, logo, file cards, context colors, history transfer, context budget, attachments, folder preview, keyboard, drop, URI paste, vision guard, profile inheritance, override/reset, validation, prompt library, Ask / Approve / Full access, save and revoke, model and agent selection, allow, markdown, F1, theme, locale, deny, stop.',
  )
} finally {
  await browser.close()
}
