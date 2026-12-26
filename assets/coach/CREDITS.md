# The Training mode coach

**Script:** written for StepStream, MIT licensed like the rest of it (`lines.toml`).

**Voice:** the coach isn't a real person, and isn't based on one. The voice was
made from a written description ("a man in his late twenties with a relaxed,
clear mid-low voice, friendly but understated, like a good skate or climbing
coach") with **Qwen3-TTS** by the Qwen team at Alibaba Cloud
(https://github.com/QwenLM/Qwen3-TTS), whose code and models are under the
Apache License 2.0. The clip that came out (`tools/coach-voice/reference.flac`)
is what every line is spoken from.

The models used were `Qwen3-TTS-12Hz-1.7B-VoiceDesign` for the voice and
`Qwen3-TTS-12Hz-1.7B-Base` for the lines. They ran on a computer beforehand: no
speech model or code from them is in StepStream, only the finished recordings in
`voice/`. The takes were checked with OpenAI's Whisper (`whisper-base.en`,
Apache 2.0), which isn't included either.

To add or change a line, edit `lines.toml` and run
`tools/coach-voice/record.py`; it records only what changed.
