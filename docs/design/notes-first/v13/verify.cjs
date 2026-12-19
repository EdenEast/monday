// Small, sequential behaviour checks. One browser, one page at a time, no screenshots and a hard time limit.
const assert = require('node:assert/strict')
const {pathToFileURL} = require('node:url')
const {join} = require('node:path')
const {execFileSync} = require('node:child_process')
const {chromium} = require(process.env.PLAYWRIGHT_MODULE || 'D:/dev/workspace/app/monday/crates/monday/node_modules/playwright')

// Real touches, sent through Chrome's input pipeline. It decides what scrolls and what reaches the page.
async function gestures(browser,width,height){
 const context=await browser.newContext({viewport:{width,height},offline:true,isMobile:true,hasTouch:true,reducedMotion:'reduce'})
 const p=await context.newPage(),errors=[]
 p.setDefaultTimeout(2500)
 p.on('pageerror',e=>errors.push(e.message))
 p.on('request',r=>{if(!r.url().startsWith('file:'))errors.push(r.url())})
 p.on('console',m=>{if(['error','warning'].includes(m.type()))errors.push(m.text())})
 await p.goto(pathToFileURL(join(__dirname,'index.html')).href)
 const cdp=await context.newCDPSession(p)
 const touch=(type,...at)=>cdp.send('Input.dispatchTouchEvent',{type,touchPoints:at.map(([x,y],id)=>({x,y,id}))})
 // Six moves, like a short drag. "wait" holds the finger still first.
 const drag=async([x,y],dx,dy=0,wait=0)=>{
  await touch('touchStart',[x,y]);if(wait)await p.waitForTimeout(wait)
  for(let i=1;i<=6;i++)await touch('touchMove',[x+dx*i/6,y+dy*i/6])
  await touch('touchEnd')
 }
 // Named for the way the finger moves, not the panel it opens.
 const mid=[width/2,height/2],left=()=>drag(mid,-130),right=()=>drag(mid,130)
 const sel=a=>':not([inert] *)[data-a="'+a+'"]'
 const tap=a=>p.locator(sel(a)).first().tap()
 const where=()=>p.evaluate(()=>document.querySelector('.drawer')?'left':document.querySelector('.sheet')?'right':'note')
 const at=async(expected,name)=>assert.equal(await where(),expected,width+' '+name)
 const focused=()=>p.evaluate(()=>document.activeElement.dataset.a)
 const box=s=>p.locator(s).first().boundingBox()

 // While typing, every swipe is off, so checks of other reasons to ignore one must start here.
 const idle=async()=>assert.equal(await p.locator('.editing').count(),0)

 // As in Obsidian: swiping right pulls in the left sidebar, swiping left pulls in the right panel, one step at a time.
 assert.match(await p.innerText('.swipes'),/Swipe right for meetings, left for transcript/)
 await right();await at('left','right opens the left sidebar')
 assert.equal(await p.getAttribute('.drawer .context','aria-label'),'Meetings');assert.equal((await box('.drawer')).x,0);assert.equal(await focused(),'left')
 assert.equal(await p.locator('.swipes').count(),0,'hint goes once a swipe works')
 await right();await at('left','nothing beyond the left sidebar')
 await left();await at('note','left returns to the note');assert.equal(await focused(),'left')
 await left();await at('right','left opens the transcript')
 const panel=await box('.sheet');assert.ok(Math.abs(panel.x+panel.width-width)<1&&panel.y===0&&Math.abs(panel.height-height)<1&&panel.x>=24);assert.equal(await focused(),'area:Transcript')
 await left();await at('right','nothing beyond the right panel')
 await right();await at('note','right returns to the note');assert.equal(await focused(),'area:Transcript')
 await left();await at('right','open for Escape');await p.keyboard.press('Escape');await at('note','Escape closes')
 await left();await at('right','open for tapping');await p.touchscreen.tap(8,height/2);await at('note','tapping the dimmed note closes')
 await left();await tap('area:Speakers');await p.locator('.sheet '+sel('area:Main')).tap();await at('note','Close button closes')

 // A long swipe from a bar, which cannot scroll, is not the browser's Back.
 await drag([30,height-30],width-40);await p.waitForTimeout(300);await at('left','long swipe from the modes');await left();await at('note','and back')

 // Short, vertical and diagonal movements, and taps, are not swipes.
 for(const way of [-1,1]){
  await drag(mid,40*way);await at('note','short drag')
  await drag(mid,90*way,-100);await at('note','diagonal drag')
 }
 // Chrome uses the first tap during a moving scroll to stop it, so let it settle.
 await p.waitForTimeout(700)
 await p.fill('#note',Array.from({length:30},(_,i)=>'Line '+i).join('\n'));await tap('done');await idle()
 await p.evaluate(()=>{document.querySelector('#Main main').scrollTop=0})
 await drag(mid,0,-150);await at('note','vertical drag')
 await p.waitForFunction(()=>document.querySelector('#Main main').scrollTop>60,null,{polling:50})
 // A scroll that later turns sideways is still a scroll.
 await touch('touchStart',mid);await touch('touchMove',[mid[0],mid[1]+30]);await touch('touchMove',[mid[0],mid[1]+60]);await touch('touchMove',[mid[0]-140,mid[1]+60]);await touch('touchEnd')
 await at('note','scroll then sideways')
 await touch('touchStart',mid,[mid[0]+40,mid[1]+40]);await touch('touchMove',[mid[0]-130,mid[1]],[mid[0]-90,mid[1]+40]);await touch('touchEnd');await at('note','two fingers')

 // Selecting text: holding first, or any existing selection, leaves the swipe out of it.
 await p.evaluate(()=>{document.querySelector('#Main main').scrollTop=0});await p.waitForTimeout(100)
 await idle()
 const text=await box('.prose p')
 for(const dx of [-130,130]){await drag([text.x+150,text.y+12],dx,0,700);await at('note','hold then drag');await p.evaluate(()=>getSelection().removeAllRanges())}
 await p.evaluate(()=>getSelection().selectAllChildren(document.querySelector('.prose p')))
 const chosen=await p.evaluate(()=>getSelection().toString())
 assert.ok(chosen.length>20);for(const swipe of [left,right]){await swipe();await at('note','text selected')};assert.equal(await p.evaluate(()=>getSelection().toString()),chosen)
 await p.evaluate(()=>getSelection().removeAllRanges())

 // The playback slider moves and nothing else does.
 const seek=await box('#seek'),before=await p.inputValue('#seek')
 await drag([seek.x+seek.width*.3,seek.y+seek.height/2],seek.width*.5);await at('note','slider')
 const later=+await p.inputValue('#seek');assert.ok(later>+before,'slider moved')
 await drag([seek.x+seek.width*.8,seek.y+seek.height/2],-seek.width*.5);await at('note','slider back');assert.ok(+await p.inputValue('#seek')<later,'slider moved back')

 // Typing: sideways movement in the note or around it keeps the caret and text.
 await p.evaluate(()=>document.querySelector('#note').scrollIntoView({block:'center'}));await p.locator('#note').tap()
 await p.keyboard.type('Typed ');const typed=await p.innerText('#note'),note=await box('#note')
 for(const dx of [-130,130]){await drag([width/2,note.y+20],dx);await at('note','typing')}
 assert.equal(await p.evaluate(()=>document.activeElement.id),'note')
 assert.equal(await p.innerText('#note'),typed);assert.match(typed,/Typed /);await tap('done')

 // Below the note, its header resizes it. Sideways drags there do nothing, and a swipe on the note still closes it.
 await left();await tap('below');const half=(await box('.sheet')).height,grab=await box('.grab')
 await drag([grab.x+grab.width/2,grab.y+6],130);await at('right','sideways on the sheet header')
 await drag([grab.x+grab.width/2,grab.y+6],0,-50);assert.ok(Math.abs((await box('.sheet')).height-half)<2);await at('right','resize')
 await drag([width/2,height*.3],130);await at('note','swipe closes the sheet')

 // Other modes have their own left sidebar, never a meeting list, and say so when there is no right panel.
 for(const [k,own] of [['Dictation','.phrase'],['People','#personSearch'],['Calendar','.month']]){
  await tap('go:'+k);await drag([width/2,height*.6],-130);await at('note',k+' has no right panel')
  assert.equal(await p.innerText('#feedback'),k+' has no right panel')
  await drag([width/2,height*.6],130);await at('left',k+' sidebar');assert.ok(await p.locator('.drawer '+own).first().isVisible())
  assert.equal(await p.locator('#search,.drawer [data-a^="open:"]').count(),0,k+' shows no meeting list')
  await left();await at('note',k+' return')
 }
 // A row that scrolls sideways keeps its own movement.
 await tap('go:People');const faces=await box('.faces');await drag([width/2,faces.y+30],130);await at('note','people row')
 // A meeting without a recording has no transcript yet, so the right panel is Speakers.
 await tap('go:Calendar');await tap('open:2');await left();assert.equal(await p.getAttribute('.sheet','data-area'),'Speakers');await right();await at('note','speakers return')
 // In Settings, right goes from a page back to the list.
 await tap('left');await tap('go:Settings');await tap('setting:Storage');await left();assert.equal(await p.innerText('.detail h1'),'Storage')
 await right();assert.ok(await p.locator('#categories').isVisible());assert.equal(await p.locator('.detail').count(),0)
 assert.deepEqual(errors,[]);await context.close();console.log(width,height,'gestures passed')
}

// The desktop must be V11's: same markup, positions and colours in every mode and theme. Touch swipes do nothing there.
async function sameDesktop(browser,width,height){
 const seen=[]
 for(const version of ['v11','v13']){
  const context=await browser.newContext({viewport:{width,height},offline:true,hasTouch:true,reducedMotion:'reduce'}),p=await context.newPage()
  await p.clock.install();await p.goto(pathToFileURL(join(__dirname,'..',version,'index.html')).href)
  const state=()=>p.evaluate(()=>[document.querySelector('#app').outerHTML,...[...document.querySelectorAll('#app *')].map(e=>{const r=e.getBoundingClientRect(),c=getComputedStyle(e);return [e.tagName,r.x,r.y,r.width,r.height,c.color,c.backgroundColor,c.touchAction].join()})].join('\n'))
  const set=[]
  for(const theme of ['dark','light']){
   for(const k of ['Meetings','Dictation','People','Calendar','Settings']){await p.click('.ribbon [data-a="go:'+k+'"]');set.push(await state())}
   await p.click('.ribbon [data-a="go:Meetings"]')
   if(theme==='dark')await p.click('.ribbon [data-a=theme]')
  }
  const before=await state()
  // Longer drags reach Chrome's own Back gesture, in V11 too.
  const cdp=await context.newCDPSession(p),touch=(type,...touchPoints)=>cdp.send('Input.dispatchTouchEvent',{type,touchPoints}),x=width/2
  for(const dx of [-100,100]){await touch('touchStart',{x,y:500});await touch('touchMove',{x:x+dx/2,y:500});await touch('touchMove',{x:x+dx,y:500});await touch('touchEnd')}
  assert.equal(await state(),before,'desktop swipe changed something')
  seen.push(set);await context.close()
 }
 assert.ok(seen[0][0].length>5000);seen[0].forEach((s,i)=>assert.ok(s===seen[1][i],width+' desktop screen '+i+' differs from V11'))
 console.log(width,height,'desktop matches V11, both themes')
}

// The compact desktop on its own terms: where things are, what can be reached, and the keyboard, in both themes.
async function compactDesktop(browser,width,height){
 const context=await browser.newContext({viewport:{width,height},offline:true,hasTouch:true,reducedMotion:'reduce'}),p=await context.newPage(),errors=[]
 p.setDefaultTimeout(2500);p.on('pageerror',e=>errors.push(e.message))
 await p.clock.install();await p.goto(pathToFileURL(join(__dirname,'index.html')).href)
 const areas={Meetings:['Context','Main','Transcript','Speakers'],Dictation:['Context','Main'],People:['Context','Main'],Calendar:['Context','Main']}
 const measure=async name=>{
  const r=await p.evaluate(()=>{
   const box=s=>{const r=document.querySelector(s)?.getBoundingClientRect();return r&&[r.left,r.top,r.right,r.bottom].map(Math.round)}
   // WCAG contrast of text against the nearest solid background.
   const rgb=c=>{const x=document.createElement('canvas').getContext('2d');x.fillStyle=c;x.fillRect(0,0,1,1);return [...x.getImageData(0,0,1,1).data]}
   const lum=c=>{const [r,g,b]=c.map(v=>(v/=255)<=.04045?v/12.92:((v+.055)/1.055)**2.4);return .2126*r+.7152*g+.0722*b}
   const ground=e=>{for(;e;e=e.parentElement){const c=rgb(getComputedStyle(e).backgroundColor);if(c[3]===255)return c}return [0,0,0]}
   const bad=[]
   for(const e of document.querySelectorAll('#app *'))if(e.scrollWidth>e.clientWidth+1&&!/auto|hidden|clip/.test(getComputedStyle(e).overflowX)&&getComputedStyle(e).display!=='inline'&&e.clientWidth)bad.push('overflow '+(e.className||e.tagName))
   for(const b of document.querySelectorAll('#app button')){
    if(!b.checkVisibility())continue
    const r=b.getBoundingClientRect(),scroller=b.closest('main,.scroll')?.getBoundingClientRect()
    if(r.left<0||r.right>innerWidth)bad.push('outside '+b.dataset.a)
    // 24 px is the WCAG minimum for a mouse target.
    if(r.width<24||r.height<24)bad.push('small '+b.dataset.a+' '+r.width+'x'+r.height)
    const y=r.y+r.height/2
    if(scroller&&(y<scroller.top||y>scroller.bottom))continue
    if(!b.contains(document.elementFromPoint(r.x+r.width/2,y)))bad.push('covered '+b.dataset.a)
    const [l,m]=[lum(rgb(getComputedStyle(b).color).slice(0,3)),lum(ground(b).slice(0,3))]
    if((Math.max(l,m)+.05)/(Math.min(l,m)+.05)<(b.innerText.trim()?4.5:3))bad.push('contrast '+b.dataset.a)
   }
   return {bad,ribbon:box('.ribbon'),strip:box('.switch'),body:box('#stage>:last-child'),options:box('.options'),status:box('.status'),
    boxes:[...document.querySelectorAll('#app *')].filter(e=>!e.closest('svg')).map(e=>{const r=e.getBoundingClientRect();return [r.x,r.y,r.width,r.height].join()}).join('|')}
  })
  assert.deepEqual(r.bad,[],name);return r
 }
 const seen={},app=()=>p.evaluate(()=>document.activeElement.dataset.a||document.activeElement.tagName)
 for(const theme of ['dark','light']){
  assert.equal(await p.locator('#app.light').count(),+(theme==='light'))
  assert.equal(await p.locator('.phone,.screen,.dock,.drawer,.sheet,.swipes,#Left,#Right,[draggable]').count(),0,'neither the phone nor the wide layout')
  for(const mode in areas){
   // The keyboard alone reaches each mode and area, and focus stays on the control used.
   await p.focus('.ribbon [data-a="go:'+mode+'"]');await p.keyboard.press('Enter')
   assert.deepEqual(await p.locator('.switch button').evaluateAll(es=>es.map(e=>e.dataset.a)),areas[mode].map(k=>'area:'+k))
   for(const k of areas[mode]){
    const name=[theme,mode,k].join(' ')
    await p.focus('.switch [data-a="area:'+k+'"]');await p.keyboard.press('Enter');assert.equal(await app(),'area:'+k,name)
    assert.deepEqual(await p.locator('.switch [aria-pressed=true]').evaluateAll(es=>es.map(e=>e.dataset.a)),['area:'+k],name)
    assert.deepEqual(await p.locator('#stage>[data-area]').evaluateAll(es=>es.map(e=>e.dataset.area)),[k],name+' shows one area')
    const r=await measure(name)
    // Ribbon on the left, switch across the top, one area filling everything else down to the status line.
    assert.deepEqual([r.ribbon[0],r.ribbon[1],r.ribbon[3]],[0,0,r.status[1]],name);assert.deepEqual(r.strip.slice(0,3),[r.ribbon[2],0,width],name)
    assert.deepEqual(r.body,[r.ribbon[2],r.strip[3],width,r.status[1]],name);assert.deepEqual([r.status[2],r.status[3]],[width,height],name)
    if(theme==='dark')seen[name.slice(5)]=r.boxes;else assert.equal(r.boxes,seen[name.slice(6)],name+' is laid out as in dark')
   }
  }
  // Settings shows its list and page together. Escape returns to the mode.
  await p.focus('.ribbon [data-a="go:Settings"]');await p.keyboard.press('Enter')
  const r=await measure(theme+' Settings');assert.deepEqual(r.options,[r.ribbon[2],0,width,r.status[1]]);assert.ok(await p.isVisible('#categories')&&await p.isVisible('.detail h1'))
  await p.keyboard.press('Escape');assert.equal(await p.getAttribute('#Main','aria-label'),'Calendar');assert.equal(await app(),'H1')
  // Tab goes from the ribbon to the area switch, then into the area.
  await p.focus('.ribbon [data-a="go:Settings"]');await p.keyboard.press('Tab');assert.equal(await app(),'area:Context')
  await p.keyboard.press('Tab');await p.keyboard.press('Tab');assert.equal(await app(),'open:0')
  await p.click('.ribbon [data-a="go:Meetings"]')
  if(theme==='dark')await p.click('.ribbon [data-a=theme]')
 }
 assert.deepEqual(errors,[]);await context.close();console.log(width,height,'compact layout and keys passed, both themes')
}

// A phone on its side keeps the phone layout: modes at the bottom, swipes, and the right panel beside the note.
async function landscape(browser,width,height,safe){
 const context=await browser.newContext({viewport:{width,height},offline:true,isMobile:true,hasTouch:true,reducedMotion:'reduce'}),p=await context.newPage(),errors=[]
 p.setDefaultTimeout(2500);p.on('pageerror',e=>errors.push(e.message))
 await p.goto(pathToFileURL(join(__dirname,'index.html')).href)
 await p.evaluate(i=>{for(const k in i)document.documentElement.style.setProperty('--safe-'+k,i[k]+'px')},safe)
 const cdp=await context.newCDPSession(p),touch=(type,...touchPoints)=>cdp.send('Input.dispatchTouchEvent',{type,touchPoints})
 const swipe=async(dx,x=width/4,y=height/2)=>{await touch('touchStart',{x,y});for(let i=1;i<=6;i++)await touch('touchMove',{x:x+dx*i/6,y});await touch('touchEnd')}
 const tap=a=>p.locator(':not([inert] *)[data-a="'+a+'"]').first().tap(),count=s=>p.locator(s).count()
 const box=async s=>{const b=await p.locator(s).first().boundingBox();return {...b,right:b.x+b.width,bottom:b.y+b.height}}
 const near=(a,b,name)=>assert.ok(Math.abs(a-b)<=1,width+' '+name+': '+a+' not '+b)
 const inSafe=async(selector,name)=>{for(const b of await p.locator(selector).locator('visible=true').all()){const r=await b.boundingBox();assert.ok(r.x>=safe.left-.5&&r.x+r.width<=width-safe.right+.5&&r.y+r.height<=height-safe.bottom+.5,width+' '+name)}}
 for(const theme of ['dark','light']){
  assert.ok(await count('#app.phone')&&!await count('.ribbon,.switch,.workspace'),width+' is a phone');assert.equal(await count('#app.light'),+(theme==='light'))
  assert.deepEqual(await p.locator('.modes button').allInnerTexts(),['Meetings','Dictation','People','Calendar'])
  near((await box('.dock')).bottom,height,'modes at the bottom');await inSafe('.bar button,.modes button,.acc button','bars')
  await swipe(130);const drawer=await box('.drawer');assert.equal(drawer.x,0);assert.ok(drawer.right<width/2+1);await inSafe('.drawer button:not(#results *)','drawer')
  await swipe(-130);assert.equal(await count('.drawer,.sheet'),0)
  await swipe(-130,width/2);assert.equal(await p.getAttribute('.sheet','data-area'),'Transcript')
  const beside=async name=>{
   const [sheet,note,modes]=[await box('.sheet'),await box('#Main'),await box('.modes')]
   near(sheet.right,width,name+' panel');near(sheet.y,0,name+' panel');near(sheet.bottom,height,name+' panel')
   near(note.right,sheet.x,name+' note ends at the panel');near(note.x,0,name+' note');assert.ok(modes.right<=sheet.x+1&&!await p.locator('#Main').evaluate(e=>e.inert),name)
   // Both positions look the same here, so there is no control to move the panel.
   assert.deepEqual(await p.locator('.grab button').evaluateAll(es=>es.map(e=>e.dataset.a)),['area:Transcript','area:Speakers','area:Main'],name);await inSafe('.sheet button:not(.quote)',name)
  }
  await beside('opened');await swipe(130);assert.equal(await count('.sheet'),0,'swipe closes')
  // Below the note upright, beside it sideways, and below again. Focus is never lost with the control.
  await swipe(-130,width/2);await p.setViewportSize({width:height,height:width});await p.waitForSelector('[data-a=below]')
  await tap('below');assert.equal(await p.evaluate(()=>document.activeElement.dataset.a),'below')
  await p.setViewportSize({width,height});await p.waitForFunction(()=>!document.querySelector('[data-a=below]'),null,{polling:50})
  await beside('after turning');assert.equal(await p.evaluate(()=>document.activeElement.dataset.a),'area:Main')
  await p.setViewportSize({width:height,height:width});await p.waitForSelector('[data-a=below]');near((await box('.sheet')).right,height,'full width sheet');assert.ok((await box('.sheet')).y>100,'still below')
  await p.setViewportSize({width,height});await p.waitForFunction(()=>!document.querySelector('[data-a=below]'),null,{polling:50});await tap('area:Main')
  await tap('go:Calendar');await swipe(-130);assert.equal(await count('.sheet,.drawer'),0);await swipe(130);assert.ok(await count('.drawer .month'));await tap('go:Settings')
  assert.equal(await count('.detail'),0,'settings start at the list');await tap('exit');await tap('go:Meetings')
  if(theme==='dark'){await tap('left');await tap('theme');await tap('left')}
 }
 assert.deepEqual(errors,[]);await context.close();console.log(width,height,'landscape passed, both themes')
}

// What counts as a phone. The screen can be larger than the window, as with a tablet's keyboard open.
async function classify(browser){
 for(const [w,h,touch,screen,expected] of [[956,440,true,[956,440],'phone'],[956,200,true,[956,440],'phone'],[844,390,true,[844,390],'phone'],
  [956,440,false,[1920,1080],'wide'],[728,780,false,[1920,1080],'compact'],[728,780,true,[1280,800],'compact'],[1280,450,true,[1280,800],'wide'],[1260,960,false,[1920,1080],'wide']]){
  const context=await browser.newContext({viewport:{width:w,height:h},screen:{width:screen[0],height:screen[1]},offline:true,isMobile:touch,hasTouch:touch}),p=await context.newPage()
  await p.goto(pathToFileURL(join(__dirname,'index.html')).href)
  assert.equal(await p.evaluate(()=>document.querySelector('#app.phone')?'phone':document.querySelector('.switch')?'compact':'wide'),expected,[w,h,touch,screen].join(' '));await context.close()
 }
 console.log('layout choice passed')
}

// The desktop flows from V9, unchanged.
async function desktop(browser,width,height){
 const p=await browser.newPage({viewport:{width,height},offline:true})
 const errors=[]
 p.setDefaultTimeout(2500)
 p.on('pageerror',e=>{errors.push(e.message);console.error(e.message)})
 p.on('request',r=>{if(!r.url().startsWith('file:'))errors.push(r.url())})
 p.on('console',m=>{if(['error','warning'].includes(m.type()))errors.push(m.text())})
 await p.clock.install()
 await p.goto(pathToFileURL(join(__dirname,'index.html')).href)
 const compact=width<950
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
 await click('setting:Recording')
 await p.fill('#filter','')
 for(const k of ['Appearance','Reading','Recording','Meeting notes','Calendar','Obsidian','Models','Words','Templates','Shortcuts','Storage','Dictation']){
  await click('setting:'+k)
  assert.equal(await p.innerText('.detail h1'),k);await fits()
  assert.ok(await p.isVisible('#categories'))
  assert.ok(await p.locator('.detail input,.detail select').evaluateAll(es=>es.every(e=>e.labels.length)))
  if(k==='Appearance')await click('color:1')
  if(k==='Reading'){await p.selectOption('#Size','20');await p.selectOption('#Spacing','Loose')}
  if(k==='Calendar')await p.uncheck('#Schedule')
  if(k==='Dictation'){assert.equal(await p.isChecked('#include'),false);await p.check('#include')}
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
 await p.close();console.log(width,height,'desktop passed')
}

async function mobile(browser,width,height,insets){
 const context=await browser.newContext({viewport:{width,height},offline:true,isMobile:true,hasTouch:true,reducedMotion:'reduce'})
 const p=await context.newPage(),errors=[]
 p.setDefaultTimeout(2500)
 p.on('pageerror',e=>errors.push(e.message))
 p.on('request',r=>{if(!r.url().startsWith('file:'))errors.push(r.url())})
 p.on('console',m=>{if(['error','warning'].includes(m.type()))errors.push(m.text())})
 await p.clock.install()
 await p.goto(pathToFileURL(join(__dirname,'index.html')).href)
 await p.evaluate(i=>{for(const k in i)document.documentElement.style.setProperty('--safe-'+k,i[k]+'px')},insets)
 const side=width>height
 const sel=a=>'[data-a="'+a+'"]'
 const live=a=>p.locator(':not([inert] *)'+sel(a))
 const tap=a=>live(a).first().tap()
 const count=s=>p.locator(s).count()
 const seen=s=>p.locator(s).first().isVisible()
 const focus=async s=>assert.ok(await p.evaluate(s=>document.activeElement.matches(s),s),'focus '+s)
 const label=()=>p.getAttribute('#Main','aria-label')
 // Every screen must fit, avoid the safe areas, and keep its controls large and tappable.
 const check=async name=>{
  const bad=await p.evaluate(({insets})=>{
   const out=[],W=innerWidth,H=innerHeight
   for(const e of document.querySelectorAll('#app,.screen,.capture,.bar,main,article,.dock,.modes,.acc,.sheet,.drawer,.context,.scroll,.month,.days,.mail,.card,.options'))
    if(e.scrollWidth>e.clientWidth+1)out.push('overflow '+(e.className||e.tagName))
   const fixed='.bar,.dock,.capture,.grab,.sheet footer,.drawer header,.drawer>footer,.categories>.row,.detail header'
   for(const b of document.querySelectorAll('#app button')){
    if(b.closest('[inert]')||!b.checkVisibility())continue
    const r=b.getBoundingClientRect(),n=b.dataset.a
    const small=b.closest('.month,.days')?39:43.5
    if(r.width<small||r.height<43.5)out.push('small '+n+' '+Math.round(r.width)+'x'+Math.round(r.height))
    if(!b.closest(fixed)||b.closest('.quiet'))continue
    if(r.left<(insets.left||0)-.5||r.right>W-(insets.right||0)+.5||r.top<(insets.top||0)-.5||r.bottom>H-(insets.bottom||0)+.5)out.push('unsafe '+n)
    const hit=document.elementFromPoint(r.x+r.width/2,r.y+r.height/2)
    if(!b.contains(hit))out.push('covered '+n)
   }
   return out
  },{insets})
  assert.deepEqual(bad,[],name)
 }
 await check('review')
 assert.equal(await count('.ribbon,.switch,[draggable]'),0)
 assert.deepEqual(await p.locator('.modes button').allInnerTexts(),['Meetings','Dictation','People','Calendar'])

 // Edits used later to prove that nothing is lost.
 await p.locator('.task').first().tap()
 await p.locator('#note').tap()
 assert.ok(await seen('.tools')&&!await seen('.modes'));await check('typing a note')
 await p.fill('#note','First line\nSecond line')
 await p.keyboard.press('Control+End')
 await tap('format:task');await focus('#note');await p.keyboard.type('!')
 assert.equal(await p.innerText('#note'),'First line\n- [ ] Second line!')
 await tap('format:task');await tap('format:list');await p.keyboard.type('?')
 assert.equal(await p.innerText('#note'),'First line\n- Second line!?')
 await tap('format:bold');await p.keyboard.type('now')
 const note='First line\n- Second line!?**now**'
 assert.equal(await p.innerText('#note'),note)
 // A shorter window stands in for the keyboard. The caret and toolbar must stay visible.
 if(!side){
  await p.setViewportSize({width,height:height-250})
  await p.waitForFunction(()=>getSelection().getRangeAt(0).getClientRects()[0]?.bottom<=document.querySelector('.dock').getBoundingClientRect().top,null,{polling:50})
  await focus('#note');await check('keyboard open')
  await p.setViewportSize({width,height})
 }
 await tap('done');await focus('h1');assert.ok(await seen('.modes'));assert.equal(await p.innerText('#note'),note)

 // Reading down hides both bars. Scrolling up, or a tap, restores them.
 await p.fill('#note',Array.from({length:40},(_,i)=>'Line '+i).join('\n'));await tap('done')
 const scroll=y=>p.evaluate(async y=>{const m=document.querySelector('#Main main');m.scrollTop=y;m.dispatchEvent(new Event('scroll'))},y)
 await scroll(0);await scroll(300)
 assert.ok(await seen('.quiet'));await check('reading')
 assert.ok((await p.locator('.dock').boundingBox()).y>=height)
 await scroll(250);assert.equal(await count('.quiet'),0)
 assert.equal(await p.innerText('#where'),'Roadmap sync')
 await scroll(500);assert.ok(await seen('.quiet'));await p.touchscreen.tap(width/2,height/2);assert.equal(await count('.quiet'),0)
 await p.fill('#note',note);await tap('done')

 // Drawer: opens from the same button, holds focus, and closes by button, scrim and Escape. Swipes have their own check.
 await tap('left');await check('drawer');await focus('.drawer '+sel('left'))
 assert.ok(await p.evaluate(()=>document.querySelector('#Main').inert&&document.querySelector('.dock').inert))
 await tap('left');await focus('.bar '+sel('left'));assert.equal(await count('.drawer'),0)
 await tap('left');await p.touchscreen.tap(width-8,height/2);assert.equal(await count('.drawer'),0)
 await tap('left');await p.keyboard.press('Escape');assert.equal(await count('.drawer'),0)
 await tap('left');await p.fill('#search','emulator');assert.equal(await count('#results button'),1)
 await p.fill('#search','');await tap('open:1');await focus('h1')
 assert.equal(await p.inputValue('#title'),'Weekly design crit');assert.equal(await count('.drawer'),0)
 await tap('left');await tap('open:0')
 assert.equal(await p.innerText('#note'),note);assert.ok(await p.isChecked('.task input'))

 // Right panel: it seeks and plays, moves below the note and back, resizes there, and closes.
 await tap('area:Transcript');await check('right panel')
 await live('seek:859').tap();await focus(sel('seek:859'));assert.equal(await p.innerText('#position'),'14:19')
 await tap('play');await p.clock.runFor(1100);assert.notEqual(await p.innerText('#position'),'14:19');await tap('play')
 if(!side){
  const tallness=async()=>(await p.locator('.sheet').boundingBox()).height
  const full=await tallness();await tap('below');await focus(sel('below'));await check('sheet');assert.ok(!await p.evaluate(()=>document.querySelector('#Main').inert))
  const half=await tallness();assert.ok(full>half+80)
  await tap('below');await check('right panel again');assert.equal(await tallness(),full);await tap('below')
  const drag=async by=>{
   const b=await p.locator('.grab').boundingBox(),x=b.x+b.width*.66,y=b.y+10
   await p.mouse.move(x,y);await p.mouse.down();await p.mouse.move(x,y+by/2);await p.mouse.move(x,y+by);await p.mouse.up()
  }
  await drag(-30);assert.ok(Math.abs(await tallness()-half)<2,'small drag settles back')
  await drag(-height*.35);assert.equal(await tallness(),full,'drag up makes the right panel');await tap('below')
  await drag(height*.4);assert.equal(await count('.sheet'),0,'drag closed')
 }else await tap('area:Main')
 await focus('.acc '+sel('area:Transcript'))

 // Typing puts the sheet aside, and Done brings it back.
 await tap('area:Transcript');if(!side)await tap('below');await p.locator('#note').tap();assert.ok(!await seen('.sheet'));await check('typing beside a sheet')
 await p.evaluate(()=>{const m=document.querySelector('#Main main');m.scrollTop=m.scrollHeight})
 const end=await p.locator('#note').boundingBox();assert.ok(end.y+end.height<=(await p.locator('.dock').boundingBox()).y,'note end under toolbar')
 await tap('done');assert.ok(await seen('.sheet'));await tap('area:Main')

 // Back hierarchy: meeting, speaker, another meeting, then back the same way.
 // Each meeting keeps its own playback position, within its own length, and nothing starts playing.
 const seek=s=>p.locator(':not([inert] *)#seek').evaluate((e,s)=>{e.value=s;e.dispatchEvent(new Event('input',{bubbles:true}))},s)
 const playback=async(time,line,name)=>{
  await p.clock.runFor(2100)
  assert.equal(await p.innerText('#position'),time,name);assert.ok(await live('play').first().getAttribute('title')==='Play recording',name+' is paused')
  assert.ok(+await p.inputValue('#seek')<=+await p.getAttribute('#seek','max'))
  if(line)assert.deepEqual(await p.locator('.quote.on').evaluateAll(es=>es.map(e=>e.dataset.a)),[line],name+' quote')
 }
 await tap('area:Transcript');await live('seek:903').tap();await tap('area:Speakers');await tap('person:1')
 assert.equal(await label(),'People');await focus('h1');await check('person')
 await tap('open:3');assert.equal(await p.inputValue('#title'),'Product planning');await playback('00:00','','linked meeting starts again')
 await seek(3000);await tap('play');await p.clock.runFor(1100);assert.equal(await p.innerText('#position'),'50:01')
 assert.match(await p.innerText(sel('return')),/Priya Shah/);await tap('return')
 assert.equal(await p.innerText('#Main h1'),'Priya Shah');await tap('return')
 assert.equal(await p.inputValue('#title'),'Roadmap sync');assert.ok(await seen('.sheet '+sel('person:1')))
 await playback('15:03','','Back to Roadmap');await tap('area:Transcript');await playback('15:03','seek:903','Back to Roadmap')
 assert.equal(await count(sel('return')),0);await tap('area:Main')
 // From 50 minutes in, through a person, to a 28 minute meeting and back.
 await tap('left');await tap('open:3');await seek(3000);await tap('area:Transcript');await tap('area:Speakers');await tap('person:3');await tap('open:1')
 await playback('00:00','','28 minute meeting');await seek(600);await tap('return');await tap('return')
 await playback('50:00','','Back to Product planning');await tap('area:Main')
 await tap('left');await tap('open:1');await tap('area:Transcript');await tap('area:Speakers');await tap('person:3');await tap('open:3');await seek(3000);await tap('return');await tap('return')
 assert.equal(await p.inputValue('#title'),'Weekly design crit');await playback('00:00','','28 minute meeting after a longer one');await tap('area:Main')
 await tap('left');await tap('open:0')

 // Each mode has its own drawer. Only Meetings may show meeting lists and supporting panels.
 const own={Dictation:sel('reuse:0'),People:'#personSearch',Calendar:'.month'}
 for(const k in own){
  await tap('go:'+k);assert.equal(await label(),k);await check(k)
  assert.equal(await p.locator('.modes [aria-current=page]').innerText(),k)
  for(const s of ['.sheet','.quote','#title',sel('area:Transcript'),sel('new')])assert.equal(await count(s),0,k+' shows '+s)
  await tap('left');assert.ok(await seen('.drawer '+own[k]));await check(k+' drawer')
  for(const s of ['#search',sel('new'),'.drawer '+sel('open:0')])assert.equal(await count(s),0,k+' drawer shows '+s)
  await tap('left')
 }
 await tap('week:7');await tap('day:21');assert.match(await p.innerText('#Main h1'),/^Monday 21/);await focus(sel('day:21'))
 await tap('week:-7');assert.match(await p.innerText('#Main h1'),/^Monday 14/)
 await tap('week:-7');await tap('week:-7');assert.match(await p.innerText('#Main h1'),/^Tuesday 1 /);await check('first week')
 for(let i=0;i<5;i++)await tap('week:7')
 assert.match(await p.innerText('#Main h1'),/^Thursday 31/);await check('last week')
 await tap('left');await live('day:18').first().tap();assert.match(await p.innerText('#Main h1'),/^Friday 18/)
 await tap('go:People');await tap('person:3');assert.equal(await p.innerText('#Main h1'),'Sam Rivera')

 // Pill: floats above the host draft and the keyboard, and keeps the draft's caret.
 await tap('go:Dictation');await p.locator('#practice').tap();await p.keyboard.type('Hello');await check('typing a draft')
 assert.ok(await seen('.dock>.pill')&&!await seen('.modes'))
 await tap('voice');await focus('#practice');await check('listening');await p.keyboard.press('Home');await p.keyboard.type('>')
 await tap('discard');await focus('#practice');await p.keyboard.type('>')
 assert.equal(await p.inputValue('#practice'),'>>Hello')
 await tap('done');await tap('voice');await focus('.listening '+sel('voice'))
 await tap('voice');await live('voice').first().tap({force:true});assert.ok(await seen('.processing'));await check('writing')
 await p.clock.runFor(1300);assert.equal(await p.inputValue('#practice'),'>>Hello Can you send me the notes?')
 assert.ok(await seen('.modes'),'finishing does not open the keyboard');assert.match(await p.innerText('#feedback'),/added/)
 await p.clock.runFor(3000);assert.equal(await p.innerText('#feedback'),'')
 await tap('left');await live('clear').tap();assert.equal(await count('.phrase'),0);await tap('undo');assert.equal(await count('.phrase'),3);await tap('left')

 // Recording and dictation share one row and stay in reach everywhere.
 await tap('go:Calendar');await tap('open:2');assert.match(await p.innerText(sel('return')),/Calendar/)
 await check('prepare');await tap('start');await focus('h1');await check('recording')
 await p.locator('#note').tap();await p.keyboard.press('Control+End');await p.keyboard.type(' Pixel')
 await p.clock.runFor(5000);await focus('#note');await tap('pause');await focus('#note');await tap('pause')
 await tap('done');await tap('capture');await check('both captures')
 assert.equal(await count('.seg'),2)
 await tap('area:Transcript');await check('live sheet');assert.ok(await count('.quote')>=2);await tap('area:Main')
 for(const k of ['People','Calendar','Meetings']){
  await tap('go:'+k);await check(k+' with both captures')
  for(const a of ['pause','stop','cancel','capture'])assert.ok(await live(a).first().isVisible(),k+' '+a)
 }
 await tap('go:Dictation');assert.equal(await count('.seg'),1);assert.ok(await seen('.pill.listening'));await tap('discard')
 await tap('go:Meetings');assert.equal(await p.innerText('#note'),'Which devices are available for Monday? Pixel')
 await tap('capture');await live('capture').first().tap();await p.clock.runFor(1300)
 await tap('area:Transcript');assert.equal(await p.locator('.quote').filter({hasText:'Dictation'}).count(),0);await tap('area:Main')

 // Settings: list, detail, back, close. Capture stays above it.
 await tap('left');await live('go:Settings').tap();await focus('h1');await check('settings')
 await p.fill('#filter','microphone');assert.equal(await count('#categories button'),1);await p.fill('#filter','')
 for(const k of ['Appearance','Reading','Recording','Dictation','Meeting notes','Calendar','Obsidian','Models','Words','Templates','Shortcuts','Storage']){
  await tap('setting:'+k);assert.equal(await p.innerText('.detail h1'),k);await focus('h1');await check('settings '+k)
  assert.ok(await p.locator('.detail input,.detail select').evaluateAll(es=>es.every(e=>e.labels.length)))
  assert.ok(await live('pause').isVisible())
  if(k==='Appearance')await tap('color:1')
  if(k==='Reading')await p.selectOption('#Size','20')
  if(k==='Dictation'){assert.equal(await p.isChecked('#include'),false);await p.locator('label[for=include]').tap();assert.ok(await p.isChecked('#include'))}
  if(k==='Storage')await p.keyboard.press('Escape');else await tap('back')
  await focus(sel('setting:'+k))
 }
 await tap('exit');assert.equal(await label(),'Meetings');assert.equal(await count('.drawer'),0);await check('light, large text')
 await tap('capture');await live('capture').first().tap();await p.clock.runFor(1300)
 await tap('area:Transcript');assert.equal(await p.locator('.quote').filter({hasText:'Dictation'}).count(),1);await tap('area:Main')
 await tap('stop');await focus('h1');assert.equal(await count('.capture'),0);assert.ok(await seen('#seek'));await check('new review')
 assert.equal(await p.innerText('#note'),'Which devices are available for Monday? Pixel')

 // A new meeting opens on its title, with recording one tap away.
 await tap('new');await focus('#title');await p.keyboard.type('Call');await check('typing a title');assert.ok(await live('start').isVisible())
 await p.locator('#note').tap();await p.keyboard.type('abc');await p.keyboard.press('ArrowLeft')

 // Turning the phone or widening the window keeps text, caret and mode.
 await p.setViewportSize({width:height,height:width});await p.keyboard.type('X')
 await p.setViewportSize({width:1260,height:960});await p.waitForSelector('.ribbon');await focus('#note');await p.keyboard.type('Y')
 await p.setViewportSize({width,height});await p.waitForSelector('.screen');await focus('#note');await p.keyboard.type('Z')
 assert.equal(await p.innerText('#note'),'abXYZc');assert.equal(await p.inputValue('#title'),'Call');await tap('done');await check('after resize')
 await tap('left');await tap('open:0');assert.equal(await p.innerText('#note'),note);assert.ok(await p.isChecked('.task input'))
 assert.deepEqual(errors,[]);await context.close();console.log(width,height,'mobile passed')
}

async function preview(browser,width){
 const p=await browser.newPage({viewport:{width,height:1000},offline:true}),errors=[]
 p.on('pageerror',e=>errors.push(e.message))
 p.on('request',r=>{if(!/^(file|about):/.test(r.url()))errors.push(r.url())})
 await p.goto(pathToFileURL(join(__dirname,'preview.html')).href)
 const phone=p.frameLocator('#mobile iframe'),desk=p.frameLocator('#desktop iframe')
 const inner=f=>f.locator('html').evaluate(()=>[innerWidth,innerHeight])
 const fits=async()=>assert.ok(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth))
 await p.click('[data-show=mobile]');assert.ok(!await p.isVisible('#desktop'))
 for(const size of [[390,840],[390,640],[320,680],[844,390],[956,440]]){
  await p.selectOption('#phone',{label:await p.locator('#phone option').evaluateAll((o,s)=>o.find(x=>x.value.startsWith(s)).label,size+',')})
  assert.deepEqual(await inner(phone),size);await fits();await phone.locator('.modes').waitFor();assert.equal(await phone.locator('.ribbon').count(),0)
 }
 await p.selectOption('#phone',{index:0})
 for(const [side,panel] of [['right','.drawer'],['left','#Main'],['left','.sheet'],['right','#Main']]){
  await p.click('[data-swipe='+side+']')
  assert.equal(await phone.locator('.drawer').count(),+(panel==='.drawer'));assert.equal(await phone.locator('.sheet').count(),+(panel==='.sheet'))
 }
 await phone.locator('#note').fill('');await phone.locator('#note').click()
 await p.waitForFunction(()=>document.querySelector('#mobile iframe').clientHeight===550)
 for(const k of ['shift','h','i'])await p.click('[data-key="'+k+'"]')
 assert.equal(await phone.locator('#note').innerText(),'Hi')
 await phone.locator('[data-a=done]').click();await p.waitForFunction(()=>document.querySelector('#mobile iframe').clientHeight===840)
 await p.click('[data-show=desktop]');await desk.locator('.ribbon').waitFor();assert.deepEqual(await inner(desk),[1260,960]);await fits()
 await p.click('[data-show=both]');assert.ok(await p.isVisible('#mobile')&&await p.isVisible('#desktop'));await fits()
 assert.equal(await phone.locator('#note').innerText(),'Hi')
 assert.deepEqual(errors,[]);await p.close();console.log(width,'preview passed')
}

;(async()=>{
 execFileSync(process.execPath,[join(__dirname,'build.cjs'),'--check'],{stdio:'inherit'})
 const server=await chromium.launchServer({executablePath:process.env.CHROME_PATH||'C:/Program Files/Google/Chrome/Application/chrome.exe'})
 const {pid}=server.process()
 const limit=setTimeout(()=>{console.error('Time limit reached. Closing the browser.');process.exitCode=1;server.kill()},150000)
 try{
  const browser=await chromium.connect(server.wsEndpoint())
  for(const [w,h] of [[390,840],[320,680]])await gestures(browser,w,h)
  await classify(browser)
  for(const [w,h] of [[1260,960],[728,780]]){await sameDesktop(browser,w,h);await desktop(browser,w,h)}
  await compactDesktop(browser,728,780)
  for(const [w,h,side] of [[844,390,47],[956,440,62]])await landscape(browser,w,h,{left:side,right:side,bottom:21})
  for(const [w,h,insets] of [[390,840,{top:47,bottom:34}],[320,680,{}],[844,390,{left:47,right:47,bottom:21}]])await mobile(browser,w,h,insets)
  for(const width of [1800,390])await preview(browser,width)
 }finally{
  clearTimeout(limit);await server.close()
  let running=true;try{process.kill(pid,0)}catch{running=false}
  console.log('browser',pid,running?'STILL RUNNING':'closed');if(running)process.exitCode=1
 }
})().catch(e=>{console.error(e);process.exitCode=1})
