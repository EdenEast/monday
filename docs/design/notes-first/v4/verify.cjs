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
 await p.clock.install()
 await p.goto(pathToFileURL(join(__dirname,'index.html')).href)
 const compact=width<950,phone=width<=660
 const sel=a=>'[data-a="'+a+'"]'
 const click=a=>p.click(sel(a))
 const go=async k=>{
  await click('go:'+k)
  assert.equal(await p.getAttribute(sel('go:'+k),'aria-current'),'page')
 }
 const pane=async d=>{if(compact)await click('pane:'+d)}
 const focus=async s=>assert.ok(await p.isVisible(s+':focus'),s)
 const fits=async()=>assert.deepEqual(await p.evaluate(()=>Array.from(document.querySelectorAll('#app,.workspace,.capture,section,header,main,article,.card,footer')).filter(e=>e.scrollWidth>e.clientWidth+1).map(e=>e.className||e.tagName)),[])
 const player=async()=>{
  const f=await p.locator('#seek').boundingBox()
  assert.ok(f.width>20&&f.y+f.height<=height)
 }
 const drag=async(k,d)=>{
  await p.dragAndDrop(sel('tab:'+k),'#'+d)
  assert.ok(await p.isVisible('#'+d+' '+sel('tab:'+k)+'.on'))
 }
 await player();await fits()
 await p.fill('#note','Confirm dates')
 await p.locator('.task').first().click()
 if(!compact){
  await drag('Note','Left');await fits()
  await drag('Note','Right');await drag('Note','Centre')
  await click('toggle:Left');assert.ok(await p.isVisible('.ribbon'));await click('toggle:Left')
 }
 await click('menu:Centre');await click('move:Right')
 assert.equal(await p.innerText('#note'),'Confirm dates')
 await click('tab:Transcript');await click('tab:Note')
 await click('menu:Right');await click('close')
 await click('plus:Right');await click('add:Note')
 assert.equal(await p.innerText('#note'),'Confirm dates')
 await click('menu:Right');await click('layout')
 assert.ok(await p.isChecked('.task input'))
 await pane('Right')
 await p.locator('.quote').nth(1).click()
 await focus(sel('play'));assert.equal(await p.innerText('#position'),'14:19')
 await click('play');await p.clock.runFor(1200);await click('play')
 assert.notEqual(await p.innerText('#position'),'14:19')
 await pane('Right');await click('tab:Speakers');await p.locator('.scroll .item').first().click()
 await p.locator('[data-view=People] .item').first().click()
 await pane('Left')
 for(const term of ['#android','Priya','emulator']){
  await p.fill('#search',term);assert.ok(await p.isVisible('#results '+sel('open:0')))
 }
 await p.fill('#search','absent-987');await click('reset')
 await go('Dictation');await p.fill('#practice','Draft');await click('capture')
 await go('Calendar');await click('open:2');await p.fill('#title','Planning')
 await p.fill('#note','Keep this note');await click('start');await focus('#title')
 assert.equal(await p.locator('.capture').count(),1)
 await pane('Right');await click('tab:Transcript')
 if(!compact)await p.focus('#results '+sel('open:0'))
 await p.clock.runFor(5000)
 if(!compact)await focus('#results '+sel('open:0'))
 assert.ok(await p.locator('.quote').count()>=2)
 await pane('Centre');await click('capture')
 assert.equal(await p.locator('.capture').count(),2);await fits()
 if(!compact){await drag('Note','Left');await drag('Note','Centre')}
 await click('capture');await focus('#note')
 assert.equal(await p.innerText('#note'),'Keep this note')
 await pane('Right');assert.equal(await p.locator('.quote').filter({hasText:'Dictation'}).count(),0)
 await go('Settings')
 await p.fill('#filter','microphone')
 assert.equal(await p.locator('#categories button').count(),1)
 await click('setting:Recording')
 if(phone)await click('back')
 await p.fill('#filter','')
 for(const k of ['Appearance','Reading','Recording','Meeting notes','Calendar','Obsidian','Models','Words','Templates','Shortcuts','Storage','Dictation']){
  await click('setting:'+k)
  assert.equal(await p.innerText('.detail h1'),k);await fits()
  assert.ok(await p.locator('.detail input,.detail select').evaluateAll(es=>es.every(e=>e.labels.length)))
  if(k==='Appearance')await click('color:1')
  if(k==='Reading'){await p.selectOption('#Size','20');await p.selectOption('#Spacing','Loose')}
  if(k==='Calendar')await p.uncheck('#Schedule')
  if(k==='Dictation'){assert.equal(await p.isChecked('#include'),false);await p.check('#include')}
  if(phone)await click('back')
 }
 await click('exit');await click('pause');await go('Dictation')
 assert.equal(await p.inputValue('#practice'),'Draft Can you send me the notes?')
 await click('capture');await click('pause');await go('Meetings');await click('capture')
 await pane('Right')
 assert.equal(await p.locator('.quote').filter({hasText:'Dictation'}).count(),1)
 assert.equal(await p.$eval('.quote',e=>getComputedStyle(e).lineHeight),'40px')
 await pane('Centre');await click('capture');await click('stop');await focus('#title')
 assert.ok(await p.isVisible(sel('cancel')))
 await p.keyboard.press('Escape');await focus('#note')
 assert.equal(await p.innerText('#note'),'Keep this note');await player();await fits()
 await go('Dictation');await click('capture');await go('People');await click('capture');await focus('#practice')
 const draft=await p.inputValue('#practice')
 assert.equal(draft,'Draft'+' Can you send me the notes?'.repeat(3))
 await click('reuse:0');assert.ok((await p.inputValue('#practice')).startsWith(draft+' '))
 const history=p.locator('[data-view=Dictation] .item')
 const entries=await history.allInnerTexts()
 await click('clear');assert.equal(await history.count(),0)
 await click('undo');assert.deepEqual(await history.allInnerTexts(),entries)
 await pane('Left');await click('new');await focus('#title')
 await p.fill('#title','New draft');await click('start');await click('stop');await player()
 assert.equal(await p.inputValue('#title'),'New draft')
 assert.deepEqual(errors,[])
 await p.close();console.log(width,height,'passed')
}
;(async()=>{
 const browser=await chromium.launch({executablePath:process.env.CHROME_PATH||'C:/Program Files/Google/Chrome/Application/chrome.exe'})
 try{for(const [w,h] of [[1260,960],[728,780],[390,840],[320,680],[390,640]])await verify(browser,w,h)}
 finally{await browser.close()}
})().catch(e=>{console.error(e);process.exitCode=1})
