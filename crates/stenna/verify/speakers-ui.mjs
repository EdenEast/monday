// Runs the real App, MeetingPane and player against controlled native events.
// Uses an ephemeral port, without devices, models, or the user's data.
import assert from "node:assert/strict";
import path from "node:path";
import { createServer } from "vite";
import { launchBrowser } from "./browser.mjs";

const mockApi = `
const listeners = new Map();
const shortcut = { keys: '', defaultKeys: '', error: null, capturing: false };
const meeting = { id: 1, title: 'Speaker identification', startedAt: 0, length: 60000, state: { kind: 'ready' }, tags: [] };
let overview = {
  seq: 1, revision: 1, shown: 1, meetings: [meeting], tags: [], starting: false, recording: null, processing: [], redoing: [], import: null,
  models: { ready: true, inUse: 'parakeet-v3', speech: [{ id: 'parakeet-v3', name: 'Parakeet', installed: true }], cleanup: [], download: null, failed: null },
  update: { version: '0.1.0', supported: true, status: { kind: 'upToDate' }, banner: false, canRestart: true },
  problems: [], notice: null, playhead: { meeting: 1, at: 40000, playing: false, example: null }, writingNotes: [], notesFailure: null, dictations: [], dictating: null,
  settings: { mobile: false, shortcuts: 'external', record: shortcut, dictate: shortcut, changeMode: shortcut, pause: shortcut, mark: shortcut, pasteLast: shortcut, command: shortcut, playbackSpeed: 175,
    notes: { language: null, ollamaUrl: null, ollamaTo: 'thisDevice', autoNotes: false, template: 'default', templates: [] },
    calendar: { choice: 'off', configured: false, sourceLabel: null, file: null, hasUrl: false, urlHost: null, status: null, updatedAt: null, error: null, urlError: null, sourceSeq: 0, linksSeq: 0 },
    obsidian: { on: false, vault: '', folder: '', name: '', template: null, createOnRecord: false, includeTranscript: false, error: null },
    dictation: { commandModel: null, commandRecipient: 'thisDevice', modes: [{ mode: { id: 0, name: 'Everyday', way: 'exact', language: { runsOn: 'device', model: 's1-mini', thinking: null } }, everyday: true, apps: [], to: 'thisDevice' }] } }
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
  userCss: async () => ({ themes: [], snippets: [] }),
  people: async () => ({everyone:[],similar:[],unnamed:0,unnamedMeetings:[]}),
  person: async () => [],
  overview: async () => overview,
  detail: async () => ({meeting,givenTitle:null,paused:0,end:60000,speakers,moments:[],rows,notes: null, myNotes: '', staleLines: 0, speechModel: null}),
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
  browser = await launchBrowser();
  const page = await browser.newPage({ viewport: { width: 1100, height: 800 } });
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  await page.route("**/src/api.ts", route => route.fulfill({ contentType: "application/javascript", body: mockApi }));
  await page.goto(server.resolvedUrls.local[0]);
  await page.getByRole("heading", { name: "Speaker identification", exact: true }).waitFor();
  const speakers = page.getByRole("complementary", { name: "Speakers" });
  const lastCall = () => page.evaluate(() => window.speakerTest.calls.at(-1));

  // Participant names appear in the meeting header.
  await page.locator(".mh-people").getByText("Speaker 1").waitFor();

  // Open Speakers, which shares the right sidebar with the transcript.
  const transcript = page.getByRole("complementary", { name: "Transcript" });
  await transcript.getByRole("button", { name: /^Speakers/ }).click();
  await speakers.waitFor();

  // Unnamed speakers open with their name field and up to 3 examples visible.
  assert.equal(await speakers.getByRole("textbox", { name: "Name of Speaker 1", exact: true }).isVisible(), true);
  const firstPlay = speakers.getByRole("button", { name: "Play example of Speaker 1", exact: true }).first();
  await firstPlay.click();
  assert.deepEqual(await lastCall(), ["playExample", 1, 2, null, true]);

  // While an example plays, the meeting player stays visible and shows "Paused at 0:00:40".
  const meetingPlayer = page.getByRole("group", { name: "Meeting player", exact: true });
  await meetingPlayer.getByText("Paused at 0:00:40", { exact: true }).waitFor();
  await page.evaluate(() => window.speakerTest.move(12000));
  await speakers.getByRole("button", { name: "Pause example of Speaker 1", exact: true }).waitFor();
  await speakers.getByText(/Playing 0:02 of 0:06/).waitFor();

  // With the transcript on the left, "Show in transcript" rings the line there without hiding Speakers.
  await speakers.getByRole("button", { name: /^Transcript/ }).click();
  await page.getByRole("button", { name: "Move Transcript" }).click();
  await page.getByRole("menuitem", { name: "Move to the left sidebar" }).click();
  await speakers.waitFor();
  await speakers.getByRole("button", { name: "Show example of Speaker 1 in transcript at 0:00:10" }).click();
  assert.equal(await page.locator('.line[data-segment="2"]').getAttribute("data-highlighted"), "true");
  assert.equal(await speakers.isVisible(), true);

  // Speaker 3 has no audio examples.
  await speakers.getByText("No audio example available.", { exact: true }).waitFor();

  // Naming a speaker sends renameSpeaker.
  const name = speakers.getByRole("textbox", { name: "Name of Speaker 1", exact: true });
  await name.fill("Alex");
  await name.press("Enter");
  assert.deepEqual(await lastCall(), ["rename", 1, "Alex"]);

  // Merging Speaker 2 into Speaker 1 via "Same person as…".
  await speakers.locator("section").nth(1).getByRole("button", { name: "Same person as…" }).click();
  await speakers.getByRole("combobox", { name: "Merge Speaker 2 into", exact: true }).selectOption("1");
  assert.deepEqual(await lastCall(), ["merge", 2, 1]);

  // Phone layout: no horizontal overflow, Speakers is a drawer, and Show in transcript shows the goback strip.
  await page.setViewportSize({ width: 360, height: 740 });
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  await speakers.waitFor({ state: "hidden" });
  await page.locator(".main-col:visible").getByRole("button", { name: /Transcript/ }).click();
  await transcript.getByRole("button", { name: /^Speakers/ }).click();
  await speakers.waitFor();
  await speakers.getByRole("button", { name: "Show example of Speaker 1 in transcript at 0:00:10" }).click();
  await page.locator(".goback-strip").waitFor();
  assert.equal(await speakers.isVisible(), false);
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  assert.deepEqual(errors, []);
  if (process.env.STENNA_SPEAKERS_SHOT) await page.screenshot({ path: process.env.STENNA_SPEAKERS_SHOT, animations: "disabled" });
  console.log("Speakers integration passed: side panel, unnamed open, example playback + Paused at, Show in transcript ring, naming, merging, and phone layout.");
} finally { await browser?.close(); await server.close(); }