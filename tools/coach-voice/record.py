#!/usr/bin/env python3
"""Record the coach's lines (assets/coach/lines.toml) as Ogg files.

    pip install qwen-tts soundfile librosa      (Python 3.12 or 3.13, ffmpeg on the path)
    python tools/coach-voice/record.py [--only PREFIX] [--force]

Every line is spoken by Qwen3-TTS (Apache 2.0) in the coach's voice, which is
defined by reference.flac and reference.txt beside this script: an original
voice made from a written description, not a recording of anyone. Each take is
transcribed by Whisper and measured, and spoken again until the words, the
pace and the pitch are right. Finished lines go to assets/coach/voice/ and
their lengths to `secs` in lines.toml. A line whose text hasn't changed isn't
recorded again. Takes about 30 minutes for the whole script on a 4-core CPU.
"""
import argparse, difflib, hashlib, json, re, subprocess, sys, tempfile, time, tomllib
from pathlib import Path

import librosa, numpy as np, soundfile as sf, torch

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
TOML = ROOT / "assets/coach/lines.toml"
OUT = ROOT / "assets/coach/voice"
DONE = HERE / "recorded.json"  # line id -> hash of the text and voice it was made from
TRIES = 6
RATE = 48000

ONES = "zero one two three four five six seven eight nine ten eleven twelve".split()


def words(s):
    s = s.lower().replace("’", "'").replace("100", "one hundred").replace("25", "twenty five").replace("50", "fifty")
    s = re.sub(r"\ba hundred\b", "one hundred", s).replace("center", "centre").replace("practice", "practise")
    s = re.sub(r"\b\d\b", lambda m: ONES[int(m[0])], s)
    return re.sub(r"[^a-z' ]", " ", s.replace("-", " ")).split()


def match(want, heard):
    return difflib.SequenceMatcher(None, "".join(words(want)), "".join(words(heard))).ratio()


def trim(a, sr):
    """Cut silence, keeping a breath of room at each end."""
    n = sr // 100
    e = np.sqrt(np.convolve(a**2, np.ones(n) / n, "same"))
    on = np.flatnonzero(e > max(e.max() * 0.03, 1e-4))
    return a[max(0, on[0] - int(0.03 * sr)) : on[-1] + int(0.12 * sr)]


def pitch(a, sr):
    f, v, _ = librosa.pyin(a, fmin=60, fmax=400, sr=sr)
    return float(np.median(f[v])) if v.any() else 0.0


def finish(a, sr, path):
    """Even out the level, set every line to the same loudness, write the Ogg."""
    with tempfile.TemporaryDirectory() as t:
        t = Path(t)
        sf.write(t / "a.wav", a, sr, subtype="FLOAT")
        chain = ("highpass=f=70,acompressor=threshold=-22dB:ratio=2.5:attack=8:release=120,"
                 f"equalizer=f=3200:t=q:w=1:g=1.5,aresample={RATE}")
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", t / "a.wav", "-af", chain, "-c:a", "pcm_f32le", t / "b.wav"], check=True)
        b, _ = sf.read(t / "b.wav")
        n = RATE // 50
        lv = np.array([np.sqrt((x**2).mean()) for x in np.array_split(b, max(1, len(b) // n))])
        b = b * (10 ** (-17 / 20) / np.sqrt((lv[lv > lv.max() * 0.1] ** 2).mean()))
        i, o = RATE // 200, RATE // 25
        b[:i] *= np.linspace(0, 1, i)
        b[-o:] *= np.linspace(1, 0, o)
        sf.write(t / "c.wav", b, RATE, subtype="FLOAT")
        path.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", t / "c.wav", "-af", "alimiter=limit=0.84:level=0",
                        "-ac", "1", "-ar", str(RATE), "-c:a", "libvorbis", "-q:a", "5", "-map_metadata", "-1",
                        "-fflags", "+bitexact", "-flags:a", "+bitexact", path], check=True)
        return round(len(b) / RATE, 2)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--only", default="", help="only lines whose id starts with this")
    p.add_argument("--force", action="store_true", help="record again even if the text hasn't changed")
    p.add_argument("--batch", type=int, default=12)
    args = p.parse_args()

    ref_text = (HERE / "reference.txt").read_text().strip()
    ref, ref_sr = sf.read(HERE / "reference.flac", dtype="float32")
    voice = hashlib.sha256(ref.tobytes()).hexdigest()
    key = lambda l: hashlib.sha256((voice + l["text"]).encode()).hexdigest()[:16]
    done = json.loads(DONE.read_text()) if DONE.exists() else {}
    lines = tomllib.loads(TOML.read_text())["line"]
    todo = [l for l in lines if l["id"].startswith(args.only)
            and (args.force or done.get(l["id"]) != key(l) or not (OUT / f"{l['id']}.ogg").exists())]
    print(f"{len(todo)} of {len(lines)} lines to record", flush=True)
    if not todo:
        return

    from qwen_tts import Qwen3TTSModel
    from transformers import pipeline
    dev = "cuda:0" if torch.cuda.is_available() else "cpu"
    tts = Qwen3TTSModel.from_pretrained("Qwen/Qwen3-TTS-12Hz-1.7B-Base", device_map=dev, dtype=torch.bfloat16)
    prompt = tts.create_voice_clone_prompt(ref_audio=(ref, ref_sr), ref_text=ref_text)
    asr = pipeline("automatic-speech-recognition", "openai/whisper-base.en", device=dev)
    ref_pitch = pitch(ref, ref_sr)

    todo.sort(key=lambda l: len(l["text"]))  # lines of one length finish together
    best, torch_seed, t0 = {}, 1, time.time()
    for attempt in range(TRIES):
        left = [l for l in todo if best.get(l["id"], (0,))[0] < 1]
        for k in range(0, len(left), args.batch):
            part = left[k : k + args.batch]
            torch.manual_seed(torch_seed)
            torch_seed += 1
            longest = max(len(l["text"].split()) for l in part)
            wavs, sr = tts.generate_voice_clone(text=[l["text"] for l in part], language=["English"] * len(part),
                                                voice_clone_prompt=prompt, max_new_tokens=int(12.5 * (2 + longest * 0.8)))
            for l, a in zip(part, wavs):
                a = trim(np.asarray(a, dtype=np.float32), sr)
                heard = asr({"raw": librosa.resample(np.pad(a, sr // 4), orig_sr=sr, target_sr=16000), "sampling_rate": 16000})["text"]
                secs, m = len(a) / sr, match(l["text"], heard)
                pace = len(re.sub(r"[^a-z]", "", l["text"].lower())) / secs
                hz = pitch(a, sr)  # 0 when a word is too short to tell
                off = abs(12 * np.log2(hz / ref_pitch)) if hz else 0.0
                good = m > 0.93 and 5 <= pace <= 20 and off < 5
                if not good:
                    print(f"  retry {l['id']}: {l['text']!r} heard {heard.strip()!r} ({m:.2f}, {pace:.0f}, {off:.1f})", flush=True)
                score = 1 if good else m * 0.9 - 0.02 * max(0, off - 5) - (0.2 if not 5 <= pace <= 20 else 0)
                if score > best.get(l["id"], (-9,))[0]:
                    best[l["id"]] = (score, m, pace, off, heard.strip())
                    finish_secs = finish(a, sr, OUT / f"{l['id']}.ogg")
                    text = TOML.read_text()
                    TOML.write_text(re.sub(rf'(id = "{re.escape(l["id"])}"\n(?:(?!\n\n).)*?secs = )[\d.]+',
                                           rf"\g<1>{finish_secs}", text, count=1, flags=re.S))
                    if good:
                        done[l["id"]] = key(l)
                        DONE.write_text(json.dumps(done, indent=0, sort_keys=True) + "\n")
            print(f"try {attempt + 1}: {min(k + args.batch, len(left))}/{len(left)}  {time.time() - t0:.0f} s", flush=True)
    bad = [l for l in todo if best[l["id"]][0] < 1]
    for l in bad:
        s, m, pace, off, heard = best[l["id"]]
        print(f"CHECK {l['id']}: {l['text']!r} heard {heard!r} (match {m:.2f}, {pace:.0f} letters/s, pitch off {off:.1f})")
    print(f"{len(todo) - len(bad)} good, {len(bad)} to check")


if __name__ == "__main__":
    main()
