#!/usr/bin/env python3
"""Keep plans/** (canonical) and claude_plan/full_plan/** copies in sync.

Usage:
  scripts/plan_sync.py check [--canonical DIR] [--copy DIR]
  scripts/plan_sync.py sync  [--canonical DIR] [--copy DIR]

Canonical source is plans/**; only directories also existing in the copy
(protocol, server, mac-client, device_s3, windows-client, biometric) and
PLAN.md are synchronized. Historical GLM5_*/GLM_ANALYSIS files stay in plans only.
"""
import argparse
import filecmp
import shutil
import sys
from pathlib import Path

SYNC_DIRS = ("protocol", "server", "mac-client", "device_s3", "windows-client", "biometric")
SYNC_FILES = ("PLAN.md",)


def canonical_files(canonical: Path):
    for name in SYNC_FILES:
        p = canonical / name
        if p.is_file():
            yield Path(name)
    for d in SYNC_DIRS:
        root = canonical / d
        if root.is_dir():
            for p in sorted(root.rglob("*")):
                if p.is_file():
                    yield p.relative_to(canonical)


def copy_files(copy: Path):
    for name in SYNC_FILES:
        p = copy / name
        if p.is_file():
            yield Path(name)
    for d in SYNC_DIRS:
        root = copy / d
        if root.is_dir():
            for p in sorted(root.rglob("*")):
                if p.is_file():
                    yield p.relative_to(copy)


def check(canonical: Path, copy: Path):
    problems = []
    for rel in canonical_files(canonical):
        dst = copy / rel
        if not dst.exists():
            problems.append(f"missing in copy: {rel}")
        elif not filecmp.cmp(canonical / rel, dst, shallow=False):
            problems.append(f"drifted: {rel}")
    for rel in copy_files(copy):
        if not (canonical / rel).exists():
            problems.append(f"extra in copy: {rel}")
    return problems


def sync(canonical: Path, copy: Path):
    for rel in canonical_files(canonical):
        dst = copy / rel
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(canonical / rel, dst)
    for rel in list(copy_files(copy)):
        if not (canonical / rel).exists():
            (copy / rel).unlink()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("mode", choices=("check", "sync"))
    ap.add_argument("--canonical", default="plans")
    ap.add_argument("--copy", default="claude_plan/full_plan")
    a = ap.parse_args()
    canonical, copy = Path(a.canonical), Path(a.copy)
    if a.mode == "check":
        problems = check(canonical, copy)
        if problems:
            print("\n".join(problems))
            return 1
        print("plan copies are in sync")
        return 0
    sync(canonical, copy)
    print("plan copies synchronized")
    return 0


if __name__ == "__main__":
    sys.exit(main())
