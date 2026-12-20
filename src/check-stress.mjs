/** Run with UI_STRESS=20 UI_DIST=.cache/ui-night-dist npm run test:ui.
 * All history, events, and storage are synthetic and local to this Chromium page.
 */
import assert from 'node:assert/strict'

export async function stress(page, cycles) {
  assert(Number.isInteger(cycles) && cycles > 0)
  const cdp = await page.context().newCDPSession(page)
  await page.addInitScript(() => {
    const rows = []
    const all = new Map()
    const summaries = (query = '') =>
      [...all.values()]
        .filter((c) => !query || c.title.includes(query) || c.messages.some((m) => m.content.includes(query)))
        .map(({ messages, ...summary }) =>
          query
            ? {
                ...summary,
                matches: messages.filter((m) => m.content.includes(query)).map((m) => m.seq),
              }
            : summary,
        )
    const snapshot = (obj) => structuredClone(obj)
    window.longTasks = []
    const refs = []
    window.traceRows = (name) => {
      const feed = document.querySelector('.feed')
      refs.push([
        name,
        new WeakRef(feed),
        [...feed.querySelectorAll('.history-row')].map((e) => new WeakRef(e)),
      ])
    }
    window.liveRows = () =>
      refs.map(([name, feed, rows]) => [name, !!feed.deref(), rows.filter((r) => r.deref()).length])
    new PerformanceObserver((list) => {
      for (const task of list.getEntries()) window.longTasks.push([task.startTime, Math.round(task.duration)])
    }).observe({ type: 'longtask', buffered: true })
    window.standStops = 0
    window.stressOps = {
      list_comparisons: () => [],
      list_comparison_profiles: () => [],
      preview_comparison: ({ job }) => ({ job, plan_hash: 'stress', differences: [], busy: false }),
      start_comparison({ job, request_id }) {
        window.standRequest = request_id
        const runs = ['A', 'B'].map(variant => ({
          variant, run_id: request_id + variant, generation: 1, profile: job[variant],
          status: variant === 'A' ? 'completed' : 'running', text: 'answer', reasoning: '',
        }))
        return { job, runs, comparison_id: request_id }
      },
      cancel_comparison({ request_id }) {
        if (window.standRequest !== request_id) throw new Error('wrong stand attempt')
        window.standStops++
      },
      bootstrap(_, { chat, listeners, models, settings, profiles, tool_names, status }) {
        window.listenerCount = () => listeners.size
        for (let n = 0; n < 10000; n++) {
          const run_id = 'run-' + Math.floor(n / 4)
          const base = { seq: n + 1, run_id, created_at: 1700000000 + n }
          const call = {
            id: 'tool',
            function: { name: 'read_file', arguments: JSON.stringify({ path: n + '.txt' }) },
          }
          const summary = { sent: true, agent: true, tools: [{ name: 'read_file', available: true }] }
          switch (n % 4) {
            case 0:
              rows.push({ ...base, role: 'user', content: 'Request ' + n, tool_diagnostics: summary })
              break
            case 1:
              rows.push({ ...base, role: 'assistant', content: '', tool_calls: [call] })
              break
            case 2:
              rows.push({
                ...base,
                role: 'tool',
                tool_call_id: 'tool',
                status: 'ok',
                content: 'result for ' + n,
              })
              break
            case 3:
              rows.push({
                ...base,
                role: 'assistant',
                usage: { prompt_tokens: n, completion_tokens: 80 },
                content:
                  '**Answer ' +
                  n +
                  '**\n\n' +
                  'Longer response. '.repeat(n % 25) +
                  '\n\n~~~js\nconst n = ' +
                  n +
                  '\n~~~',
              })
          }
        }
        const long = {
          ...chat,
          id: 'long',
          title: 'Archive',
          messages: rows,
          settings: { ...chat.settings, agent: true, workspace: '/project', policy: 'read' },
        }
        all.set(long.id, long)
        all.set('short', { ...chat, id: 'short', title: 'Short' })
        return snapshot({
          chat: long,
          chats: summaries(),
          defaults: settings,
          models,
          status,
          profiles,
          tool_names,
        })
      },
      list_chats({ query }) {
        return snapshot(summaries(query))
      },
      create_chat({ settings }) {
        const c = {
          ...all.get('short'),
          id: 'new',
          title: 'New',
          messages: [],
          settings: JSON.parse(JSON.stringify(settings)),
        }
        all.set(c.id, c)
        return snapshot(c)
      },
      read_chat({ id }) {
        return snapshot(all.get(id))
      },
      async edit_chat({ id, patch }) {
        const c = all.get(id)
        if ('draft' in patch && window.slowWrite) await new Promise((resolve) => setTimeout(resolve, 120))
        Object.assign(c, JSON.parse(JSON.stringify(patch)))
        const { messages, ...summary } = c
        return snapshot(summary)
      },
      send_message({ id, text, run_id }) {
        const c = all.get(id)
        c.draft = ''
        c.messages.push({ role: 'user', content: text, run_id })
        let seq = 0
        const send = (kind, payload, session_id = id) =>
          window.stream({ payload: { v: 1, generation: 1, session_id, run_id, seq: ++seq, kind, payload } })
        send('run.started', {})
        send('message.delta', { text: 'Start ' })
        window.advance = () => {
          for (let i = 0; i < 128; i++) send('message.delta', { text: 'word ' })
          send('message.delta', { text: 'WRONG CHAT' }, 'long')
          send('message.delta', { text: 'END' })
          const stale = {
            v: 1,
            generation: 1,
            session_id: id,
            run_id,
            seq: 2,
            kind: 'message.delta',
            payload: { text: 'STALE' },
          }
          window.stream({ payload: stale })
          window.stream({ payload: { ...stale, generation: 0, seq: seq + 100 } })
        }
        window.finish = (error) => {
          if (error) c.draft = text
          else c.messages.push({ role: 'assistant', content: 'Finished ' + text, run_id })
          send('run.finished', { status: error ? 'failed' : 'completed', error })
          delete window.advance
          delete window.finish
        }
        return { run_id }
      },
    }
  })
  const settle = () =>
    page.evaluate(
      () =>
        new Promise((resolve) =>
          requestAnimationFrame(() => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))),
        ),
    )
  const click = (name) => page.getByRole('button', { name, exact: true }).first().click()
  const chat = async (name) => {
    await page.locator('.history').getByTitle(name, { exact: true }).click()
    await page.locator('.lead h2').getByText(name, { exact: true }).waitFor()
    await settle()
  }
  const position = () =>
    page.evaluate(() => {
      const feed = document.querySelector('.feed')
      const top = feed.getBoundingClientRect().top
      const row = [...feed.querySelectorAll('.history-row')].find(
        (el) => el.getBoundingClientRect().bottom > top,
      )
      return (
        row && { index: Number(row.dataset.index), offset: Math.round(row.getBoundingClientRect().top - top) }
      )
    })
  const editor = page.getByRole('textbox', { name: 'Сообщение', exact: true })
  const sample = async (label) => {
    // Playwright's InjectedScript keeps the previous action target in
    // _markedElements. Move that marker to a connected node before taking a sample.
    await editor.focus()
    await settle()
    await cdp.send('HeapProfiler.collectGarbage')
    await cdp.send('HeapProfiler.collectGarbage')
    const { usedSize } = await cdp.send('Runtime.getHeapUsage')
    const { nodes, documents, jsEventListeners } = await cdp.send('Memory.getDOMCounters')
    const dom = await page.evaluate(() => ({
      elements: document.querySelectorAll('*').length,
      mounted: document.querySelectorAll('.history-row').length,
      ipc: window.listenerCount(),
    }))
    const stats = {
      label,
      heapMiB: +(usedSize / 1048576).toFixed(2),
      documents,
      nodes,
      jsEventListeners,
      ...dom,
    }
    console.log(JSON.stringify(stats))
    assert(dom.mounted > 0 && dom.mounted <= 64)
    assert.equal(dom.ipc, 4)
    return stats
  }
  const start = Date.now()
  await page.goto('https://ui.local/')
  await page.getByText('Answer 9999', { exact: true }).waitFor()
  await settle()
  console.log('10,000 rows ready in', Date.now() - start, 'ms')
  const ready = await page.evaluate(() => performance.now())
  await sample('initial')
  await page.getByRole('button', { name: 'Права агента · Ask · Чтение папки' }).first().waitFor()
  await page.keyboard.press('Control+N')
  await page.locator('.lead h2').getByText('New').waitFor()
  await page.getByRole('button', { name: 'Права агента · Ask for approval · Спрашивать' }).first().waitFor()
  await chat('Archive')
  await page.getByRole('button', { name: 'Права агента · Ask · Чтение папки' }).first().waitFor()
  const search = page.locator('#history-search')
  const beforeSearch = await position()
  await search.fill('Answer 4003')
  await page.locator('.history').getByTitle('Short').waitFor({ state: 'hidden' })
  await chat('Archive')
  await page.getByText('Answer 4003', { exact: true }).waitFor()
  assert.equal((await position()).index, 4003)
  await page.getByText('4001.txt', { exact: true }).waitFor()
  await search.fill('')
  await page.locator('.history').getByTitle('Short').waitFor()
  await settle()
  assert.equal((await position()).index, beforeSearch.index)
  // Establish an independent reading position after clearing the filter.
  await page.locator('.feed').evaluate((el) => {
    el.scrollTop = el.scrollHeight * 0.405
  })
  await settle()
  const anchor = await position()
  assert(anchor.index > 4010 && anchor.index < 4100)
  const restored = async () => {
    const current = await position()
    assert.equal(current.index, anchor.index)
    assert(Math.abs(current.offset - anchor.offset) <= 1, JSON.stringify({ anchor, current }))
  }
  const cycle = async (i) => {
    await chat('Short')
    await editor.fill('turn-' + i)
    await click('Отправить')
    await page.getByText('Start', { exact: true }).waitFor()
    await page.evaluate(() => window.advance())
    await page
      .locator('.thread .markdown')
      .getByText(/word END$/)
      .waitFor()
    await chat('Archive')
    await restored()
    await page.evaluate(() => window.advance())
    await settle()
    assert.equal(await page.getByText('WRONG CHAT', { exact: false }).count(), 0)
    await click('Настройки')
    await page.getByRole('spinbutton').first().focus()
    await page.keyboard.press('F1')
    await page.locator('dialog[open]').waitFor()
    await page.keyboard.press('Escape')
    await page.locator('dialog[open]').waitFor({ state: 'hidden' })
    await page.keyboard.press('Escape')
    await page.locator('.feed').waitFor()
    await settle()
    await restored()
    await click('К задаче')
    assert.equal(await page.locator('.profile').count(), 0, 'old settings survived a chat switch')
    await page
      .locator('.thread .markdown')
      .getByText(/word ENDword .*word END$/)
      .waitFor()
    assert.equal(await page.getByText('WRONG CHAT', { exact: false }).count(), 0)
    await page.evaluate(() => window.finish())
    await page.getByText('Finished turn-' + i, { exact: true }).waitFor()
    await page.evaluate((i) => window.traceRows('Short' + i), i)
    await chat('Archive')
    await restored()
    // Unmount the lazy bench during generation. The long chat must keep
    // its reading position, and the bench's listener must be released.
    await click('Ещё')
    await click('Стенд моделей')
    await page.locator('.stand textarea').first().fill('compare-' + i)
    await click('Запустить A и B')
    await page.locator('.stand article[data-variant=B]').waitFor()
    await click('vortaLLum')
    await editor.waitFor()
    await settle()
    assert.equal(await page.evaluate(() => window.standStops), i + 1)
    await restored()
    await page.evaluate((i) => window.traceRows('Archive' + i), i)
  }
  // The default form is reused only in the same chat. A cancelled edit must
  // never come back when that form is shown again.
  await click('Настройки')
  const context = page.getByRole('spinbutton').first()
  const original = await context.inputValue()
  await context.evaluate((el) => (window.contextNode = new WeakRef(el)))
  await context.fill(original === '4096' ? '8192' : '4096')
  await click('Отменить все изменения')
  await click('Отбросить изменения')
  await editor.waitFor()
  assert.equal(await page.locator('form[hidden][inert] .profile').count(), 1)
  await page.keyboard.press('Control+,')
  assert.equal(await context.inputValue(), original)
  assert(await context.evaluate((el) => window.contextNode.deref() === el))
  await page.keyboard.press('Escape')
  await editor.waitFor()
  await chat('Short')
  assert.equal(await page.locator('.profile').count(), 0)
  await page.evaluate(() => (window.slowWrite = true))
  await editor.fill('old draft')
  await editor.fill('latest draft')
  await chat('Archive')
  await chat('Short')
  assert.equal(await editor.inputValue(), 'latest draft')
  await page.evaluate(() => (window.slowWrite = false))
  await chat('Archive')
  await cycle(0)
  const baseline = await sample('warm')
  for (let i = 1; i <= cycles; i++) {
    await cycle(i)
    if (i === Math.floor(cycles / 2)) await sample('middle')
  }
  const final = await sample('final')
  const retained = (await page.evaluate(() => window.liveRows())).filter(([, feed, rows]) => feed || rows)
  assert.deepEqual(retained, [['Archive' + cycles, true, final.mounted]])
  const durations = await page.evaluate(() => window.longTasks)
  const tasks = durations.filter(([start]) => start >= ready).map(([, ms]) => ms)
  const startup = durations.filter(([start]) => start < ready).map(([, ms]) => ms)
  console.log(
    JSON.stringify({
      cycles,
      anchor,
      maxStartupMs: Math.max(0, ...startup),
      maxTaskMs: Math.max(0, ...tasks),
      over200ms: tasks.filter((ms) => ms > 200).length,
    }),
  )
  assert(final.heapMiB < baseline.heapMiB + 5)
  assert(final.nodes < baseline.nodes + 300)
  assert(final.jsEventListeners < baseline.jsEventListeners + 20)
  assert.equal(final.documents, baseline.documents)
  await click('К концу')
  await settle()
  await page.getByText('Answer 9999', { exact: true }).waitFor()
  await chat('Short')
  await editor.fill('recoverable')
  await click('Отправить')
  await page.getByText('Start', { exact: true }).waitFor()
  await chat('Archive')
  await editor.fill('unrelated draft')
  await page.evaluate(() => window.finish('context_full'))
  await page.getByRole('button', { name: 'К диалогу', exact: true }).waitFor()
  assert.equal(await page.getByRole('button', { name: 'Создать чат с отрывком' }).count(), 0)
  assert.equal(await editor.inputValue(), 'unrelated draft')
  await click('К диалогу')
  await page.getByRole('button', { name: 'Создать чат с отрывком' }).waitFor()
  assert.equal(await editor.inputValue(), 'recoverable')
  console.log('Passed: virtual scroll, search, restore, chat switching, streaming, modals, heap and DOM.')
}
