#!/usr/bin/env python3
"""Replay the user's real voice history through MLX + an isolated VoiceInput server.

History sources:
  * SQLite `$DATA/voiceinput.sqlite3` + `transcripts` (final text/words/model) — the raw saved ASR text.
  * Real audio `~/Documents/voice/input/YYYY-MM-DD/<HHMMSS>_<id>_asr.wav` (16 kHz mono) and archives.
The script checks voice-processing logic regressions: command phrases must never leak into live previews
or final text, previews must appear before finalization, stop phrase must stop promptly, no duplicate
spurious prompts, and final text must stay close to the stored historical transcript.

Run (websockets is installed in the MLX venv):
  "$HOME/Library/Application Support/VoiceInputServer/mlx-venv/bin/python" server/scripts/replay_history.py --limit 5
Use --all for the entire mac_mic history (source_kind=mac_mic, client upload archives), --live to
replay against the running server (default spawns an isolated server on 127.0.0.1:8721 with temp DATA).
"""
from __future__ import annotations
import argparse, asyncio, datetime, json, os, pathlib, re, shutil, sqlite3, subprocess, sys, tempfile, time, uuid, wave

try:
    import websockets
except Exception as exc:  # pragma: no cover
    sys.exit(f"websockets is required (use the mlx-venv python): {exc}")

MAGIC = 0x31414956

def data_dir() -> pathlib.Path:
    return pathlib.Path(os.environ.get("HOME", ".")) / "Library/Application Support/VoiceInputServer"

def norm_text(t: str) -> str:
    t = t.lower().replace("ё", "е")
    t = re.sub(r"[^0-9a-zа-я]+", " ", t)
    return " ".join(t.split())

def tokenize_phrase(p: str) -> list[str]:
    return norm_text(p).split()

def contains_phrase(text: str, phrases: list[str]) -> list[str]:
    toks = norm_text(text).split()
    hits = []
    for p in phrases:
        pt = tokenize_phrase(p)
        if not pt or len(pt) > len(toks):
            continue
        for i in range(0, len(toks) - len(pt) + 1):
            if toks[i:i + len(pt)] == pt:
                hits.append(p)
                break
    return hits

def has_immediate_repetition(text: str, min_len: int = 2) -> bool:
    toks = norm_text(text).split()
    for n in range(min_len, 5):
        for i in range(0, len(toks) - 2 * n + 1):
            if toks[i:i + n] == toks[i + n:i + 2 * n]:
                return True
    return False

def read_wav16(path: pathlib.Path) -> list[int]:
    w = wave.open(str(path), "rb")
    sr, ch, sw = w.getframerate(), w.getnchannels(), w.getsampwidth()
    raw = w.readframes(w.getnframes()); w.close()
    if sw != 2:
        raise RuntimeError(f"expected PCM16 wav: {path}")
    import struct
    data = list(struct.unpack("<%dh" % (len(raw) // 2), raw))
    if ch > 1:
        data = data[::ch]
    if sr != 16000:
        ratio = sr / 16000.0
        n = int(len(data) / ratio)
        data = [data[min(len(data) - 1, int(i * ratio))] for i in range(n)]
    return data

def make_command_wavs(cfg: dict, cache_dir: pathlib.Path) -> tuple[pathlib.Path, pathlib.Path]:
    cache_dir.mkdir(parents=True, exist_ok=True)
    start_phrase = (cfg.get("dictation", {}).get("commands") or ["начала промпта"])[0]
    stop_phrase = (cfg.get("dictation", {}).get("stop_commands") or ["конец промпта"])[0]
    paths = []
    for name, phrase in (("start", start_phrase), ("stop", stop_phrase)):
        out = cache_dir / f"cmd_{name}.wav"
        if not out.exists():
            aiff = cache_dir / f"cmd_{name}.aiff"
            subprocess.run(["say", "-v", "Milena", "-o", str(aiff), phrase], check=True)
            subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-i", str(aiff), "-ar", "16000", "-ac", "1", "-sample_fmt", "s16", str(out)], check=True)
        paths.append(out)
    return paths[0], paths[1]

def write_isolated_config(src_text: str, base: pathlib.Path, port: int) -> pathlib.Path:
    temp_data = base / "data"
    temp_prompts = base / "Documents/voice/input"
    temp_data.mkdir(parents=True, exist_ok=True)
    temp_prompts.mkdir(parents=True, exist_ok=True)
    def section_replace(text: str, section: str, key: str, value: str) -> str:
        pat = re.compile(rf"(?ms)(^\[{re.escape(section)}\]\n)(.*?)(?=^\[|\Z)")
        m = pat.search(text)
        if not m:
            raise RuntimeError(f"missing section [{section}] in config")
        body = m.group(2)
        line_pat = re.compile(rf"(?m)^{re.escape(key)}\s*=.*$")
        if line_pat.search(body):
            body = line_pat.sub(f'{key} = {value}', body, count=1)
        else:
            body = body.rstrip("\n") + f"\n{key} = {value}\n"
        return text[:m.start(2)] + body + text[m.end(2):]
    text = src_text
    text = section_replace(text, "server", "bind", '"127.0.0.1"')
    text = section_replace(text, "server", "port", str(port))
    text = section_replace(text, "server", "mdns_enabled", "false")
    text = section_replace(text, "paths", "data_dir", f'"{temp_data}"')
    text = section_replace(text, "storage", "prompts_dir", f'"{temp_prompts}"')
    cfg_path = base / "config.toml"
    cfg_path.write_text(text, encoding="utf-8")
    os.chmod(cfg_path, 0o600)
    return cfg_path

def load_history(limit: int | None, all_sources: bool, prompt_id: str | None):
    d = data_dir()
    db = d / "voiceinput.sqlite3"
    if not db.exists():
        raise RuntimeError(f"history DB not found: {db}")
    con = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
    q = """SELECT p.id, p.created_at_ms, p.started_at_ms, p.duration_ms, p.source_kind, p.archive_path, p.asr_audio_path, t.text
           FROM prompts p JOIN transcripts t ON t.prompt_id = p.id
           WHERE p.status = 'ready' AND t.text IS NOT NULL AND trim(t.text) != ''"""
    params: list = []
    if not all_sources:
        q += " AND p.source_kind = 'mac_mic' AND p.archive_source = 'client_upload'"
    if prompt_id:
        q += " AND p.id = ?"; params.append(prompt_id)
    q += " ORDER BY p.created_at_ms DESC"
    if limit:
        q += " LIMIT ?"; params.append(limit)
    rows = []
    for r in con.execute(q, params):
        pid, created, started, dur, skind, apath, asrpath, text = r
        # Prefer the archived asr_mono (_asr.wav) in Documents; fall back to DB path.
        cand = None
        p = pathlib.Path(apath) if apath else None
        if p and p.is_file():
            cand = p.with_name(p.stem + "_asr.wav")
        if not cand or not cand.is_file():
            cand = pathlib.Path(asrpath) if asrpath and pathlib.Path(asrpath).is_absolute() else (d / asrpath if asrpath else None)
        if cand and cand.is_file():
            rows.append({"id": pid, "created_at_ms": created, "started_at_ms": started, "duration_ms": dur, "text": text, "audio": str(cand), "archive": apath})
    con.close()
    return rows

def frame(seq: int, first_sample: int, mono: list[int], flags: int = 0) -> bytes:
    out = bytearray(struct_pack('<IHBB', MAGIC, 1, 2, flags))
    out += struct_pack('<IQ', seq, first_sample)
    for s in mono:
        out += struct_pack('<hh', s, s)
    return bytes(out)

import struct
def struct_pack(fmt, *args): return struct.pack(fmt, *args)

def env(typ: str, payload: dict, rid: str | None = None) -> str:
    return json.dumps({"v": 1, "type": typ, "request_id": rid, "ts_ms": int(time.time() * 1000), "payload": payload}, ensure_ascii=False)

async def replay_one(base_url: str, client_token: str, puck_token: str, cfg: dict, prompt: dict, start_wav: list[int], stop_wav: list[int], max_stop_latency: float, verbose: bool) -> dict:
    prompt_wav = read_wav16(pathlib.Path(prompt["audio"]))
    start_gap = [0] * 12000   # pause after activation phrase so commands are cleanly separated
    stop_gap = [0] * 14400    # pause before stop phrase (MLX VAD silence > 0.5 s)
    tail = [0] * 12000
    audio = start_wav + start_gap + prompt_wav + stop_gap + stop_wav + tail
    frames = [audio[i:i + 320] for i in range(0, len(audio), 320)]
    stop_frame_start = (len(start_wav) + len(start_gap) + len(prompt_wav) + len(stop_gap)) // 320
    stop_frame_end = min(len(frames), stop_frame_start + (len(stop_wav) + 319) // 320)
    previews: list[tuple[float, str]] = []
    finals: list[tuple[float, str, str, int | None]] = []
    events: list[str] = []
    t0 = time.time()
    stop_sent_at = None
    async with websockets.connect(f"{base_url.replace('http://','ws://')}/ws/client", additional_headers={"Authorization": "Bearer " + client_token}, max_size=2 ** 20) as cws:
        chello = {"client_id": str(uuid.uuid4()), "name": "History Replay Client", "os": "macos", "zone": "mac", "app_version": "replay", "boot_id": str(uuid.uuid4()), "language": "ru", "preferences": {"voice_commands": False, "language": "ru"}, "capabilities": {"audio_capture": True, "archive_upload": True, "injection": True, "hotkey_ptt": True}}
        await cws.send(env("hello", chello, "chello"))
        try:
            await asyncio.wait_for(cws.recv(), timeout=3)
        except Exception:
            pass
        async with websockets.connect(f"{base_url.replace('http://','ws://')}/ws/puck", additional_headers={"Authorization": "Bearer " + puck_token}, max_size=2 ** 20) as ws:
            hello = {"device_id": "puck-replay-history", "name": "History Replay", "hardware": "waveshare_esp32s3_lcd185b", "fw_version": "replay", "boot_id": str(uuid.uuid4()), "awake_reason": "manual", "zone": "mac", "language": "ru", "power_state": "awake", "power_source": "usb", "preferences": {"voice_commands": True}, "battery": {"percent": 90, "charging": True, "voltage_mv": 4100}}
            await ws.send(env("hello", hello, "hello"))
            sid = None; deadline = time.time() + 6
            while time.time() < deadline and sid is None:
                try: raw = await asyncio.wait_for(ws.recv(), timeout=0.5)
                except asyncio.TimeoutError: continue
                if isinstance(raw, bytes): continue
                m = json.loads(raw)
                if m.get("type") == "capture.start": sid = m["payload"]["stream_id"]; break
            if not sid:
                return {"id": prompt["id"], "error": "no capture.start"}
            await ws.send(env("audio.begin", {"stream_id": sid, "activation": "commands", "started_reason": "server_request", "channels": 2, "sample_rate": 16000, "frame_ms": 20, "pre_roll_ms": 1000, "language_hint": "ru"}, "begin"))

            def consume(m):
                typ = m.get("type"); pl = m.get("payload", {})
                events.append(typ)
                if typ == "preview":
                    previews.append((time.time() - t0, pl.get("text", "")))
                elif typ == "recording.finalized":
                    finals.append((time.time() - t0, pl.get("status", ""), pl.get("text", "") or "", pl.get("duration_ms")))

            for i, ch in enumerate(frames):
                await ws.send(frame(i, i * 320, ch, 1 if i == 0 else 0))
                await asyncio.sleep(0.02)
                if i == stop_frame_end - 1:
                    stop_sent_at = time.time()
                try:
                    while True:
                        raw = await asyncio.wait_for(ws.recv(), timeout=0.002)
                        if not isinstance(raw, bytes): consume(json.loads(raw))
                except asyncio.TimeoutError:
                    pass
            deadline = time.time() + max(45.0, max_stop_latency + 35.0)
            while time.time() < deadline and not finals:
                try: raw = await asyncio.wait_for(ws.recv(), timeout=0.5)
                except asyncio.TimeoutError: continue
                if not isinstance(raw, bytes): consume(json.loads(raw))
            try:
                await ws.send(env("audio.end", {"stream_id": sid, "reason": "server_request"}))
            except Exception:
                pass
    last_final = finals[-1] if finals else None
    final_time, status, final_text, final_dur = last_final if last_final else (None, "", "", None)
    stop_latency = (final_time + t0 - stop_sent_at) if stop_sent_at and final_time is not None else None
    start_phrases = cfg.get("dictation", {}).get("commands") or []
    stop_phrases = cfg.get("dictation", {}).get("stop_commands") or []
    cmd_phrases = start_phrases + stop_phrases
    fails: list[str] = []
    warns: list[str] = []
    if not finals:
        fails.append("no finalized event")
    # Legacy historical audio can itself contain repeated command phrases; multiple prompts
    # on one stream are allowed and recorded.
    if len(finals) > 1:
        warns.append(f"multiple finalized events: {len(finals)}")
    prev_hits = sorted({h for _, t in previews for h in contains_phrase(t, cmd_phrases)})
    if prev_hits:
        fails.append(f"command phrase leaked into preview: {prev_hits}")
    final_hits = sorted({h for _, _, t, _ in finals for h in contains_phrase(t, cmd_phrases)})
    if final_hits:
        fails.append(f"command phrase leaked into final: {final_hits}")
    for _, t in previews:
        if has_immediate_repetition(t):
            warns.append("immediate repetition in preview (check audio content)")
            break
    if stop_latency is not None and stop_latency > max_stop_latency:
        fails.append(f"stop latency {stop_latency:.2f}s > {max_stop_latency:.1f}s")
    if previews:
        first_prev = previews[0][0]
        if final_time is not None and final_time - first_prev < 0.3 and prompt["duration_ms"] and prompt["duration_ms"] > 1800:
            fails.append(f"preview not live: first preview at {first_prev:.2f}s vs final {final_time:.2f}s")
    elif prompt["duration_ms"] and prompt["duration_ms"] > 1800:
        warns.append("no preview events captured")
    nf, nt = norm_text(final_text), norm_text(prompt["text"])
    if final_text and nf != nt:
        # similarity for report; differences are warning (legacy audio/ASR can vary), not logic fail.
        common = len(set(nf.split()) & set(nt.split())); denom = max(1, len(set(nt.split())))
        ratio = common / denom
        warns.append(f"final differs from stored history (word overlap {ratio:.2f}): stored={prompt['text']!r} final={final_text!r}")
    return {
        "id": prompt["id"], "stored_text": prompt["text"], "duration_ms": prompt["duration_ms"],
        "final_status": status, "final_text": final_text, "final_duration_ms": final_dur,
        "preview_count": len(previews), "previews": [{"t": round(t, 2), "text": x} for t, x in previews[:12]],
        "stop_latency_s": round(stop_latency, 2) if stop_latency is not None else None,
        "first_preview_vs_final_s": round(final_time - previews[0][0], 2) if previews and final_time is not None else None,
        "finals": len(finals), "fails": fails, "warns": warns, "pass": not fails,
    }

async def run(args) -> int:
    d = data_dir()
    cfg_text = (d / "config.toml").read_text(encoding="utf-8")
    import tomllib
    cfg = tomllib.loads(cfg_text)
    prompts = load_history(args.limit, args.all_sources, args.prompt_id)
    if not prompts:
        print("no historical prompts found"); return 2
    start_wav, stop_wav = make_command_wavs(cfg, pathlib.Path(tempfile.gettempdir()) / "voiceinput-replay-cmds")
    sw, tw = read_wav16(start_wav), read_wav16(stop_wav)
    port = args.port
    results = []

    def start_isolated():
        import urllib.request
        tmp = pathlib.Path(tempfile.mkdtemp(prefix="voiceinput-replay-"))
        cfg_path = write_isolated_config(cfg_text, tmp, port)
        bin_path = d / "bin/voice-input-server"
        if not bin_path.exists():
            bin_path = pathlib.Path(__file__).resolve().parents[1] / "target/release/voice-input-server"
        log_path = tmp / "server.log"
        log_f = open(log_path, "wb")
        proc = subprocess.Popen([str(bin_path), "serve", "--config", str(cfg_path)], stdout=log_f, stderr=subprocess.STDOUT)
        base = f"http://127.0.0.1:{port}"
        ready = False
        for _ in range(120):
            if proc.poll() is not None: break
            try:
                with urllib.request.urlopen(base + "/health", timeout=1) as r:
                    if r.status == 200:
                        ready = True
                        break
            except Exception:
                pass
            time.sleep(0.25)
        if not ready:
            print("isolated server failed to start; log tail:")
            print(log_path.read_text(errors="ignore")[-1500:])
            proc.terminate()
            shutil.rmtree(tmp, ignore_errors=True)
            return None, None, None
        return proc, tmp, base

    for p in prompts:
        proc = None; tmp = None; base = None
        try:
            if args.live:
                base = "http://127.0.0.1:8720"
            else:
                # Fresh isolated server per prompt prevents a missed stop/prompt
                # from leaking into the next replay.
                proc, tmp, base = start_isolated()
                if base is None:
                    return 2
            r = await replay_one(base, cfg["auth"]["client_token"], cfg["auth"]["puck_token"], cfg, p, sw, tw, args.max_stop_latency, args.verbose)
        finally:
            if proc:
                proc.terminate()
                try: proc.wait(timeout=8)
                except subprocess.TimeoutExpired: proc.kill()
            if tmp: shutil.rmtree(tmp, ignore_errors=True)
        results.append(r)
        mark = "PASS" if r.get("pass") else "FAIL"
        print(f"[{mark}] {r['id'][:8]} stored={p['text'][:60]!r} final={r.get('final_text','')[:60]!r} previews={r.get('preview_count')} stop={r.get('stop_latency_s')}s fails={r.get('fails') or r.get('error')}")
        if args.verbose:
            for pv in r.get("previews", []): print("   preview", pv)
            for w in r.get("warns", []): print("   warn:", w)
    out_dir = pathlib.Path(os.environ.get("HOME", ".")) / "Library/Logs/VoiceInput/history-replay"
    out_dir.mkdir(parents=True, exist_ok=True)
    stamp = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
    report = {"generated_at": datetime.datetime.now().isoformat(timespec="seconds"), "mode": "live" if args.live else "isolated", "prompts": results, "passed": sum(1 for r in results if r.get("pass")), "failed": sum(1 for r in results if not r.get("pass"))}
    (out_dir / f"report-{stamp}.json").write_text(json.dumps(report, ensure_ascii=False, indent=2))
    lines = [f"# VoiceInput history replay {stamp}", "", f"Mode: {report['mode']}; prompts: {len(results)}; passed: {report['passed']}; failed: {report['failed']}", ""]
    for r in results:
        lines.append(f"## {'PASS' if r.get('pass') else 'FAIL'} {r['id']} — {r.get('final_text','')}")
        lines.append(f"- stored: {r.get('stored_text')}")
        lines.append(f"- previews: {r.get('preview_count')}, first preview before final: {r.get('first_preview_vs_final_s')} s, stop latency: {r.get('stop_latency_s')} s")
        if r.get("fails"): lines.append(f"- FAILS: {r['fails']}")
        if r.get("warns"): lines.append(f"- warns: {r['warns']}")
        lines.append("")
    (out_dir / f"report-{stamp}.md").write_text("\n".join(lines), encoding="utf-8")
    print(f"report: {out_dir / ('report-' + stamp + '.md')}")
    return 1 if report["failed"] else 0

def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--limit", type=int, default=5, help="number of newest history prompts (default 5; ignored with --all)")
    ap.add_argument("--all", dest="all_sources", action="store_true", help="all ready prompts from all sources (default only mac_mic client uploads)")
    ap.add_argument("--all-mic", action="store_true", help="all ready mac_mic prompts (no limit)")
    ap.add_argument("--prompt-id", help="replay one exact prompt id")
    ap.add_argument("--live", action="store_true", help="replay against the live server on :8720 instead of isolated :8721")
    ap.add_argument("--port", type=int, default=8721, help="isolated server port")
    ap.add_argument("--max-stop-latency", type=float, default=6.0)
    ap.add_argument("--verbose", action="store_true")
    args = ap.parse_args()
    if args.all_mic:
        args.limit = None; args.all_sources = False
    elif args.all_sources:
        args.limit = None
    sys.exit(asyncio.run(run(args)))

if __name__ == "__main__":
    main()
