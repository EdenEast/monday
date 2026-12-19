const assert = require('node:assert/strict')
const {pathToFileURL} = require('node:url')
const {join} = require('node:path')
const {chromium} = require(process.env.PLAYWRIGHT_MODULE || 'D:/dev/workspace/app/monday/crates/monday/node_modules/playwright')

async function verify(browser,width,height){
 const p=await browser.newPage({viewport:{width,height},offline:true})
 const errors=[]
 p.setDefaultTimeout(2500)
 p.on('pageerror',e=>{errors.push(e.message);console.error(e.message)})
 p.on('request',r=>{if(!r.url().startsWith('file:'))errors.push(r.url())})
 p.on('console',m=>{if(['error','warning'].includes(m.type()))errors.push(m.text())})
 await p.clock.install()
 await p.goto(pathToFileURL(join(__dirname,'index.html')).href)
 const compact=width<950,phone=width<=660
 const sel=a=>'[data-a="'+a+'"]'
 const click=async a=>{
  const finish=a==='capture'&&await p.isVisible('.capture '+sel(a))
  await p.click(sel(a))
  if(finish)await p.clock.runFor(1300)
 }
 const count=s=>p.locator(s).count()
 const focus=async s=>assert.ok(await p.isVisible(s+':focus'),s)
 const fits=async()=>assert.deepEqual(await p.evaluate(()=>Array.from(document.querySelectorAll('#app,.workspace,.capture,.side,section,aside,header,main,article,.mail,.paper,.pill,.card,.month,.switch,footer,.scroll')).filter(e=>e.scrollWidth>e.clientWidth+1).map(e=>e.className||e.id||e.tagName)),[])
 // Compact windows show one area at a time. Wide windows already show them all.
 const area=async k=>{if(compact)await p.click('.switch '+sel('area:'+k))}
 const go=async k=>{
  await p.click('.ribbon '+sel('go:'+k))
  assert.equal(await p.getAttribute('.ribbon '+sel('go:'+k),'aria-current'),'page')
 }
 const player=async()=>{
  const f=await p.locator('#seek').boundingBox()
  assert.ok(f.width>20&&f.y+f.height<=height)
 }
 const main=()=>p.getAttribute('#Main','aria-label')
 const drag=async(from,x,y)=>{
  await p.hover(from);await p.mouse.down()
  await p.mouse.move(x,y,{steps:6});await p.mouse.move(x+2,y+2);await p.mouse.up()
 }
 // Every area of a mode may show only that mode's content.
 const meetingOnly=['#search','#title','.quote','.support',sel('new'),sel('panel:Transcript'),sel('right'),sel('area:Transcript'),'.zone']
 const checkMode=async k=>{
  const own={Dictation:sel('reuse:0'),People:'#personSearch',Calendar:'.month'}[k]
  await area('Context')
  assert.ok(await p.isVisible('.context '+own),k+' sidebar')
  for(const s of meetingOnly)assert.equal(await count(s),0,k+' shows '+s)
  assert.ok(!/Weekly design crit|Product planning/.test(await p.innerText('.context')),k+' sidebar lists meetings')
  await fits()
  await area('Main');assert.equal(await main(),k)
  for(const s of meetingOnly)assert.equal(await count(s),0,k+' shows '+s)
  await fits()
 }

 // Fixed main view, ribbon order and sidebar toggle.
 await player();await fits()
 const toggle=sel('left')
 const box=s=>p.locator('.ribbon '+s).boundingBox()
 const top=await box(toggle),bottom=await box('.logo'),settings=await box(sel('go:Settings'))
 assert.ok(top.y+top.height<=(await box(sel('go:Meetings'))).y&&bottom.y>=settings.y+settings.height&&bottom.y+bottom.height<=height)
 await p.focus(toggle)
 for(const open of [compact,!compact]){
  await p.keyboard.press('Enter');await focus(toggle)
  assert.equal(await p.isVisible('.context'),open)
  assert.equal(await p.getAttribute(toggle,'aria-expanded'),String(open))
 }
 await p.fill('#note','Confirm dates')
 await p.locator('.task').first().click()
 assert.equal(await count('#Main [draggable], .ribbon [draggable=true], #Main '+sel('close')),0)
 await area('Main')
 if(!compact){
  assert.deepEqual(await p.locator('[draggable]').allInnerTexts(),['Transcript','Speakers'])
  const centre=await p.locator('#note').boundingBox(),x=centre.x+60,y=centre.y+20
  // Dropping a panel on the main view, or dragging a mode button, changes nothing.
  await drag(sel('panel:Transcript'),x,y)
  assert.ok(await p.isVisible('#Right '+sel('panel:Transcript')))
  assert.equal(await count('.dragging'),0)
  await drag(sel('go:Dictation'),x,y)
  assert.equal(await main(),'Meetings');assert.equal(await p.innerText('#note'),'Confirm dates')
  // Drag a panel each way, then use the keyboard menu for the same moves.
  await drag(sel('panel:Transcript'),120,y)
  assert.ok(await p.isVisible('#Left '+sel('panel:Transcript')));await focus(sel('panel:Transcript'))
  assert.ok(await p.isVisible('#Left #search'));assert.ok(await p.isVisible('#Right '+sel('panel:Speakers')))
  assert.equal(await p.innerText('#note'),'Confirm dates');await fits()
  await click('left');assert.equal(await count('.quote'),0);await click('left')
  await drag(sel('panel:Transcript'),width-80,y)
  assert.ok(await p.isVisible('#Right .quote'))
  for(const [from,to] of [['Right','Left'],['Left','Right']]){
   await p.focus(sel('menu:'+from));await p.keyboard.press('Enter');await focus('.menu button')
   assert.ok(!/cent|main|meetings$/im.test(await p.innerText('.menu')))
   await p.keyboard.press('Enter')
   await focus('#'+to+' '+sel('panel:Transcript'))
  }
  // Both panels on the left leave no empty right column. Reset restores the default.
  for(const k of ['Transcript','Speakers']){await click('panel:'+k);await click('menu:Right');await click('move:'+k)}
  assert.equal(await count('#Right'),0);assert.equal(await count(sel('right')),0);await fits()
  await click('menu:Left');await click('resetPanels')
  assert.equal(await count('#Left .support'),0);assert.ok(await p.isVisible('#Right .quote'))
  await click('right');assert.equal(await count('#Right'),0);await click('right')
  // The menu button also closes its menu. Escape returns focus to it.
  await click('menu:Right');await click('menu:Right');assert.equal(await count('.menu'),0)
  await click('menu:Right');await p.keyboard.press('Escape');await focus(sel('menu:Right'))
  // Keep one panel on each side to check that mode switches restore the arrangement.
  await click('menu:Right');await click('move:Transcript')
 }else{
  assert.equal(await count('[draggable],[data-a^="menu:"]'),0)
  assert.deepEqual(await p.locator('.switch button').allInnerTexts(),['List','Note','Transcript','Speakers'])
  await area('Transcript');assert.ok(await p.isVisible('.quote'))
 }

 // Each mode owns its sidebar. Leaving and returning keeps its state.
 for(const k of ['Dictation','People','Calendar']){await go(k);await checkMode(k)}
 await go('Meetings')
 if(compact)assert.equal(await p.getAttribute(sel('area:Transcript'),'aria-pressed'),'true')
 else{
  assert.ok(await p.isVisible('#Left '+sel('panel:Transcript'))&&await p.isVisible('#Right '+sel('panel:Speakers')))
  await go('People');await click('left');await go('Calendar');assert.ok(await p.isVisible('.context'))
  await go('People');assert.equal(await count('.context'),0);await click('left')
  await go('Meetings')
 }
 await area('Main')
 assert.equal(await p.innerText('#note'),'Confirm dates');assert.ok(await p.isChecked('.task input'))

 // Transcript playback and speaker navigation.
 await area('Transcript');await p.locator('.quote').nth(1).click()
 await focus(sel('play'));assert.equal(await p.innerText('#position'),'14:19')
 await click('play');await p.clock.runFor(1200);await click('play')
 assert.notEqual(await p.innerText('#position'),'14:19')
 await area('Speakers')
 await p.locator('.support .item').nth(2).click()
 assert.match(await p.innerText('#Main h1'),/Alex Chen/);await focus('h1')
 // People sidebar: search, clear, select.
 await area('Context')
 await p.fill('#personSearch','sam');assert.equal(await count('#results button'),1)
 await click('person:3');if(compact)await focus('h1');else await focus(sel('person:3'))
 assert.match(await p.innerText('#Main h1'),/Sam Rivera/)
 assert.equal(await count('#Main .item'),3)
 await area('Context');assert.equal(await p.inputValue('#personSearch'),'sam')
 await p.fill('#personSearch','absent-987');await click('reset');await focus('#personSearch')
 assert.equal(await count('#results button'),4)
 // Calendar sidebar: choose a day, see its meetings, return to today.
 await go('Calendar');await area('Context');await click('day:21')
 assert.equal(await p.innerText('#Main h1'),'Monday 21 December');assert.equal(await count('#Main .item'),1)
 await area('Context');assert.equal(await p.getAttribute(sel('day:21'),'aria-pressed'),'true')
 await p.click('.month '+sel('day:18'));assert.equal(await count('#Main .item'),4)

 // Meeting search.
 await go('Meetings');await area('Context')
 for(const term of ['#android','Priya','emulator']){
  await p.fill('#search',term);assert.ok(await p.isVisible('#results '+sel('open:0')))
 }
 await go('Dictation');await go('Meetings');await area('Context')
 assert.equal(await p.inputValue('#search'),'emulator')
 await p.fill('#search','absent-987');await click('reset');await focus('#search')

 // Pill and recent dictations.
 const history=async()=>{await area('Context');const all=await p.locator('.phrase').allInnerTexts();await area('Main');return all}
 await go('Dictation');await area('Main');await p.fill('#practice','Draft')
 const original=await history()
 await click('voice');await focus(sel('voice'))
 assert.ok(await p.isVisible('.listening .level i'));await fits()
 await click('voice');await click('discard');await p.clock.runFor(1300)
 assert.equal(await p.inputValue('#practice'),'Draft')
 assert.deepEqual(await history(),original)
 assert.ok(await p.isVisible('.cancelled'))
 await click('theme');assert.ok(await p.isVisible('#app.light .pill'))
 await click('voice');await fits();await p.keyboard.press('Escape')
 await click('theme');await click('voice')

 // Start a recording, then dictate during it from any mode.
 await go('Calendar');await area('Main');await click('open:2');await p.fill('#title','Planning')
 await p.fill('#note','Keep this note');await click('start');await focus('#title')
 assert.equal(await count('.capture'),1)
 await area('Transcript')
 if(!compact)await p.focus('#results '+sel('open:0'))
 await p.clock.runFor(5000)
 if(!compact)await focus('#results '+sel('open:0'))
 assert.ok(await count('.quote')>=2)
 await area('Main');await click('capture')
 assert.equal(await count('.capture'),2);await fits()
 for(const k of ['Dictation','People','Calendar']){
  await go(k);await checkMode(k);assert.equal(await count('.capture'),2)
 }
 await go('Meetings');await click('capture');await focus('#note')
 assert.equal(await p.innerText('#note'),'Keep this note');assert.equal(await p.inputValue('#title'),'Planning')
 await area('Transcript');assert.equal(await p.locator('.quote').filter({hasText:'Dictation'}).count(),0)

 // Settings.
 await go('Settings');await p.fill('#filter','microphone')
 assert.equal(await count('#categories button'),1)
 await click('setting:Recording');if(phone)await click('back')
 await p.fill('#filter','')
 for(const k of ['Appearance','Reading','Recording','Meeting notes','Calendar','Obsidian','Models','Words','Templates','Shortcuts','Storage','Dictation']){
  await click('setting:'+k)
  assert.equal(await p.innerText('.detail h1'),k);await fits()
  if(!phone)assert.ok(await p.isVisible('#categories'))
  assert.ok(await p.locator('.detail input,.detail select').evaluateAll(es=>es.every(e=>e.labels.length)))
  if(k==='Appearance')await click('color:1')
  if(k==='Reading'){await p.selectOption('#Size','20');await p.selectOption('#Spacing','Loose')}
  if(k==='Calendar')await p.uncheck('#Schedule')
  if(k==='Dictation'){assert.equal(await p.isChecked('#include'),false);await p.check('#include')}
  if(phone)await click('back')
 }
 await click('exit');await click('pause')
 assert.equal(await p.getAttribute(sel('go:Meetings'),'aria-current'),'page')
 await go('Calendar');await area('Context');assert.equal(await count('.month'),0)
 await area('Main');assert.match(await p.innerText('#Main'),/Calendar is off/)
 await click('calendarSettings');await p.check('#Schedule');await go('Calendar')

 // Opt-in inclusion applies only while recording.
 await go('Dictation');assert.equal(await p.inputValue('#practice'),'Draft Can you send me the notes?')
 await click('voice');await click('pause');await go('Meetings');await area('Main');await click('capture')
 await area('Transcript')
 assert.equal(await p.locator('.quote').filter({hasText:'Dictation'}).count(),1)
 assert.ok(await p.$eval('.quote',e=>parseFloat(getComputedStyle(e).lineHeight)>parseFloat(getComputedStyle(e).fontSize)*1.7))
 await area('Main');await click('capture');await click('stop');await focus('#title')
 await p.keyboard.press('Escape');await focus('#title');assert.equal(await count(sel('cancel')),0)
 assert.equal(await p.innerText('#note'),'Keep this note');await player();await fits()
 await go('Dictation');await click('voice');await go('People');await click('capture');await focus('#practice');assert.ok(await p.isVisible('.pill.done'))
 const draft=await p.inputValue('#practice')
 assert.equal(draft,'Draft'+' Can you send me the notes?'.repeat(3))

 // Repeated Finish inserts once.
 await click('voice');await p.dblclick(sel('voice'));await p.clock.runFor(1300)
 assert.equal(await p.inputValue('#practice'),draft+' Can you send me the notes?');await focus('#practice')
 await area('Context');await click('reuse:0');await focus('#practice')
 let expected=draft+' Can you send me the notes?'.repeat(2)
 assert.equal(await p.inputValue('#practice'),expected)
 const entries=await history()
 await area('Context');await click('clear');assert.equal(await count('.phrase'),0)
 await click('undo');assert.deepEqual(await history(),entries)
 for(const destination of ['People','Calendar']){
  const previous=await history()
  await click('voice')
  if(destination==='People'){await p.keyboard.press('Enter');await p.keyboard.press('Enter')}
  else await p.dblclick(sel('voice'))
  assert.ok(await p.isVisible('.processing'))
  await go(destination);if(await count('h1'))await focus('h1')
  await p.clock.runFor(1300);if(await count('h1'))await focus('h1')
  assert.match(await p.innerText('#feedback'),/added/i)
  await go('Dictation')
  expected+=' Can you send me the notes?'
  assert.equal(await p.inputValue('#practice'),expected)
  assert.deepEqual((await history()).slice(1),previous)
 }

 // Escape cancels dictation without disturbing the field in use.
 await go('Meetings');await area('Context');await click('new');await focus('#title')
 await p.fill('#title','New draft');await click('start')
 for(const [field,selection,processing] of [
  ['#title','caret',false],['#title','caret',true],['#search','caret',false],['#search','caret',true],
  ['#personSearch','caret',false],['#practice','caret',true],['#practice','forward',false],['#practice','backward',true],
  ['#note','caret',false],['#note','forward',true],['#note','backward',false]
 ]){
  const name=[field,selection,processing].join(' ')
  await p.fill('#note','Note stays');await click('capture')
  if(field==='#search')await area('Context')
  if(field==='#personSearch'){await go('People');await area('Context')}
  if(field==='#practice')await go('Dictation')
  await p.fill(field,selection==='caret'?'Alpha bravo':'Alpha\nbravo')
  if(processing)await p.click(sel('capture'))
  await p.focus(field);await p.keyboard.press('Control+Home')
  for(let i=0;i<(selection==='backward'?7:1);i++)await p.keyboard.press('ArrowRight')
  if(selection!=='caret')for(let i=0;i<6;i++)await p.keyboard.press(selection==='forward'?'Shift+ArrowRight':'Shift+ArrowLeft')
  assert.ok(await p.isVisible(sel('cancel')),name)
  await p.keyboard.press('Escape');await focus(field);assert.equal(await count(sel('cancel')),0,name)
  // Extending right grows a forward selection and shrinks a backward one.
  if(selection!=='caret')await p.keyboard.press('Shift+ArrowRight')
  await p.keyboard.type('X')
  const value=field==='#note'?await p.innerText(field):await p.inputValue(field)
  assert.equal(value,{caret:'AXlpha bravo',forward:'AXavo',backward:'AlXravo'}[selection],name)
  if(field.endsWith('earch'))await p.fill(field,'')
  if(field==='#title')await p.fill(field,'New draft')
  await go('Meetings');await area('Main')
  if(field!=='#note')assert.equal(await p.innerText('#note'),'Note stays',name)
 }
 await p.fill('#note','A draft');await click('capture');await p.click(sel('capture'))
 await p.focus('#note');await p.keyboard.press('Home');await p.keyboard.press('ArrowRight')
 await p.clock.runFor(1300);await p.keyboard.type(' new')
 assert.equal(await p.innerText('#note'),'A new draft')

 // Crossing the compact breakpoint keeps the mode, focus, caret and text.
 await p.keyboard.press('Home')
 await p.setViewportSize({width:compact?1000:700,height});await focus('#note')
 await p.keyboard.type('X');assert.equal(await p.innerText('#note'),'XA new draft');await fits()
 await p.setViewportSize({width,height});await focus('#note')
 if(!compact){
  await p.setViewportSize({width:950,height});await fits()
  for(const k of ['Dictation','People','Calendar']){await go(k);await fits()}
  await go('Meetings');await p.setViewportSize({width,height})
 }
 await click('stop');await player()
 assert.equal(await p.inputValue('#title'),'New draft')
 assert.deepEqual(errors,[])
 await p.close();console.log(width,height,'passed')
}
;(async()=>{
 const browser=await chromium.launch({executablePath:process.env.CHROME_PATH||'C:/Program Files/Google/Chrome/Application/chrome.exe'})
 try{for(const [w,h] of [[1260,960],[728,780],[390,840],[320,680],[390,640]])await verify(browser,w,h)}
 finally{await browser.close()}
})().catch(e=>{console.error(e);process.exitCode=1})
