# Models

Monday uses two kinds of model:

- A **voice model** turns speech into text.
- A **language model** tidies dictation, rewrites text and writes meeting notes.

The models on this page run on your computer. Language models can also run in Ollama, Claude, Codex or Gemini. See [Providers](providers.md).

Every download is checked against a pinned checksum before it is used.

## Choose a model

You choose models where you use them. Each place has the same two buttons: one for the voice model and one for the language model.

- **New meeting:** the models for your next meetings. See [Meetings](meetings.md#before-a-meeting).
- **A finished meeting:** a voice model when you transcribe it again, and a language model when you write its summary.
- **Dictation:** each mode, and command mode. See [Dictation](dictation.md#modes).

Each picker lists the models you have. It also links to **Settings → Models**, to get more.

## Manage models

**Settings → Models** keeps the models on your computer. You do not choose models here.

- **Voice** and **Language** each list the models you have first, then the ones you can download.
- The top of the page says how much space your models take, and how much of it unused models take.
- Under each name are a few short tags, such as **Fast** or **Compact**.
- Click a model to see more. It shows what the model is good at, and where it is used. A link takes you there to switch.
- **Model details and licence** has the full description and its licence.

You cannot delete a model that is in use. Pick another model where it is used first.

## Always needed

The setup guide offers these on first run. Together they are about 850 MB:

- **Parakeet Ultra**, the default voice model.
- **Sortformer**, which tells speakers apart.
- **Silero VAD**, which finds where speech starts and stops.

## Voice models

Pick another voice model if the default mishears you, or for another language.

- **Parakeet Ultra.** Fast and accurate for clear speech. The default.
- **Parakeet TDT v3.** NVIDIA's original multilingual Parakeet.
- **Parakeet TDT v2.** English only. Some find it steadier on English.
- **Orukeet.** A community fine-tune of Parakeet v3, trained on different data.
- **Cohere Transcribe 2.** The most accurate, but a large download and slower. Nine European languages, Arabic, Chinese, Japanese, Korean and Vietnamese.
- **Cohere Transcribe 2 Nano.** Half the size of Parakeet and about as fast. The same languages as Cohere Transcribe 2.
- **Parakeet 110M.** A compact English model, and the fastest.
- **Moonshine Base.** The smallest download, for English on older computers.
- **Whisper Small** and **Whisper Base.** Small downloads for many languages.
- **Whisper Large v3** and **Large v3 Turbo.** For importing recordings in languages the others do not know. Too slow for live use on most computers.

Each extra voice model is 0.1 to 1.7 GB.

## Language models

These small language models tidy dictation. The Qwen models can also follow your own instructions and rewrite text. See [Dictation](dictation.md#tidying-up).

- **S1-mini** (0.5 GB). Made to tidy dictation. The fastest, and the best choice for English.
- **Spokenly Cleanup 1** (0.6 GB). Nearly as fast. The best choice for German, Spanish, French, Russian, Chinese and Japanese.
- **Qwen 3.5 2B** (1.3 GB). A general model, for other languages.
- **Qwen 3.5 4B** (2.7 GB). The larger general model. Needs a fast processor and 3 GB of free memory.

## Licences

The models are downloaded separately and keep their own licences:

- Parakeet TDT 0.6B v3 by NVIDIA, Ultra fine-tune by Moondream: CC-BY-4.0.
- Parakeet TDT 0.6B v3 and v2 by NVIDIA: CC-BY-4.0.
- Orukeet by Oruk, from Parakeet TDT 0.6B v3 by NVIDIA: CC-BY-SA-4.0.
- Cohere Transcribe 2 and Cohere Transcribe 2 Nano by Cohere Labs: Apache-2.0.
- Parakeet TDT-CTC 110M by NVIDIA: CC-BY-4.0.
- Moonshine Base by Useful Sensors: MIT.
- Whisper by OpenAI: Apache-2.0, and MIT for Large v3 Turbo.
- S1-mini by Superwhisper, from Qwen3-0.6B: Apache-2.0, and it must be called "S1-mini" by "Superwhisper".
- Cleanup 1 by Spokenly, from Qwen3-0.6B by Alibaba Cloud: Apache-2.0.
- Qwen3.5 2B and 4B by Alibaba Cloud: Apache-2.0.
- Nemotron 3 Diarization (Streaming Sortformer) by NVIDIA: [OpenMDW-1.1](https://openmdw.ai/license/1-1/).
- Silero VAD: MIT.
