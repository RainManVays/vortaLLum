import assert from 'node:assert/strict'

// Exercises the same form and composer with synthetic IPC only.
export default async function check(page) {
  const button = (name, root = page) => root.getByRole('button', { name, exact: true })
  const menu = page.getByRole('dialog', { name: 'Права агента' })
  const mode = (name) => menu.getByText(name, { exact: true }).click()
  const form = page.locator('#profile-form')
  const trigger = form.locator('button.access')
  const calls = (op) => page.evaluate((op) => window.ipcCalls.filter((item) => item.op === op), op)
  await page.evaluate(() => {
    window.grants = [
      { name: 'apply_changes', count: 2, scopes: [
        { kind: 'edit', path: 'a/schedule.md' }, { kind: 'preview', path: 'b/schedule.md' },
      ] },
    ]
  })
  await button('Настройки').click()
  const context = page.getByRole('spinbutton', { name: 'Размер контекста', exact: true })
  await context.fill('8192')
  await button('Права и инструменты').click()
  await trigger.click()
  assert.equal(await menu.locator('.option').count(),3)
  await mode('Approve for me')
  assert.match(await trigger.innerText(), /Автосогласование/)
  await trigger.click()
  await mode('Ask for approval')
  await trigger.click()
  await mode('Full access')
  await button('Отмена', menu).click()
  await trigger.click()
  await page.keyboard.press('Escape')
  await menu.waitFor({ state: 'hidden' })
  assert.match(await trigger.innerText(), /Спрашивать/)
  await form.getByText('Все правки файла · a/schedule.md', { exact: true }).waitFor()
  await form.getByText('Предпросмотр · b/schedule.md', { exact: true }).waitFor()
  await button('Отозвать', form).click()
  await button('Отозвать', form).waitFor({ state: 'hidden' })
  assert.deepEqual((await calls('revoke_tool_grants')).map(({args}) => args), [{ id:'s1', name:'apply_changes' }])
  assert.equal((await calls('save_profiles')).length, 0)
  assert.equal((await calls('edit_chat')).length, 0)
  await button('Сохранить', form).click()
  await form.waitFor({ state:'hidden' })
  const saved = await calls('save_profiles')
  assert.equal(saved.length, 1)
  assert.equal(saved[0].args.settings.context, 8192)
  assert.equal(saved[0].args.settings.policy, 'ask_each')

  // With the regular font the compact confirmation fits the 150% viewport.
  await page.setViewportSize({ width: 786, height: 506 })
  await page.reload()
  await page.locator('.composer textarea').fill('Тест')
  await button('Отправить').click()
  await page.locator('.tool.pending').waitFor()
  await page.waitForFunction(() => {
    const card = document.querySelector('.tool.pending')
    const box = card.getBoundingClientRect()
    const feed = card.closest('.feed').getBoundingClientRect()
    return box.top >= feed.top - 1 && box.bottom <= feed.bottom + 1
  })
  await button('Отклонить', page.locator('.tool.pending')).click()
  await page.locator('.tool.pending').waitFor({ state: 'hidden' })

  // Demo can edit an actual file. Exercise both destinations without disk I/O.
  await page.addInitScript(() => {
    window.stressOps = {
      bootstrap(_, { chat, profiles, models, settings, status, tool_names }) {
        const workspace = location.search === '?real' ? '/tmp/notes' : null
        const common = { engine: 'demo', ui_font_size: 20, chat_font_size: 26 }
        Object.assign(chat.settings, common, { agent:true, workspace })
        Object.assign(profiles.common, common)
        window.grants = [{name:'read_file', count:1, scopes:[{kind:'folder'}]}]
        return structuredClone({ chat, chats:[chat], defaults:settings, models, profiles, status, tool_names })
      },
    }
  })
  for (const real of [false, true]) {
    await page.setViewportSize({ width:820, height:520 })
    await page.goto('https://ui.local/' + (real ? '?real' : '?practice'))
    const composer = page.locator('.composer')
    const access = composer.locator('button.access')
    await page.getByRole('button', { name:/Спрашивать.*Сохранено разрешений · 1/ }).first().waitFor()
    await access.click()
    await menu.locator('.grants').click()
    await menu.getByText(real ? 'Вся рабочая папка' : 'Учебный файл', { exact: true }).waitFor()
    await button('Отозвать', menu).click()
    await menu.locator('.grants').waitFor({ state:'hidden' })
    await page.keyboard.press('Escape')
    await composer.locator('textarea').fill('Тест')
    await button('Отправить').click()
    const card = page.locator('.tool.pending')
    await card.getByText(real ? 'Изменения на диске' : 'Учебный файл', { exact:true }).waitFor()
    if (real) await card.getByText('/tmp/notes').waitFor()
    assert.match(await card.locator('.target').innerText(), /\+1\s+−1/)
    assert.equal(await card.locator('.parameters pre').isVisible(), false)
    assert.equal(await card.locator('pre.diff').isVisible(), true)
    assert.match(await card.locator('.save-grant').innerText(), /все правки этого файла в чате · replace_in_file/)
    const layout = await card.evaluate((card) => ({
      fits: card.scrollWidth <= card.clientWidth + 1,
      feed: card.closest('.feed').clientHeight,
      visible: [...card.querySelectorAll('footer button')].every((el) => el.scrollWidth <= el.clientWidth + 1),
    }))
    assert.ok(layout.fits && layout.feed >= 121 && layout.visible, JSON.stringify(layout))
    await button('Применить правку один раз', card).waitFor()
    await button('Отклонить', card).click()
    await card.waitFor({ state:'hidden' })
    if (real) {
      await access.click()
      await mode('Approve for me')
      await composer.locator('textarea').fill('Test Bash')
      await button('Отправить').click()
      await card.getByText('pwd', {exact:true}).waitFor()
      await card.getByRole('button', {name:/Разрешить всё в песочнице.*команды и сеть/}).click()
      await card.waitFor({ state:'hidden' })
      await access.getByText('Все в песочнице', {exact:true}).waitFor()
      await access.click()
      await mode('Full access')
      await menu.getByText(/за пределами проекта/).waitFor()
      await button('Включить Full access',menu).click()
      await access.getByText('Полный доступ', {exact:true}).waitFor()
      await composer.locator('textarea').fill('Review host')
      await button('Отправить').click()
      await card.getByText(/удалить или заменить данные/).waitFor()
      assert.equal(await card.locator('footer button').count(),2)
      assert.ok(!(await card.innerText()).includes('/work'))
      if (process.env.SCREENSHOTS) await page.screenshot({path:process.env.SCREENSHOTS+'/risk.png'})
      await button('Отклонить',card).click()
      await card.waitFor({state:'hidden'})
    }
  }
}
