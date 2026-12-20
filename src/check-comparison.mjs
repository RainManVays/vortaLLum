import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'

// Synthetic IPC, using the same two-run scenario as the Rust tests.
export default async function comparison(page, capture) {
  const job = JSON.parse(await readFile('fixtures/comparison.json','utf8'))
  const stream = (await readFile('fixtures/comparison-events.jsonl','utf8')).trim().split('\n').map(s => JSON.parse(s))
  const button = (name, root = page) => root.getByRole('button',{name,exact:true})
  const click = (name, root) => button(name, root).click()
  const draft = page.locator('.composer textarea')
  const bench = page.locator('.stand')
  const prompt = bench.getByRole('textbox',{name:'Общий запрос для A и B'})
  const result = v => bench.locator('article[data-variant=' + v + ']')
  async function enter() {
    await click('Ещё')
    await click('Стенд моделей')
    await prompt.waitFor()
  }
  async function widths() {
    for (const width of [360,820,1180]) {
      await page.setViewportSize({width,height:760})
      assert.equal(await bench.evaluate(el => el.scrollWidth <= el.clientWidth + 1),true,'stand width '+width)
    }
  }

  await draft.waitFor()
  assert.equal(await page.evaluate(() => performance.getEntriesByType('resource').some(r => r.name.includes('/Stand-'))),false)
  assert.equal(await page.evaluate(() => window.ipcCalls.some(c => c.op.includes('comparison'))),false)
  await page.evaluate(() => (window.selectedFiles = ['/workspace/chat-private-file.txt']))
  await page.keyboard.press('Control+o')
  await click('Прикрепить',page.getByRole('dialog',{ name: 'Вложения' }))
  await draft.fill('chat-private-314')
  await page.evaluate(({ stream }) => {
    let pair
    const clone = obj => JSON.parse(JSON.stringify(obj))
    const profiles = []
    const calls = window.standOps = []
    const log = (op, args) => calls.push({ op,args:clone(args) })
    let request
    let listener
    const emit = e => listener.handler({payload:clone(e)})
    window.stressOps = {
      comparison_resources: () => ({
        skills: [{alias: 'proof',name:'Proof',description:'Use a code'}],
        tools: ['read_file','directory_tree','run_bash'].map(name=>({name, available:true})),
      }),
      respond_comparison(args) {
        log('respond',args)
        if(args.request_id !== request || args.run_id !== 'b1') throw Error('wrong decision target')
        if(args.decision === 'once') {
          emit({...stream[4],seq:4,kind:'decision',payload:{name:'ask_user_question',call_id:'q2',question:'Pick one',options:['42']}})
        } else {
          const usage = { round:3, tool_calls:2, tool_ok:2,tool_errors:0, tool_denied:0, total_ms:1000,
            actions:[{name:'run_bash',status:'ok'},{name:'ask_user_question',status:'ok'}] }
          Object.assign(pair.runs[1],{status:'completed',text:'Done',usage})
          emit({...stream[4],seq:5,kind:'completed',payload:{text:'Done',usage}})
        }
      },
      list_comparisons: () => pair ? [{ ...pair,prompt:pair.job.prompt,status:pair.runs.at(-1).status }] : [],
      list_comparison_profiles: () => clone(profiles),
      save_comparison_profile: args => profiles.push(clone(args)),
      delete_comparison_profile: () => profiles.pop(),
      preview_comparison(args) {
        log('preview',args)
        return { job: clone(args.job), plan_hash:'hash', differences:['engine'], busy:true }
      },
      start_comparison(args,{listeners}) {
        log('start',args)
        listener = [...listeners.values()].find(l => l.event === 'stand')
        request = args.request_id
        const run = (variant,run_id) => ({
          run_id, variant, generation:1, status:'queued', profile:args.job[variant],
          text:'',reasoning:'',error:null,usage:null,
        })
        if (args.only_b) {
          pair.runs.push({...run('B','b2'), generation:2, status:'completed', text:'42'})
          return clone(pair)
        }
        pair = { comparison_id:'pair',created_at:1800000000,job:args.job,selected_run_id:null,
          runs:[run('A','a1'),run('B','b1')] }
        const receipt = clone(pair)
        // The worker is allowed to deliver events before start_comparison returns.
        for (const e of stream.slice(0,4)) emit(e)
        Object.assign(pair.runs[0],stream[2].payload,{status:'completed'})
        pair.runs[1].status = 'running'
        if(args.job.B.execution === 'agent') {
          emit({...stream[4],seq:2,kind:'usage.updated',payload:{usage:{round:1}}})
          emit({...stream[4],seq:3,kind:'decision',payload:{name:'run_bash',call_id:'cmd1',arguments:{command:'nproc'}}})
        }
        return receipt
      },
      read_comparison: () => clone(pair),
      cancel_comparison(args) {
        if (args.request_id !== request) throw Error('wrong cancellation id')
        log('stop',args)
        pair.runs[1].status = 'cancelled'
        emit(stream[4])
        emit({...stream[4],seq:3,kind:'text',payload:{text:'late fragment'}})
      },
      select_comparison_result({run_id}) { pair.selected_run_id = run_id },
      delete_comparison() { pair = undefined },
    }
  },{stream})
  await enter()
  assert.equal(await prompt.inputValue(),'')
  await prompt.fill(job.prompt)
  for (const v of ['A','B']) {
    const card = bench.locator('[data-variant='+v+']')
    await card.getByRole('combobox',{name:'Модель'}).selectOption(job[v].preset)
    await card.getByRole('combobox',{name:'Движок'}).selectOption(job[v].engine)
    await card.locator('summary').click()
    await card.getByLabel('Системная инструкция').fill(job[v].system)
    await card.getByLabel('Контекст').fill(String(job[v].context))
    await card.getByLabel('Токены ответа').fill(String(job[v].max_tokens))
    await card.getByLabel('Температура').fill('0')
    await card.locator('summary').click()
  }
  await bench.locator('input[type=file]').setInputFiles({
    name:job.files[0].name, mimeType:'text/plain', buffer:Buffer.from(job.files[0].text),
  })
  await bench.getByText('Движок занят.',{exact:false}).waitFor()
  await widths()
  await capture('stand-form')
  await click('Запустить A и B')
  await result('A').getByText('42',{exact:true}).waitFor()
  const start = await page.evaluate(() => window.standOps.find(c => c.op === 'start').args)
  assert.equal(start.plan_hash,'hash')
  assert.deepEqual(start.job.files,job.files)
  assert.equal(start.job.prompt,job.prompt)
  for (const v of ['A','B']) {
    for (const [k,value] of Object.entries(job[v])) assert.equal(start.job[v][k],value,k)
  }
  assert.doesNotMatch(JSON.stringify(start),/chat-private-314|workspace|tools|policy|agent/)
  await click('Остановить',bench)
  await result('B').getByText('Отменено').waitFor()
  assert.doesNotMatch(await bench.innerText(),/late fragment/)
  await click('Изменить B')
  assert.equal(await prompt.isEditable(),false)
  assert.equal(await bench.locator('[data-variant=A] select').first().isEnabled(),false)
  await click('Повторить B')
  await result('B').getByText('42',{exact:true}).waitFor()
  await click('Выбрать B')
  await button('Выбран B').waitFor()
  await click('Сохранить профиль',result('B'))
  const dialog = page.getByRole('dialog')
  await dialog.getByLabel('Название').fill('CPU B')
  await click('Сохранить',dialog)
  await bench.getByText('Профиль сохранён').waitFor()
  await click('Сохранить профиль',result('A'))
  await dialog.getByLabel('Название').fill('CPU B')
  await dialog.getByRole('alert').waitFor()
  assert.equal(await button('Сохранить',dialog).isEnabled(),false)
  await click('Отмена',dialog)
  await page.emulateMedia({ colorScheme:'dark' })
  await widths()
  await capture('stand-results')
  await page.emulateMedia({ colorScheme:'light' })
  await page.context().grantPermissions(['clipboard-write','clipboard-read'])
  await click('Скопировать JSON')
  await click('Копировать',dialog)
  await bench.getByText('JSON скопирован').waitFor()
  const exported = await page.evaluate(() => navigator.clipboard.readText())
  assert.equal(JSON.parse(exported).selected_run_id,'b2')
  assert.doesNotMatch(exported,/chat-private|late fragment/)
  await click('vortaLLum')
  assert.equal(await draft.inputValue(),'chat-private-314')
  await enter()
  assert.equal(await prompt.inputValue(),job.prompt)
  await click('История · 1')
  await bench.locator('.entry').click()
  await button('Выбран B').waitFor()
  await click('Повторить A и B')
  await click('Запустить A и B')
  await button('Остановить',bench).waitFor()
  await page.keyboard.press('Alt+Home')
  await draft.waitFor()
  assert.equal(await page.evaluate(() => window.standOps.filter(o => o.op === 'stop').length),2)
  assert.equal(await draft.inputValue(),'chat-private-314')
  await button('Убрать · chat-private-file.txt').waitFor()
  await enter()
  const card = v => bench.locator('[data-variant='+v+']')
  await click('Skills',card('A'))
  await card('A').getByRole('checkbox',{name:/Proof/}).check()
  await click('Agent',card('B'))
  const limit = card('B').getByRole('spinbutton',{name:/Лимит раундов/})
  assert.equal(await limit.inputValue(),'24')
  await limit.fill('129')
  assert.equal(await limit.evaluate(el => el.checkValidity()),false)
  await limit.fill('48')
  await card('B').locator('summary').filter({hasText:'Инструменты'}).click()
  await card('B').getByRole('checkbox',{name:'run_bash'}).check()
  await widths()
  const toolRows = await card('B').getByRole('checkbox',{name:/read_file|directory_tree|run_bash/})
    .evaluateAll(inputs => inputs.map(input => input.closest('label').getBoundingClientRect().height))
  assert.equal(toolRows.length, 3)
  assert(toolRows.every(height => height >= 24 && height <= 28), `Tool row heights: ${toolRows}`)
  await capture('stand-modes')
  await click('Запустить A и B')
  await bench.getByText(/nproc/).waitFor()
  const modes = await page.evaluate(() => window.standOps.filter(o=>o.op==='start').at(-1).args.job)
  assert.equal(modes.B.round_limit,48)
  assert.equal(modes.A.round_limit,undefined)
  await result('B').getByText(/Раунд 1\/48/).waitFor()
  assert.deepEqual(modes.A.skill_aliases,['proof'])
  assert.deepEqual(modes.A.tool_names,[])
  assert.deepEqual(modes.B.tool_names,['read_file','directory_tree','run_bash'])
  assert.deepEqual(modes.B.skill_aliases,[])
  await click('Разрешить один раз',bench)
  await click('42',bench.locator('.decision'))
  await result('B').getByText(/Успешно · 2/).waitFor()
  await result('B').getByText(/Раунд 3\/48/).waitFor()
  const answers = await page.evaluate(() => window.standOps.filter(o=>o.op==='respond').map(o=>o.args))
  assert.equal(answers[0].call_id,'cmd1')
  assert.equal(answers[1].answer,'42')
  await click('vortaLLum')
  // An in-flight chat keeps its own approval and cancellation target.
  await draft.fill('Тест')
  await click('Отправить')
  await page.locator('.tool.pending').waitFor()
  await enter()
  await click('К задаче')
  await page.locator('.tool.pending').waitFor()
  await click('Остановить')
  console.log('Passed independent model bench, queued A/B, stop, replay, history, profile, late event and draft isolation.')
}
