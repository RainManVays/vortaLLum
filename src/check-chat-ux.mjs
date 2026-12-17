/** UI_UX=chat npm run test:ui after a build. Data stays in the mock IPC. */
import assert from 'node:assert/strict'

export default async function checkChat(page) {
  const editor = page.locator('.composer textarea')
  const button = (name) => page.getByRole('button', { name, exact: true })
  const click = (name) => button(name).click()
  const focused = () => editor.evaluate((e) => e === document.activeElement)
  const press = (key) => page.keyboard.press(key)
  const capture = async (name) => {
    if (process.env.SCREENSHOTS)
      await page.screenshot({ path: process.env.SCREENSHOTS + '/' + name + '.png' })
  }
  const original = 'один\nдва'
  const drop = (paths) => page.evaluate((paths) => window.dropFiles(paths), paths)
  const preview = page.getByRole('dialog', { name: 'Вложения' })
  const settle = () =>
    page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))))
  assert(await focused())
  await page.locator('.welcome').getByText('Загрузится при первой отправке').waitFor()
  await editor.fill(original)
  await drop(['/tmp/message.txt', '/tmp/скрин.png'])
  await preview.getByText(/Только для хранения/).waitFor()
  const image = preview.getByRole('checkbox', { name: '/tmp/скрин.png' })
  assert(!(await image.isChecked()))
  await image.check()
  await click('Прикрепить только текстовые файлы')
  const selection = () => editor.evaluate((e) => [e.selectionStart, e.selectionEnd])
  await editor.evaluate((e) => e.setSelectionRange(1, 3))
  await click('Объяснить тему')
  await capture('insert-draft')
  await press('Escape')
  assert.deepEqual(await selection(), [1, 3])
  assert.equal(await editor.inputValue(), original)
  await click('Объяснить тему')
  await click('Вставить в курсор')
  assert.match(await editor.inputValue(), /^оОбъясни.*н\nдва$/)
  await press('Control+z')
  assert.deepEqual(await selection(), [1, 3])
  assert.equal(await editor.inputValue(), original)
  await click('Объяснить тему')
  await click('Заменить текст')
  assert.match(await editor.inputValue(), /^Объясни/)
  await click('Отменить вставку · Ctrl+Z')
  assert.equal(await editor.inputValue(), original)
  assert.equal(await page.locator('.composer li').count(), 1)
  await page.locator('.history button[aria-current]').first().click()
  await settle()
  assert.equal(await editor.inputValue(), original)
  await editor.fill('Test question')
  await press('Enter')
  await click('Агент ждёт ответа')
  await page.locator('.question textarea:focus').waitFor()
  assert.equal(await page.locator('.sr-only[role=status]').textContent(), 'Агент ждёт ответа')
  await editor.fill(original)
  await capture('question-draft')
  for (const width of [1180, 820, 1039, 1040]) {
    await page.setViewportSize({ width, height: 520 })
    await settle()
    await editor.focus()
    await press('Control+k')
    const search = page.locator('#history-search')
    await search.fill('Query')
    await press('Escape')
    assert.equal(await search.inputValue(), '')
    if (width < 1040) {
      for (const key of ['Tab', 'Shift+Tab']) {
        for (let i = 0; i < 8; i++) {
          await press(key)
          assert(
            await page.evaluate(() => {
              const el = document.activeElement
              const box = el.getBoundingClientRect()
              return (
                el.closest('#history-panel') &&
                el.contains(document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2))
              )
            }),
          )
        }
      }
      await search.focus()
    }
    await press('Escape')
    assert(await focused())
  }
  assert.equal(await page.evaluate(() => window.ipcCalls.filter(({ op }) => op === 'cancel_run').length), 0)
  await click('SPEC')
  await click('Ответить')
  await page.getByText('Question answered').waitFor()
  assert.equal(await editor.inputValue(), original)
  await click('В черновик')
  await click('Заменить текст')
  assert.equal(await editor.inputValue(), 'Test question')
  await press('Control+z')
  assert.equal(await editor.inputValue(), original)

  await page.addInitScript(() => {
    window.stressOps = {
      bootstrap(_, { chat, models, settings, profiles, tool_names, status }) {
        delete window.stressOps
        chat.messages = [
          {
            role: 'assistant',
            content:
              'Это длинное сообщение. '.repeat(100) + '\n\n```\n' + 'X'.repeat(500) + '\n```\n\nЗаключение.',
          },
        ]
        chat.settings.agent = true
        chat.settings.workspace = '/' + 'подкаталог/'.repeat(20) + 'проект'
        profiles.prompts.push({ id: 's', name: 'Шаблон', text: 'глава' })
        return structuredClone({
          chat,
          chats: [chat],
          defaults: settings,
          models,
          status,
          profiles,
          tool_names,
        })
      },
    }
  })
  await page.reload()
  await editor.fill(original)
  await page.locator('.insert').selectOption('s')
  await click('Заменить текст')
  assert.equal(await editor.inputValue(), 'глава')
  await press('Control+z')
  assert.equal(await editor.inputValue(), original)
  let min = Infinity
  for (const count of [0, 9, 16]) {
    if (count) {
      const paths = Array.from(
        { length: count === 9 ? 8 : 7 },
        (_, i) => '/tmp/' + 'отчёт-'.repeat(10) + count + '-' + i + '.txt',
      )
      if (count === 9) paths.push('/tmp/скрин.png')
      await drop(paths)
      if (count === 9) await image.check()
      await click(count === 9 ? 'Сохранить в черновике' : 'Прикрепить')
      await preview.waitFor({ state: 'hidden' })
      assert.equal(await page.locator('.composer li').count(), count)
    }
    for (const [width, height] of [
      [820, 520],
      [1040, 520],
      [1180, 760],
    ]) {
      await page.setViewportSize({ width, height })
      for (const [ui, font] of [
        [14, 15],
        [20, 26],
      ]) {
        await page.evaluate(
          ([ui, font]) => {
            document.documentElement.style.setProperty('--ui-font-size', ui + 'px')
            document.documentElement.style.setProperty('--chat-font-size', font + 'px')
          },
          [ui, font],
        )
        await settle()
        if (width === 820 && font === 26 && count === 9) await capture('small-window-attachments')
        const [feed, bottom, scroll, send, overflow] = await page.evaluate(() => {
          const feed = document.querySelector('.feed')
          const send = document.querySelector('.send')
          return [
            feed.clientHeight,
            feed.getBoundingClientRect().bottom,
            feed.scrollHeight - feed.scrollTop - feed.clientHeight,
            send.getBoundingClientRect().bottom,
            ['.toolbar', '.composer', '.lead', '.chat', '.scope', '.thread', '.feed'].filter((s) => {
              const el = document.querySelector(s)
              return el.scrollWidth > el.clientWidth + 2
            }),
          ]
        })
        min = Math.min(min, feed)
        const context = JSON.stringify({
          count,
          width,
          height,
          ui,
          font,
          feed,
          bottom,
          scroll,
          send,
          overflow,
        })
        assert(feed >= font * 1.55 * 3 && send < height && !overflow.length && scroll < 2, context)
      }
    }
  }
  await page.setViewportSize({ width: 820, height: 520 })
  await page.evaluate(() => {
    window.stressOps = {
      pick_folder() {
        delete window.stressOps
        throw Error('Ошибка '.repeat(100))
      },
    }
  })
  await page.locator('.scope button').first().click()
  await page.locator('.banner.error').waitFor()
  await settle()
  const metrics = await page.evaluate(() => {
    const rect = (s) => document.querySelector(s).getBoundingClientRect()
    return [rect('.feed').height, rect('.send').bottom, rect('.status').top]
  })
  assert(metrics[0] >= 121 && metrics[1] <= metrics[2], JSON.stringify(metrics))
  await page.locator('.banner.error button.icon').click()
  assert(await button('Отправить').isDisabled())
  await click('Убрать изображения (1)')
  assert(await button('Отправить').isEnabled())
  await click('Вернуть изображения')
  assert(await button('Отправить').isDisabled())
  await click('Убрать изображения (1)')
  await click('Отправить')
  await page.locator('.tool.pending').waitFor()
  assert.equal(await page.locator('.sr-only[role=status]').textContent(), 'Агент ждёт разрешения')
  assert.equal(await page.evaluate(() => window.sent.length), 15)
  await click('Проверить действие')
  await page.locator('.tool.pending summary:focus').waitFor()
  for (const width of [1180, 2126, 3440]) {
    await page.setViewportSize({ width, height: 840 })
    const sizes = await page
      .locator('.markdown')
      .first()
      .evaluate((el) => [
        el.querySelector('p').clientWidth,
        el.querySelector('pre').clientWidth,
        el.querySelector('pre').scrollWidth,
        el.clientWidth,
      ])
    assert(sizes[0] <= sizes[1] && sizes[1] === sizes[3] && sizes[2] > sizes[1])
    if (width > 1180) assert(sizes[0] < sizes[1])
  }
  console.log('Chat checks: 18 viewport/font/attachment combinations, minimum feed height', min)
}
