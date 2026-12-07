#!/usr/bin/env python3
"""Sync the canonical skill authoring guide into distributed mirrors."""
import argparse
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "lumi-tester/ai/codex-skill/lumi-tester-agent/references/authoring-guide.md"
DESTINATIONS = [
    ROOT / "lumi-tester/ai/antigravity-skill/lumi-tester-agent/references/authoring-guide.md",
    ROOT / ".agents/skills/lumi-tester-agent/references/authoring-guide.md",
    ROOT / "lumi-tester-mcp/resources/authoring-guide.md",
]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    content = SOURCE.read_bytes()
    mismatches = []
    for path in DESTINATIONS:
        if not path.exists() or path.read_bytes() != content:
            if args.check:
                mismatches.append(str(path.relative_to(ROOT)))
            else:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(content)
    if mismatches:
        parser.exit(1, "Authoring guide is out of sync: " + ", ".join(mismatches) + "\n")
    print("Authoring guide copies are in sync.")


if __name__ == "__main__":
    main()
