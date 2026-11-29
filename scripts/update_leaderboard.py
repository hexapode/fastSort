#!/usr/bin/env python3
"""Updates the Frontier & Contributor Leaderboard section in README.md from scorecard.callgrind.json."""
import json
import subprocess
import sys
from collections import Counter
from pathlib import Path

README = Path("README.md")
START_MARKER = "<!-- LEADERBOARD_START -->"
END_MARKER = "<!-- LEADERBOARD_END -->"


def git_last_author(path: str) -> tuple[str, str]:
    try:
        out = subprocess.check_output(
            ["git", "log", "-1", "--format=%an|%h", "--", path],
            text=True,
            stderr=subprocess.DEVNULL,
        ).strip()
        if "|" in out:
            author, sha = out.split("|", 1)
            return author, sha
    except Exception:
        pass
    return "baseline", "-"


def main():
    scorecard_path = Path(sys.argv[1] if len(sys.argv) > 1 else "scorecard.callgrind.json")
    if not scorecard_path.exists():
        print(f"Scorecard {scorecard_path} not found; skipping leaderboard update.")
        return

    data = json.load(open(scorecard_path))
    entries = data.get("entries", {})
    mode = data.get("mode", "unknown")

    authors = Counter()
    rows = []
    for target in sorted(entries.keys()):
        score = entries[target]["score"]
        algo_path = f"fast_sort/src/algos/{target}.rs"
        author, sha = git_last_author(algo_path)
        authors[author] += 1
        rows.append(
            f"| [`{target}`]({algo_path}) | `{score:,.0f}` | {author} | `{sha}` |"
        )

    lines = [
        START_MARKER,
        f"_Evaluation engine: `{mode}` (lower is better; 0.00% host-load noise)_",
        "",
        "### Top Contributors (Current Frontier Holders)",
        "",
        "| Contributor | Frontier Cells Held |",
        "| :--- | ---: |",
    ]
    for author, count in authors.most_common():
        lines.append(f"| **{author}** | {count} |")

    lines.extend([
        "",
        "### Current Frontier (`Estimated Cycles`)",
        "",
        "| Triplet (`type_input_mem`) | Est. Cycles | Record Holder | Commit |",
        "| :--- | ---: | :--- | :--- |",
    ])
    lines.extend(rows)
    lines.append(END_MARKER)

    block = "\n".join(lines)
    content = README.read_text()
    if START_MARKER in content and END_MARKER in content:
        before = content.split(START_MARKER)[0]
        after = content.split(END_MARKER)[1]
        README.write_text(before + block + after)
        print(f"Updated leaderboard in {README} ({len(rows)} frontier cells).")
    else:
        print("Markers not found in README.md", file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
