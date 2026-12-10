// Runs the real App, MeetingPane and player against controlled native events.
// Uses an ephemeral port, without devices, models, or the user's data.
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import path from "node:path";
import { chromium } from "playwright";
import { createServer } from "vite";

const mockApi = `
const listeners = new Map();
const shortcut = { keys: '', defaultKeys: '', error: null, capturing: false };
const meeting = { id: 1, title: 'Speaker identification', startedAt: 0, length: 60000, state: { kind: 'ready' }, tags: [] };
let overview = {
  seq: 1, revision: 1, shown: 1, meetings: [meeting], tags: [], starting: false, recording: null, processing: [], redoing: [], import: null,
  models: { ready: true, inUse: 'parakeet-v3', speech: [{ id: 'parakeet-v3', name: 'Parakeet', installed: true }], download: null, failed: null },
  problems: [], notice: null, playhead: { meeting: 1, at: 40000, playing: false, example: null }, writingNotes: [], notesFailure: null, dictations: [],
  settings: { mobile: false, shortcuts: 'external', record: shortcut, dictate: shortcut, playbackSpeed: 175,
    notes: { choice: 'off', ollamaUrl: null, ollamaModel: null, autoNotes: false, recipient: null, template: 'default', templates: [] },
    dictation: { commandProvider: 'off' } }
};
const speakers = [
  { id: 1, label: 'Speaker 1', name: 'Speaker 1', givenName: null, examples: [{segment:2,at:10000,end:16000},{segment:5,at:30000,end:35000},{segment:1,at:0,end:300}] },
  { id: 2, label: 'Speaker 2', name: 'Speaker 2', givenName: null, examples: [{segment:4,at:20000,end:24000}] },
  { id: 3, label: 'Speaker 3', name: 'Speaker 3', givenName: null, examples: [] }
];
const line = (id, at, speaker, text) => ({ kind:'line', id, at, voice:{kind:'remote',speaker}, name:'Speaker '+speaker, text });
const rows = [line(1,0,1,'Yes.'),line(2,10000,1,'A clear sentence to identify the first voice.'),
  {kind:'line',id:3,at:10000,voice:{kind:'me'},name:'Me',text:'A simultaneous microphone interjection.'},
  line(4,20000,2,'The second voice explains the next step.'),line(5,30000,1,'Another example of the first voice.')];
const calls = [];
function patch(next) {
  overview = { ...overview, ...next, seq: overview.seq + 1 };
  for (const handler of listeners.get('overview') ?? []) handler(overview);
}
function returnToMeeting() {
  const current=overview.playhead;
  const at=current?.example?.returnTo;
  patch({playhead:at == null ? null : {meeting:1,at,playing:false,example:null}});
}
window.speakerTest = { calls, patch, finish:returnToMeeting,
  move(at) { if(overview.playhead) overview.playhead.at=at; for(const handler of listeners.get('playhead') ?? []) handler(at); }
};
export const api = {
  overview: async () => overview,
  detail: async () => ({meeting,givenTitle:null,paused:0,end:60000,speakers,rows,notes:null,staleLines:0}),
  search: async () => ({terms:[],meetings:[]}),
  playExample: async (meeting,segment,at=null,playing=true) => {
    calls.push(['playExample',meeting,segment,at,playing]);
    const speaker=speakers.find(s=>s.examples.some(e=>e.segment===segment));
    const clip=speaker.examples.find(e=>e.segment===segment);
    const before=overview.playhead;
    const returnTo=before?.example ? before.example.returnTo : before?.at ?? null;
    patch({playhead:{meeting,at:at ?? clip.at,playing,example:{speaker:speaker.id,clip,returnTo}}});
  },
  pausePlayback: async () => {calls.push(['pause']);patch({playhead:{...overview.playhead,playing:false}});},
  resumePlayback: async () => {calls.push(['resume']);patch({playhead:{...overview.playhead,playing:true}});},
  backToMeeting: async () => {calls.push(['back']);returnToMeeting();},
  seek: async (meeting,at,playing) => {calls.push(['seek',meeting,at,playing]);patch({playhead:{meeting,at,playing,example:null}});},
  stopPlayback: async () => {calls.push(['stop']);patch({playhead:null});},
  renameSpeaker: async (...args) => {calls.push(['rename',...args]);},
  mergeSpeakers: async (...args) => {calls.push(['merge',...args]);}
};
export function on(name,handler) {
  if(!listeners.has(name)) listeners.set(name,new Set());
  listeners.get(name).add(handler);
  return {ready:Promise.resolve(),stop:()=>listeners.get(name).delete(handler)};
}
`;
const root = path.resolve(import.meta.dirname, "..");
const server = await createServer({ root, configFile: false, logLevel: "error", server: { host: "127.0.0.1", port: 0 } });
let browser;
try {
  await server.listen();
  const edge = "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe";
  browser = await chromium.launch({ headless: true, ...(existsSync(edge) ? { executablePath: edge } : {}) });
  const page = await browser.newPage({ viewport: { width: 1100, height: 800 } });
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  await page.route("**/src/api.ts", route => route.fulfill({ contentType: "application/javascript", body: mockApi }));
  await page.goto(server.resolvedUrls.local[0]);
  await page.getByRole("heading", {name:"Speaker identification",exact:true}).waitFor();
  const section = name => page.getByRole("tab",{name:new RegExp('^'+name)});
  const speakers = page.locator('.speakers-view');
  const expand = id => speakers.getByRole('button',{name:`Examples for Speaker ${id}`,exact:true});
  const play = id => speakers.getByRole('button',{name:`Play example of Speaker ${id}`,exact:true});
  const next = id => speakers.getByRole('button',{name:`Next example of Speaker ${id}`,exact:true});
  const previous = id => speakers.getByRole('button',{name:`Previous example of Speaker ${id}`,exact:true});
  const lastCall = () => page.evaluate(()=>window.speakerTest.calls.at(-1));
  await section('Speakers').click();
  assert.equal(await expand(1).getAttribute('aria-expanded'),'false');
  assert.equal(await play(1).isVisible(),false);
  assert.equal(await speakers.getByRole('textbox',{name:'Name of Speaker 1',exact:true}).isVisible(),true);
  await expand(1).click();
  await play(1).click();
  const player=page.getByRole('group',{name:'Speaker example player',exact:true});
  await player.waitFor();
  assert.deepEqual(await lastCall(),['playExample',1,2,null,true]);
  await page.getByText('Meeting saved at 00:40',{exact:true}).waitFor();
  assert.equal(await player.getByRole('slider').getAttribute('min'),'10000');
  assert.equal(await player.getByRole('slider').getAttribute('max'),'16000');
  assert.equal(await player.getByRole('button',{name:'Forward 15 seconds',exact:true}).count(),0);
  assert.equal(await player.getByRole('combobox',{name:'Playback speed',exact:true}).count(),0);
  await page.evaluate(()=>window.speakerTest.move(12000));
  await speakers.getByRole('button',{name:'Pause example of Speaker 1',exact:true}).waitFor();
  await player.getByRole('button',{name:'Pause example',exact:true}).click();
  await player.getByRole('button',{name:'Resume example',exact:true}).waitFor();
  await player.getByRole('slider').evaluate(element=>{
    element.value='13000'; element.dispatchEvent(new Event('change',{bubbles:true}));
  });
  await page.waitForFunction(()=>window.speakerTest.calls.at(-1)?.[3]===13000);
  assert.deepEqual(await lastCall(),['playExample',1,2,13000,false]);
  await player.getByRole('button',{name:'Resume example',exact:true}).click();
  assert.deepEqual(await lastCall(),['resume']);
  await next(1).click();
  assert.deepEqual(await lastCall(),['playExample',1,5,null,true]);
  await next(1).click();
  await next(1).click();
  assert.deepEqual(await lastCall(),['playExample',1,2,null,true]);
  await previous(1).click();
  assert.deepEqual(await lastCall(),['playExample',1,1,null,true]);
  await next(1).click();
  await speakers.getByRole('button',{name:/View example of Speaker 1 in transcript/}).click();
  await page.waitForFunction(()=>document.querySelector('[data-segment="2"]')===document.activeElement);
  assert.equal(await section('Transcript').getAttribute('aria-selected'),'true');
  await player.getByRole('button',{name:'Resume example',exact:true}).waitFor();
  await section('Speakers').click();
  assert.equal(await expand(1).getAttribute('aria-expanded'),'true');
  await expand(1).click();
  assert.equal(await play(1).isVisible(),false);
  assert.equal(await player.isVisible(),true);
  await page.getByRole('button',{name:'Back to meeting',exact:true}).click();
  const meetingPlayer=page.getByRole('group',{name:'Meeting player',exact:true});
  await meetingPlayer.waitFor();
  assert.equal(await meetingPlayer.getByRole('slider').inputValue(),'40000');
  assert.equal(await meetingPlayer.getByRole('combobox',{name:'Playback speed'}).inputValue(),'175');
  await expand(1).click();
  await play(1).click();
  await expand(2).click();
  await play(2).click();
  assert.deepEqual(await lastCall(),['playExample',1,4,null,true]);
  assert.equal(await next(2).isDisabled(),true);
  assert.equal(await previous(2).isDisabled(),true);
  await page.evaluate(()=>window.speakerTest.finish());
  await meetingPlayer.waitFor();
  assert.equal(await meetingPlayer.getByRole('slider').inputValue(),'40000');
  await expand(3).click();
  await speakers.getByText('No audio example available.',{exact:true}).waitFor();
  const name=speakers.getByRole('textbox',{name:'Name of Speaker 1',exact:true});
  await name.fill('Alex'); await name.press('Enter');
  assert.deepEqual(await lastCall(),['rename',1,'Alex']);
  await speakers.getByRole('combobox',{name:'Merge Speaker 2 into',exact:true}).selectOption('1');
  assert.deepEqual(await lastCall(),['merge',2,1]);
  await page.setViewportSize({width:320,height:700});
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);
  await play(1).click();
  await player.waitFor();
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);
  assert.deepEqual(errors,[]);
  if(process.env.MONDAY_SPEAKERS_SHOT) await page.screenshot({path:process.env.MONDAY_SPEAKERS_SHOT,animations:'disabled'});
  console.log('Speakers integration passed: collapsed naming, arrow wrapping, explicit player mode, bounded scrubbing, pause/resume, transcript focus, retained expansion, meeting return, completion, merging, and narrow layout.');
} finally { await browser?.close(); await server.close(); }