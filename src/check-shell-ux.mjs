import assert from 'node:assert/strict'

// Cross-page checks. All file operations use the page-local synthetic IPC handler.
export default async function check(page) {
  const button = (name, root = page) => root.getByRole('button', { name, exact: true })
  const click = (name, root) => button(name, root).click()
  const editor = page.locator('.composer textarea')
  const escape = () => page.keyboard.press('Escape')
  const count = (op) => page.evaluate((op) => window.ipcCalls.filter((c) => c.op === op).length, op)
  const details = page.locator('dialog[open]')
  const shot = async (name) => {
    if (process.env.SCREENSHOTS)
      await page.screenshot({ path: process.env.SCREENSHOTS + '/' + name + '.png' })
  }
  assert.equal(await page.locator('#runtime-state').innerText(), 'Модель не загружена')
  assert.equal(await page.locator('.status button[aria-describedby="runtime-state"]').count(), 1)
  assert.match(await page.locator('.status .context').getAttribute('aria-label'), /Последний вызов/)
  for (const mode of ['light', 'dark']) {
    const ratio = await page.evaluate((theme) => window.readFieldContrast(theme), mode)
    assert(ratio >= 3, 'UX-24 ' + mode + ' ' + ratio)
  }
  await editor.fill('Overflow')
  await editor.press('Enter')
  await click('Создать чат с отрывком')
  assert.match(await details.locator('textarea').inputValue(), /Overflow/)
  assert.equal(await details.getAttribute('aria-labelledby'), 'excerpt-title')
  await escape()
  await page.locator('.banner .icon').click()
  await page.evaluate(() => (window.markdownSample = 'Generating'))
  for (const width of [820, 1180]) {
    await page.setViewportSize({ width, height: 520 })
    const before = await count('cancel_run')
    await editor.fill('Test untrusted Markdown')
    await editor.press('Enter')
    await page.locator('.thread .markdown').last().waitFor()
    await page.keyboard.press('Control+k')
    const search = page.locator('#history-search')
    await search.fill('ABC')
    await escape()
    assert.equal(await search.inputValue(), '')
    await escape()
    assert.equal(await count('cancel_run'), before)
    assert(await editor.evaluate((e) => document.activeElement === e))
    await escape()
    await page.locator('.banner').getByText('Остановлено').waitFor()
    assert.equal(await count('cancel_run'), before + 1)
  }

  await page.setViewportSize({ width: 1180, height: 760 })
  await page.reload()
  await click('Настройки')
  const input = page.getByRole('spinbutton', { name: 'Размер контекста', exact: true })
  await input.focus()
  await page.locator('[role=tooltip]').first().waitFor()
  await escape()
  await page.locator('[role=tooltip]').first().waitFor({ state: 'hidden' })
  assert(await input.evaluate((e) => document.activeElement === e))
  await input.press('F1')
  await details.waitFor()
  await escape()
  await click('Журналы')
  const level = page.getByRole('combobox', { name: 'Уровень журнала' })
  await level.selectOption('trace')
  await details.getByRole('checkbox').check()
  await click('Включить TRACE')
  const trace = page.locator('.status .trace')
  assert.equal(await trace.count(), 0)
  await click('Сохранить')
  await trace.waitFor()
  assert(await page.evaluate(() => window.savedProfiles.logging.trace_until > Date.now() + 890000))
  await page.keyboard.press('Control+n')
  await trace.waitFor()
  await click('Настройки')
  await click('Руководство')
  await details.locator('button.danger').click()
  await level.selectOption('off')
  assert(await trace.isVisible())
  await click('Сохранить')
  await trace.waitFor({ state: 'hidden' })

  await page.reload()
  await page.evaluate(() => {
    window.stressOps = {
      list_chats({ query }, { chat }) {
        if (!query) return structuredClone([chat])
        return [{ ...chat, snippet: 'Встреча, завтра', matches: [7, 209] }]
      },
      read_chat(_, { chat }) {
        chat.messages = Array.from({ length: 260 }, (_, i) => ({
          role: 'assistant',
          seq: i + 1,
          content: i === 6 ? 'Встреча, завтра в 15:00' : i === 208 ? 'ВСТРЕЧА\nЗАВТРА' : 'Ответ ' + i,
        }))
        return structuredClone(chat)
      },
      flag_chat({ flag, value }, { chat }) {
        chat[flag] = value
      },
      preview_delete(_, { chat }) {
        return { title: chat.title, files: 2, messages: 260, token: 'guard' }
      },
      delete_chat({ token, id }, { chat }) {
        if (token !== 'guard' || id !== chat.id) throw Error('unconfirmed')
        chat.messages = []
        chat.id = 'fresh'
        chat.title = 'Чистый чат'
      },
    }
  })
  await page.locator('#history-search').fill('встреча завтра')
  await page.locator('.history').getByText('Встреча, завтра').click()
  await page.locator('.history-row.match[data-index="6"]').waitFor()
  await click('Следующее совпадение')
  const hit = page.locator('.history-row.match[data-index="208"]')
  await hit.waitFor()
  await page.waitForFunction(() => {
    const top = (s) => document.querySelector(s).getBoundingClientRect().top
    return Math.abs(top('.match') - top('.feed')) < 2
  })
  await shot('search-results')
  await click('Снять фильтр')
  await page.locator('.history-row[data-index="259"]').waitFor()
  assert.equal(await page.locator('.match').count(), 0)
  const menu = () => click('Действия с диалогом')
  await menu()
  await click('Закрепить')
  await menu()
  await button('Открепить').waitFor()
  await click('В архив')
  await button('Недавние').waitFor()
  await menu()
  await click('Вернуть из архива')
  await menu()
  await click('Удалить диалог…')
  await details.getByText(/Вложений · 2/).waitFor()
  await escape()
  assert.equal(await page.locator('.lead > h2').innerText(), 'Новый диалог')
  await menu()
  await click('Удалить диалог…')
  await click('Удалить навсегда')
  await page.locator('.lead > h2').getByText('Чистый чат').waitFor()
  await page.reload()
  await click('Настройки')
  await click('Движок и память')
  await click('Повторить настройку сервера')
  await click('Открыть мастер')
  await page.getByRole('dialog', { name: 'Первый запуск' }).waitFor()
  assert.equal(await count('restart_setup'), 1)
}
