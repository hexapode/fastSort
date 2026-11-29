#!/usr/bin/env python3
"""Updates the Frontier & Contributor Leaderboard section in README.md.

Columns:
| Triplet | Est. Cycles | Rust std | vs std | Record Holder | PR | Since |
"""
import json
import os
import re
import subprocess
import sys
from collections import Counter
from pathlib import Path

README = Path("README.md")
REPO = os.environ.get("GITHUB_REPOSITORY", "hexapode/fastSort")
START_MARKER = "<!-- LEADERBOARD_START -->"
END_MARKER = "<!-- LEADERBOARD_END -->"

TYPES = ["int", "float", "str", "by"]
CALLGRIND_PAIRS = [("1k", "1k"), ("1m", "1k"), ("1m", "1m")]
SCALE_PAIRS = [
    ("10m", "1k"), ("10m", "1m"), ("10m", "10m"),
    ("100m", "1k"), ("100m", "1m"), ("100m", "10m"), ("100m", "100m"),
    ("1g", "1k"), ("1g", "1m"), ("1g", "10m"), ("1g", "100m"), ("1g", "1g"),
]

_SHA_LOGIN_CACHE: dict[str, str] = {}


def resolve_github_login(sha: str, fallback_name: str) -> str:
    if sha in _SHA_LOGIN_CACHE:
        return _SHA_LOGIN_CACHE[sha]
    try:
        login = subprocess.check_output(
            ["gh", "api", f"repos/{REPO}/commits/{sha}", "--jq", ".author.login"],
            text=True,
            stderr=subprocess.DEVNULL,
        ).strip()
        if login and login != "null":
            _SHA_LOGIN_CACHE[sha] = login
            return login
    except Exception:
        pass
    _SHA_LOGIN_CACHE[sha] = fallback_name
    return fallback_name


def git_meta(path: str) -> tuple[str, str, str, str]:
    """Returns (github_login, pr_link_md, date_yyyy_mm_dd, full_sha)."""
    try:
        out = subprocess.check_output(
            ["git", "log", "-1", "--format=%H|%h|%an|%cs|%s", "--", path],
            text=True,
            stderr=subprocess.DEVNULL,
        ).strip()
        full_sha, short_sha, author_name, date_str, subject = out.split("|", 4)
        login = resolve_github_login(full_sha, author_name)
        m = re.search(r"\(#(\d+)\)\s*$", subject)
        pr_num = m.group(1) if m else ""
        if not pr_num:
            try:
                api_pr = subprocess.check_output(
                    ["gh", "api", f"repos/{REPO}/commits/{full_sha}/pulls", "--jq", ".[0].number"],
                    text=True,
                    stderr=subprocess.DEVNULL,
                ).strip()
                if api_pr and api_pr != "null":
                    pr_num = api_pr
            except Exception:
                pass
        if pr_num:
            pr_md = f"[#{pr_num}](https://github.com/{REPO}/pull/{pr_num})"
        else:
            pr_md = f"[`{short_sha}`](https://github.com/{REPO}/commit/{full_sha})"
        return login, pr_md, date_str, full_sha
    except Exception:
        return "baseline", "—", "—", ""


def fmt_handle(login: str) -> str:
    if re.fullmatch(r"[A-Za-z0-9-]+", login):
        return f"[@{login}](https://github.com/{login})"
    return login


def main():
    cg_path = Path(sys.argv[1] if len(sys.argv) > 1 else "scorecard.callgrind.json")
    std_path = Path(sys.argv[2] if len(sys.argv) > 2 else "scorecard.std.json")

    cg_entries = json.load(open(cg_path)).get("entries", {}) if cg_path.exists() else {}
    std_entries = json.load(open(std_path)).get("entries", {}) if std_path.exists() else {}

    authors = Counter()

    def build_rows(pairs):
        rows = []
        for dtype in TYPES:
            for in_s, mem_s in pairs:
                target = f"{dtype}_{in_s}_{mem_s}"
                algo_path = f"fast_sort/src/algos/{target}.rs"
                entry = cg_entries.get(target)
                std_entry = std_entries.get(target)

                if entry:
                    cycles = entry["score"]
                    cycles_md = f"`{cycles:,.0f}`"
                else:
                    cycles = None
                    cycles_md = "—"

                if std_entry:
                    std_cycles = std_entry["score"]
                    std_md = f"`{std_cycles:,.0f}`"
                else:
                    std_cycles = None
                    std_md = "—"

                if cycles and std_cycles and cycles > 0:
                    ratio = std_cycles / cycles
                    vs_std_md = f"**{ratio:.2f}x**" if ratio >= 1.0 else f"{ratio:.2f}x"
                else:
                    vs_std_md = "—"

                login, pr_md, date_str, _ = git_meta(algo_path)
                if entry and "(#" in pr_md:
                    authors[login] += 1
                elif entry:
                    authors[login] += 1

                rows.append(
                    f"| [`{target}`]({algo_path}) | {cycles_md} | {std_md} | {vs_std_md} | {fmt_handle(login)} | {pr_md} | {date_str} |"
                )
        return rows

    cg_rows = build_rows(CALLGRIND_PAIRS)
    scale_rows = build_rows(SCALE_PAIRS)

    lines = [
        START_MARKER,
        "_Deterministic evaluation via Valgrind Callgrind (`Estimated Cycles`, lower is better; 0.00% host-load noise). `vs std` > `1.00x` beats Rust's `slice::sort_unstable`._",
        "",
        "### Top Contributors (Current Frontier Holders)",
        "",
        "| Contributor | Frontier Cells Held |",
        "| :--- | ---: |",
    ]
    for login, count in authors.most_common():
        lines.append(f"| {fmt_handle(login)} | {count} |")

    lines.extend([
        "",
        "### Current Frontier — `1k` & `1m` (Callgrind `Estimated Cycles`)",
        "",
        "| Triplet (`type_input_mem`) | Est. Cycles | Rust std | vs std | Record Holder | PR | Since |",
        "| :--- | ---: | ---: | ---: | :--- | :--- | :--- |",
    ])
    lines.extend(cg_rows)

    lines.extend([
        "",
        "<details>",
        "<summary><strong>Current Frontier — <code>10m</code>, <code>100m</code> &amp; <code>1g</code> (48 triplets)</strong></summary>",
        "",
        "| Triplet (`type_input_mem`) | Est. Cycles | Rust std | vs std | Record Holder | PR | Since |",
        "| :--- | ---: | ---: | ---: | :--- | :--- | :--- |",
    ])
    lines.extend(scale_rows)
    lines.extend([
        "",
        "</details>",
        END_MARKER,
    ])

    block = "\n".join(lines)
    content = README.read_text()
    if START_MARKER in content and END_MARKER in content:
        before = content.split(START_MARKER)[0]
        after = content.split(END_MARKER)[1]
        README.write_text(before + block + after)
        print(f"Updated leaderboard in {README} ({len(cg_rows)} Callgrind + {len(scale_rows)} scale cells).")
    else:
        print("Markers not found in README.md", file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
