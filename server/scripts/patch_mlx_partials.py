#!/usr/bin/env python3
"""Patch mlx-audio realtime endpoint to emit periodic partial updates while speech continues.

Upstream mlx-audio (commit 264110a) processes an initial 1.5 s partial once and then only
final chunks (silence > 0.5 s or 5 s buffer), so live dictation preview appeared only at
the end of a short utterance. This script backs up server.py and makes partial updates
repeat as the buffer grows (~0.8 s interval, >=0.5 s new audio), without clearing the buffer.
Usage: python3 patch_mlx_partials.py [path/to/mlx_audio/server.py]
"""
import pathlib
import shutil
import sys
import time

def main():
    if len(sys.argv) > 1:
        path = pathlib.Path(sys.argv[1])
    else:
        path = pathlib.Path.home() / "Library/Application Support/VoiceInputServer/mlx-venv/lib/python3.13/site-packages/mlx_audio/server.py"
    text = path.read_text(encoding="utf-8")
    if "partial_interval_seconds = 1.4" in text:
        print("already patched:", path)
        return
    if "partial_interval_seconds = 0.8" in text:
        text = text.replace("partial_interval_seconds = 0.8", "partial_interval_seconds = 1.4")
        text = text.replace("len(audio_buffer) - last_partial_size >= int(sample_rate * 0.5)", "len(audio_buffer) - last_partial_size >= int(sample_rate * 0.9)")
        path.write_text(text, encoding="utf-8")
        print("updated interval to 1.4s/0.9s:", path)
        return
    backup = path.with_name(path.name + ".bak." + str(int(time.time())))
    shutil.copy2(path, backup)
    reps = [
        (
            "        initial_chunk_processed = False  # Track if we've processed the initial chunk\n",
            "        initial_chunk_processed = False  # Track if we've processed the initial chunk\n"
            "        partial_interval_seconds = 1.4  # VoiceInput: periodic live partial updates\n"
            "        last_partial_time = 0.0\n"
            "        last_partial_size = 0\n",
        ),
        (
            "                        not initial_chunk_processed\n"
            "                        and len(audio_buffer) >= initial_chunk_size\n"
            "                        and has_speech  # Only if we're still detecting speech\n",
            "                        len(audio_buffer) >= initial_chunk_size\n"
            "                        and has_speech  # Only if we're still detecting speech\n"
            "                        and len(audio_buffer) > last_partial_size\n"
            "                        and (\n"
            "                            last_partial_size == 0\n"
            "                            or (\n"
            "                                len(audio_buffer) - last_partial_size >= int(sample_rate * 0.9)\n"
            "                                and current_time - last_partial_time >= partial_interval_seconds\n"
            "                            )\n"
            "                        )\n",
        ),
        (
            "                    process_size = initial_chunk_size\n"
            "                    audio_array = np.array(audio_buffer[:process_size])\n"
            "                    initial_chunk_processed = True\n",
            "                    process_size = len(audio_buffer)\n"
            "                    audio_array = np.array(audio_buffer)\n"
            "                    initial_chunk_processed = True\n"
            "                    last_partial_time = current_time\n"
            "                    last_partial_size = len(audio_buffer)\n",
        ),
        (
            "                        audio_buffer = []\n"
            "                        initial_chunk_processed = False\n",
            "                        audio_buffer = []\n"
            "                        initial_chunk_processed = False\n"
            "                        last_partial_time = 0.0\n"
            "                        last_partial_size = 0\n",
        ),
    ]
    for old, new in reps:
        if old not in text:
            raise SystemExit(f"pattern not found in {path}: {old[:60]!r}")
        text = text.replace(old, new, 1)
    path.write_text(text, encoding="utf-8")
    print("patched", path, "backup", backup)

if __name__ == "__main__":
    main()
