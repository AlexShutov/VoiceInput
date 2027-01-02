#!/usr/bin/env python3
"""Test for scripts/plan_sync.py using temporary canonical/copy trees."""
import subprocess
import sys
import tempfile
from pathlib import Path

SCRIPT = Path(__file__).with_name("plan_sync.py")


def run(*args):
    return subprocess.run([sys.executable, str(SCRIPT), *args], capture_output=True, text=True)


def main():
    with tempfile.TemporaryDirectory() as tmp:
        c = Path(tmp) / "plans"
        d = Path(tmp) / "copy"
        (c / "server").mkdir(parents=True)
        (d / "server").mkdir(parents=True)
        (c / "PLAN.md").write_text("canonical\n")
        (c / "server" / "01.md").write_text("new\n")
        (c / "GLM5_FULL_SYSTEM_PLAN.md").write_text("history only\n")
        (d / "server" / "01.md").write_text("old\n")
        (d / "server" / "extra.md").write_text("stale\n")
        r = run("check", "--canonical", str(c), "--copy", str(d))
        assert r.returncode == 1, r
        assert "drifted" in r.stdout and "missing" in r.stdout and "extra" in r.stdout, r.stdout
        r = run("sync", "--canonical", str(c), "--copy", str(d))
        assert r.returncode == 0, r
        r = run("check", "--canonical", str(c), "--copy", str(d))
        assert r.returncode == 0, r
        assert (d / "PLAN.md").read_text() == "canonical\n"
        assert not (d / "GLM5_FULL_SYSTEM_PLAN.md").exists()
        assert not (d / "server" / "extra.md").exists()
        print("plan_sync tests passed")


if __name__ == "__main__":
    main()
