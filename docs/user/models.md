# Models

Monday runs every model on your computer. Download, switch and delete them in **Settings → Models**. It also says which dictation modes use each one.

Every download is checked against a pinned checksum before it is used.

## Always needed

The setup guide offers these on first run. Together they are about 1.1 GB:

- **Parakeet Ultra**, the default speech model.
- **Sortformer**, which tells speakers apart.
- **Silero VAD**, which finds where speech starts and stops.

## Speech models

Pick another speech model if the default mishears you, or for another language.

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

Each extra speech model is 0.1 to 1.7 GB.

Cohere, Parakeet 110M, Moonshine and Whisper are desktop only for now.

## Dictation models

These small language models tidy dictation. See [Dictation](dictation.md#tidying-up).

- **S1-mini** (0.5 GB). Made to tidy dictation. The fastest, and the best choice for English.
- **Spokenly Cleanup 1** (0.6 GB). Nearly as fast. The best choice for German, Spanish, French, Russian, Chinese and Japanese.
- **Qwen 3.5 2B** (1.3 GB). A general model, for other languages.
- **Qwen 3.5 4B** (2.7 GB). The larger general model. Needs a fast processor and 3 GB of free memory.

## Graphics card

On Windows, **Settings → Recording** can run speech and speaker processing on your graphics card. It is off by default. It mostly takes work off the processor rather than making things much faster.

Only the 0.6B Parakeet models and Orukeet use the graphics card for speech. Other speech models use the processor.

## Licences

The models are downloaded separately and keep their own licences:

- Parakeet TDT 0.6B v3 by NVIDIA, Ultra fine-tune by Moondream: CC-BY-4.0.
- Parakeet TDT 0.6B v3 and v2 by NVIDIA, ONNX exports by Ivan Stupakov: CC-BY-4.0.
- Orukeet by Oruk, from Parakeet TDT 0.6B v3 by NVIDIA: CC-BY-SA-4.0.
- Cohere Transcribe 2 and Cohere Transcribe 2 Nano by Cohere Labs: Apache-2.0.
- Parakeet TDT-CTC 110M by NVIDIA: CC-BY-4.0.
- Moonshine Base by Useful Sensors: MIT.
- Whisper by OpenAI: Apache-2.0, and MIT for Large v3 Turbo.
- S1-mini by Superwhisper, from Qwen3-0.6B: Apache-2.0, and it must be called "S1-mini" by "Superwhisper".
- Cleanup 1 by Spokenly, from Qwen3-0.6B by Alibaba Cloud: Apache-2.0.
- Qwen3.5 2B and 4B by Alibaba Cloud: Apache-2.0.
- Streaming Sortformer v3 by NVIDIA: OpenMDW-1.1.
- Silero VAD: MIT.
