# Record and review meetings

Monday records two tracks: your microphone, and your computer's audio. Your microphone is "Me". The other voices are split into speakers after the meeting.

The experimental Android app records the phone's microphone only, for meetings in a room. Every voice is split into speakers, and none is "Me". Some features on this page are desktop only, and are marked.

## Before a meeting

- Choose **New** above the meeting list to prepare a meeting. Give it a title and write down what to bring.
- Both move into the meeting when you start recording.
- **Models for new meetings** shows the voice model that transcribes, and the language model that writes the summary. Change them here. See [Models](models.md#choose-a-model).
- With a calendar connected, untitled meetings are named after the matching event. See [Calendar](#calendar).

## Record

![A meeting while it records, with the microphone and computer audio listening.](https://github.com/EdenEast/monday/raw/media/screenshots/recording.png)

- Click **Record** to start. Click **Stop** in the recording strip to stop.
- On a computer you can also use the tray menu, or `Ctrl+Alt+R`. The keys on this page are the Windows defaults. See [Shortcuts](shortcuts.md) for Linux.
- Pause from the recording strip, or with `Ctrl+Alt+P` on a computer. Monday releases the microphone while paused, and the transcript shows how long the pause was.
- On a computer, `Ctrl+Alt+M` marks a moment without switching windows.
- The transcript appears live, about a second after each sentence ends.
- While a meeting records, a strip at the top of every screen shows it, with Pause and Stop.

Recording only ever starts when you ask. Monday never starts recording on its own.

In **Settings → Recording** you can:

- Turn on a chime when a recording starts and stops. The chime is kept out of the recording.
- Turn the reminder to let people know you are recording on or off.
- Test your microphone, and play back its last five seconds.

## After a meeting

![A finished meeting: notes, marked moments and your own notes, beside the transcript.](https://github.com/EdenEast/monday/raw/media/screenshots/meeting-light.png)

When you stop, Monday works out who spoke when. On a computer it does this for the computer audio. On Android it does this for the phone's microphone. The meeting then shows as **Ready**.

### Speakers

- Speakers start as "Speaker 1", "Speaker 2" and so on.
- Name them in the **Speakers** panel.
- Merge two speakers who are the same person.
- Move a single line to another speaker.
- Names belong to that one meeting. Monday never stores voice prints.

The **People** screen lists every name you have used, with their meetings and what they said.

### Fix the transcript

Each line has a menu. From it you can:

- Edit the line's text.
- Transcribe the line again.
- Pick a stretch of lines to transcribe again, or to find speakers in again.

To transcribe the whole meeting again, choose **Transcribe again…** above the transcript. It shows the voice model that transcribed the meeting. You can pick another one for this time. The meeting's own menu has it too, and can also find speakers again.

Transcribing a line or a stretch again uses the voice model for new meetings.

For names and terms the model always gets wrong, use [Words](dictation.md#words-and-snippets). They fix meetings and dictation.

### Listen back

- Click a line's time to play from there.
- The line being heard is highlighted, and the transcript follows along.
- The player pauses, seeks and changes speed. Speed keeps the pitch, and is remembered.

### My notes

**My notes** are yours to type before, during and after a meeting.

- They save as you type.
- Writing notes with a model never changes them.
- Search, full exports and Obsidian include them.

For notes written by a model, see [Meeting notes](meeting-notes.md).

## Import a recording

Bring in a recording made elsewhere, such as on a phone or a voice recorder.

Import is desktop only.

1. Choose the import button (↓) above the meeting list, or drop an audio file on the window.
2. The bottom bar shows progress while you keep working.
3. When it is done, choose **Open meeting**.

- Monday reads WAV, MP3, M4A (AAC), FLAC, Ogg Vorbis and Ogg Opus.
- Every voice in an import is split into speakers. None is "Me".
- Cancel removes the unfinished meeting. Your original file is never changed.
- If an import fails, choose **Try again** or **Choose another file**.

## Find meetings

Search finds titles, transcripts and notes.

- A word matches words that start with it.
- `"a phrase"` matches whole words in that order.
- Filter with `tag:acme`, `speaker:ada` (`me` is you), `from:2026-03` and `to:2026-03-31`.
- Matches are marked in the transcript and the notes.

### Tags

- Tag a meeting with a project or client, under its title.
- Or right-click it in the list. On a phone, long-press it.
- Tags appear under the search field. Pick one to show only its meetings, like a folder.

## Calendar

![The Calendar screen, showing the day's events and the details of one.](https://github.com/EdenEast/monday/raw/media/screenshots/calendar.png)

Connect a calendar in **Settings → Calendar**. This is desktop only. It can be a local `.ics` file, or a subscription link that starts with `https://`.

- The **Calendar** screen shows your events next to your recordings.
- On the day of an event, choose **Start recording** on it to record it with the event's title.
- A finished recording with no title takes the name of the event it overlaps most. If two events with different titles overlap it about equally, it stays untitled.
- Titles you type are never replaced.

## Share and export

- **Copy** puts a meeting's notes and transcript on the clipboard as plain text. Its **⋯** menu also has **Copy as Markdown**.
- **Save as…**, in the same menu, writes a Markdown or plain text file. Desktop only. In Markdown, tasks are checkboxes.
- **Copy recap**, in the notes panel, copies just the notes.
- **Settings → Storage** can save every finished meeting as Markdown into a folder you choose, such as an Obsidian vault. Desktop only.
- On a phone, a meeting's **⋯** menu shares it through Android's share sheet, with or without the recording.

## Delete

Delete a meeting from its menu, or right-click it in the list. This removes its transcript, notes and audio.
