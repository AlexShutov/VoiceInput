#!/usr/bin/env python3
"""Patch mlx-audio /v1/realtime to forward a `language` query parameter to
`model.create_streaming_session(...)` (TinyASR supports language=..., its default is en).
Idempotent, keeps a backup next to server.py.
Usage: python3 patch_mlx_realtime_language.py [path/to/mlx_audio/server.py]
"""
import pathlib, shutil, sys, time

def main():
    path = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else pathlib.Path.home() / "Library/Application Support/VoiceInputServer/mlx-venv/lib/python3.13/site-packages/mlx_audio/server.py"
    text = path.read_text(encoding="utf-8")
    if 'language: Optional[str] = None' in text and 'requested_language = websocket.query_params.get("language")' in text:
        print("already patched:", path); return
    backup = path.with_name(path.name + ".bak.lang." + str(int(time.time())))
    shutil.copy2(path, backup)
    old_fn = '''def _open_streaming_session(
    model, *, temperature: float, delay_ms: Optional[int]
) -> StreamingSession:
    """Open a streaming session, forwarding ``transcription_delay_ms`` only to
    models that declare the parameter.
    """
    kwargs: dict = {"temperature": temperature}
    if delay_ms is not None:
        sig = inspect.signature(model.create_streaming_session)
        if "transcription_delay_ms" in sig.parameters:
            kwargs["transcription_delay_ms"] = delay_ms
    return model.create_streaming_session(**kwargs)'''
    new_fn = '''def _open_streaming_session(
    model, *, temperature: float, delay_ms: Optional[int], language: Optional[str] = None
) -> StreamingSession:
    """Open a streaming session, forwarding ``transcription_delay_ms`` and
    optional ``language`` only to models that declare those parameters.
    """
    kwargs: dict = {"temperature": temperature}
    sig = inspect.signature(model.create_streaming_session)
    if delay_ms is not None and "transcription_delay_ms" in sig.parameters:
        kwargs["transcription_delay_ms"] = delay_ms
    if language and "language" in sig.parameters:
        kwargs["language"] = language
    return model.create_streaming_session(**kwargs)'''
    if old_fn not in text:
        raise SystemExit("old _open_streaming_session not found")
    text = text.replace(old_fn, new_fn, 1)
    old_line = '    transcription_delay_ms = _default_transcription_delay_ms()\n'
    new_line = old_line + '    requested_language = websocket.query_params.get("language")\n'
    if old_line not in text:
        raise SystemExit("delay init line not found")
    text = text.replace(old_line, new_line, 1)
    # every session reopen inside /v1/realtime websocket handler
    # Every `_open_streaming_session(...)` call inside the /v1/realtime handler passes
    # delay_ms=transcription_delay_ms; add the language kwarg next to it (3 call sites).
    before = text.count('delay_ms=transcription_delay_ms')
    text = text.replace('delay_ms=transcription_delay_ms', 'delay_ms=transcription_delay_ms, language=requested_language')
    if text.count('language=requested_language') < 3 or before < 3:
        raise SystemExit(f"expected >=3 language call sites, got {text.count('language=requested_language')} (before={before})")
    path.write_text(text, encoding="utf-8")
    print("patched", path, "backup", backup)

if __name__ == "__main__":
    main()
