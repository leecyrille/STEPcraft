# Coach voice

`record.py` turns `assets/coach/lines.toml` into `assets/coach/voice/*.ogg` (mono
48 kHz) and fills in each line's `secs`. `reference.flac` and `reference.txt` are the
coach's voice: change them and every line is recorded again. `recorded.json` remembers
what each recording was made from.

The reference came from Qwen3-TTS VoiceDesign, seed 7, reading `reference.txt`, with this description:

> A man in his late twenties with a relaxed, clear mid-low voice. Friendly but understated,
> like a good skate or climbing coach, natural and conversational, neutral North American
> accent, steady confident pace, never shouting.

Lee picked it from six on 25 December 2026. Tone for new lines: a calm, dry, confident
teacher. No exclamation marks, hype, puns or taunts. Teaching lines stay under 5 seconds,
everything else under 2.5. Credits: `assets/coach/CREDITS.md`.
