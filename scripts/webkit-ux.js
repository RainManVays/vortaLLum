chat.settings.locale = settings.locale = profiles.common.locale = 'ru'
profiles.prompts.push({id:'s',name:'Шаблон',text:'глава'})
window.onload = async () => {
  const wait = (ms=90) => new Promise(resolve => setTimeout(resolve,ms))
  const el = selector => {
    const node = document.querySelector(selector)
    if (!node) throw Error('Missing ' + selector + ' page: ' + document.body.innerText.slice(0,320))
    return node
  }
  const check = (pass, name) => {if (!pass) throw Error(name)}
  const press = async (target, key, ctrlKey=false) => {
    target.focus()
    target.dispatchEvent(new KeyboardEvent('keydown', {
      key, code:ctrlKey ? 'KeyK' : key, bubbles:true, cancelable:true, ctrlKey
    }))
    await wait()
  }
  const click = async selector => {el(selector).click();await wait()}
  const text = async (selector, value) => {
    const input = el(selector)
    input.focus()
    input.value = value
    input.dispatchEvent(new Event('input',{bubbles:true}))
    await wait()
  }
  const editor = '.composer textarea'
  const choose = async (label, selector='button') => {
    const node = [...document.querySelectorAll(selector)].find(b => b.getClientRects().length &&
      (b.textContent.trim()===label || b.getAttribute('aria-label')===label))
    check(node && !node.disabled, 'Unavailable: '+label+' '+document.body.innerText.slice(-250))
    node.click()
    await wait()
  }
  const select = async (selector, value) => {
    const node = el(selector)
    node.value = value
    node.dispatchEvent(new Event('change',{bubbles:true}))
    await wait()
  }
  await wait(450)
  check(el('.welcome').innerText.includes('Загрузится при первой отправке') &&
    document.activeElement===el(editor), 'UX-05')
  check(el('#runtime-state').innerText.includes('Модель не загружена'), 'UX-12')
  for (const mode of ['light','dark']) {
    const contrast = window.readFieldContrast(mode)
    report({mode,contrast})
    check(contrast>=3, 'UX-24 '+mode)
  }
  report({passed:'05,12,24'})
  await text(editor, 'строка 1\nстрока 2')
  await click('.suggestions button')
  check(el(editor).value === 'строка 1\nстрока 2', 'UX-01 overwrite')
  const replace = [...document.querySelectorAll('dialog[open] button')].find(b => b.textContent.includes('Заменить текст'))
  replace.click()
  await wait()
  await click('.undo')
  check(el(editor).value === 'строка 1\nстрока 2' && chat.draft === el(editor).value, 'UX-01 undo')
  await choose('Модели','nav button')
  await text('.find input','0.8')
  await press(el('.find input'),'Enter')
  check(el('.model-detail h1').innerText.includes('0.8B'), 'UX-06 preview')
  check(el('.top .model').innerText.includes('1.5B'), 'UX-06 chat')
  check(/1.5B.*0.8B/s.test(el('.profile footer > .target').innerText) &&
    el('.list [aria-current]').innerText.includes('0.8B'), 'UX-07')
  const cancel = async () => {
    const btn = [...document.querySelectorAll('.profile .body > footer > button')].find(b => b.textContent.trim()==='Отменить все изменения')
    if (!btn) throw Error(document.body.innerText.slice(-450))
    btn.click()
    await wait()
    await choose('Отбросить изменения','dialog[open] button')
  }
  await cancel()
  await choose('Настройки','nav button')
  await choose('Движок и память')
  await choose('Повторить настройку сервера')
  el('dialog[open] #setup-confirm')
  await choose('Отмена', 'dialog[open] button')
  check(!window.ipcCalls.some(c=>c.op==='restart_setup'), 'UX-10')
  await choose('Контекст и ответ')
  const contextField = '.model-detail input[type=number]'
  el(contextField).focus()
  await wait(550)
  check(!document.querySelector('[role=tooltip]'), 'S-10')
  await press(el(contextField),'F1')
  el('dialog[open][data-help]')
  await click('dialog[open][data-help] button')
  check(document.activeElement===el(contextField) && !document.querySelector('[role=tooltip]'), 'UX-25')
  await text(contextField, '500')
  await choose('Язык и оформление')
  check(el('#profile-issue').innerText.includes('512–32768'),'UX-08 range')
  await click('#profile-issue')
  check(document.activeElement===el(contextField) && document.activeElement.value==='500','UX-08 focus')
  await text(contextField, '8192')
  await press(el(contextField),'Enter')
  check(!document.querySelector('#profile-form [type=submit]'), 'S-01 implicit submit')
  await choose('Папка моделей','.profile aside button')
  const root = '.model-detail input[type=text]'
  await text(root,'/empty')
  check(el('.model-detail').innerText.includes('Папка ещё не проверена'), 'S-07 status')
  await press(el(root),'Enter')
  check(el('.model-detail').innerText.includes('В этой папке модели не найдены'), 'S-07 empty')
  await text(root,'/models')
  await press(el(root),'Enter')
  await choose('Журналы','.profile aside button')
  const size = '.model-detail input[type=number]'
  for (const value of ['2','20','200']) await text(size,value)
  await choose('Контекст и ответ','.profile aside button')
  check(el('.body > footer .primary').disabled, 'S-04 disabled')
  await click('#profile-issue')
  check(el(size).value==='200' && document.activeElement===el(size),'S-04 retained')
  await text(size,'128')
  await choose('Контекст и ответ','.profile aside button')
  report({passed:'S-01,S-04,S-07,S-10'})
  const pane = el('.model-detail')
  pane.scrollTop = pane.scrollHeight
  check(pane.scrollTop>0,'UX-11 precondition')
  await choose('Права и инструменты','.profile aside button')
  check(el('.model-detail').scrollTop===0,'UX-11')
  check(/Этот диалог.*Инструменты для/s.test(el('.model-detail').innerText) &&
    el('.profile .access').compareDocumentPosition(el('.scope-controls')) & Node.DOCUMENT_POSITION_FOLLOWING, 'UX-09')
  await click('.profile .access')
  await click('dialog[open] .option:nth-of-type(2)')
  check(el('.profile .access').innerText.includes('Автосогласование'), 'UX-27 mode')
  check(el('#profile-form').clientHeight > 0, 'UX-26 settings closed')
  check(!window.ipcCalls.some(c => ['save_profiles','load_model'].includes(c.op)), 'unexpected form submit')
  await choose('Инструкции и промпты','.profile aside button')
  await wait(300)
  await select('.library select','s')
  await choose('Изменить промпт')
  await text('dialog[open] input','Новое имя')
  await choose('Готово','dialog[open] button')
  check(el('.library textarea').value==='глава' && el('.library select').selectedOptions[0].text.includes('Новое имя'),'UX-18')
  report({passed:'07,08,09,10,11,18,25'})
  await cancel()
  window.grants = [{name:'read_file',count:1,scopes:[{kind:'folder'}]}]
  Object.assign(chat.settings, {agent:true,engine:'demo',workspace:'/tmp/notes'})
  await click('.history button')
  check(el('.composer .access').getAttribute('aria-label')?.includes('Сохранено разрешений · 1'),'UX-27 count')
  await text(editor,'Тест')
  await press(el(editor),'Enter')
  el('.tool.pending')
  check(el('.tool.pending pre.diff').clientHeight>0 && !el('.tool.pending .parameters').open &&
    el('.tool.pending .save-grant').innerText.includes('правки этого файла') &&
    el('.tool.pending').innerText.includes('/tmp/notes'), 'UX-16 '+el('.tool.pending').innerText)
  check(el('.sr-only[role=status]').textContent.includes('Агент ждёт разрешения') &&
    el('[aria-describedby="runtime-state"]') && el('.history [aria-current]'),'UX-23')
  await press(el(editor),'k',true)
  await text('#history-search','query')
  await press(el('#history-search'),'Escape')
  check(!el('#history-search').value, 'UX-02 query')
  await press(el('#history-search'),'Escape')
  check(!window.ipcCalls.some(c => c.op==='cancel_run'), 'UX-02 cancelled')
  el('.tool.pending')
  report({passed:'01,02,06,16,23,26,27'})
  await click('.composer .danger')
  chat.messages.push({role:'assistant',content:'Тестовая строка. '.repeat(200)})
  Object.assign(chat.settings, {agent:true,workspace:'/'+'подкаталог/'.repeat(20)+'проект',ui_font_size:20,chat_font_size:26})
  chat.draft='Длинный черновик'
  chat.attachments=Array.from({length:9},(_,i) => ({
    id:'a'+i,name:'длинное имя'.repeat(10)+i+(i===8?'.png':'.txt'),
    mime:i===8?'image/png':'text/plain',bytes:100
  }))
  await wait()
  await click('.history button')
  report({resize:[820,520]})
  await wait(550)
  const feed = el('.feed')
  const metrics = {width:innerWidth,height:innerHeight,feed:feed.clientHeight,
    files:document.querySelectorAll('.composer li').length,
    font:getComputedStyle(el(editor)).fontSize,
    bottom:feed.scrollHeight-feed.scrollTop-feed.clientHeight,
    send:el('.send').getBoundingClientRect().bottom}
  report(metrics)
  check(innerWidth===820 && innerHeight===520 && metrics.feed>=121 && metrics.files===9 &&
    metrics.font==='26px' && metrics.bottom<2 && metrics.send<=innerHeight,'UX-13')
  check(el('.send').disabled,'UX-14 blocked')
  await choose('Убрать изображения (1)')
  check(!el('.send').disabled && document.querySelectorAll('.composer li').length===8 && chat.attachments.length===9,'UX-14 removed')
  await choose('Вернуть изображения')
  check(el('.send').disabled && document.querySelectorAll('.composer li').length===9,'UX-14 restored')
  await press(el(editor),'k',true)
  const panel = el('#history-panel')
  const last = [...panel.querySelectorAll('button:not(:disabled),input')].filter(n=>n.getClientRects().length).at(-1)
  await press(last,'Tab')
  check(panel.contains(document.activeElement) && document.activeElement!==last, 'UX-21 tab')
  await press(el('#history-search'),'Escape')
  check(el(editor)===document.activeElement,'UX-21 focus')
  report({passed:'13,14,21'})
  report({resize:[1180,760]})
  await wait(450)
  Object.assign(chat,{messages:[],attachments:[],draft:'',settings:{...settings,...models[0].recommended}})
  await click('.history button')
  await text(editor,'Test question')
  await press(el(editor),'Enter')
  await choose('Агент ждёт ответа')
  check(document.activeElement===el('.question textarea') &&
    el(editor).getAttribute('aria-label')==='Черновик следующего сообщения','UX-03 question')
  await text(editor,'Следующий текст')
  await choose('SPEC')
  await choose('Ответить')
  check(el(editor).value==='Следующий текст' && el('.feed').innerText.includes('Question answered'),'UX-03 draft')
  await text(editor,'Overflow')
  await press(el(editor),'Enter')
  await choose('Создать чат с отрывком')
  check(el('dialog[open] textarea').value.includes('Question answered') &&
    el('.status .context').getAttribute('aria-label').includes('Последний вызов'),'UX-15 '+el('dialog[open] textarea').value)
  await choose('Отмена','dialog[open] button')
  await click('.banner .icon')
  report({passed:'03,15'})
  await choose('Настройки','nav button')
  await choose('Журналы','.profile aside button')
  await select('.model-detail select','trace')
  const limit = el('dialog[open] input[type=checkbox]')
  if (!limit.checked) limit.click()
  await choose('Включить TRACE')
  check(!document.querySelector('.status .trace'),'UX-17 initial')
  await choose('Сохранить','.profile .body > footer button')
  check(window.savedProfiles?.logging.trace_until > Date.now()+890000,'UX-17 limit')
  await click('.status .trace')
  await select('.model-detail select','off')
  el('.status .trace')
  await choose('Сохранить','.profile .body > footer button')
  check(!document.querySelector('.status .trace'),'UX-17 applied')
  report({passed:'17'})
  await click('.transfer')
  window.dropFiles(['/tmp/chat.json'])
  await wait()
  await choose('Предпросмотр','dialog[open] button')
  check(/Пример.*Сообщений · 5.*Вложений · 2/s.test(el('dialog[open] .review').innerText),'UX-20')
  await choose('Отмена','dialog[open] button')
  check(!window.ipcCalls.some(c=>c.op==='import_history'),'UX-20 import')
  report({passed:'20'})
  report({resize:[2126,840]})
  await wait(450)
  const sample='Текст '.repeat(300)+'\n\n```\n'+'x'.repeat(500)+'\n```'
  chat.messages=Array.from({length:260},(_,i)=>({
    role:'assistant', seq:i+1,
    content:i===6?'Встреча, завтра в 15:00':i===208?'ВСТРЕЧА\nЗАВТРА':i===259?sample:'Ответ '+i
  }))
  window.stressOps={
    list_chats({query}) {
      return structuredClone(query ? [{...chat,snippet:'Встреча, завтра',matches:[7,209]}] : [chat])
    },
    preview_delete(){return {title:chat.title,files:2,messages:260,token:'guard'}},
    delete_chat(){throw Error('UX-19 premature delete')}
  }
  await text('#history-search','встреча завтра')
  await wait(400)
  check(el('.history').innerText.includes('Встреча, завтра'),'UX-22 snippet')
  await click('.history button')
  await wait(300)
  el('.history-row.match[data-index="6"]')
  await choose('Следующее совпадение')
  await wait(300)
  el('.history-row.match[data-index="208"]')
  await choose('Снять фильтр')
  await wait(350)
  check(!document.querySelector('.match'),'UX-22 clear')
  const block='.history-row[data-index="259"] .markdown'
  const code=el(block+' pre')
  const paragraph=el(block+' p')
  report({width:innerWidth,paragraph:paragraph.clientWidth,code:code.clientWidth,scroll:code.scrollWidth})
  check(paragraph.clientWidth<code.clientWidth && code.scrollWidth>code.clientWidth,'UX-04')
  await choose('Действия с диалогом')
  await choose('Удалить диалог…')
  check(/Сообщений · 260.*Вложений · 2/s.test(el('dialog[open]').innerText),'UX-19')
  await choose('Отмена','dialog[open] button')
  check(!document.querySelector('dialog[open]') && chat.messages.length===260,'UX-19 cancel')
  check(!window.ipcCalls.some(c => c.op.includes('comparison')), 'unexpected stand startup')
  const count = listeners.size
  window.stressOps.list_comparisons = () => []
  window.stressOps.list_comparison_profiles = () => []
  await text(editor, 'Отдельный черновик')
  await choose('Ещё','nav button')
  await choose('Стенд моделей','nav button')
  await wait(400)
  check(el('.stand textarea').value === '' && listeners.size === count + 1, 'stand isolation')
  await choose('Чат','nav button')
  check(el(editor).value === 'Отдельный черновик' && listeners.size === count, 'stand cleanup')
  report({passed:'04,19,22,stand',done:true})
}
