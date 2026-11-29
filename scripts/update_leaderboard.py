#!/usr/bin/env python3
"""Updates the Frontier & Contributor Leaderboard section in README.md.

- Always resolves record holders to GitHub `@handle` links (via `gh api` + noreply email fallback).
- Displays `1k` & `1m` Callgrind Frontier (`Est. Cycles`, `Rust std`, `vs std`) AND
  `10m`, `100m`, `1g`, `10g` Scale Frontier (`vs std` native speedup).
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
    ("10g", "1k"), ("10g", "1m"), ("10g", "10m"), ("10g", "100m"), ("10g", "1g"), ("10g", "10g"),
    ("100g", "1k"), ("100g", "1m"), ("100g", "10m"), ("100g", "100m"), ("100g", "1g"), ("100g", "10g"),
]

_SHA_LOGIN_CACHE: dict[str, str] = {}
_SHA_PR_CACHE: dict[str, str] = {}


def resolve_github_login(sha: str, email: str, fallback_name: str) -> str:
    if sha in _SHA_LOGIN_CACHE:
        return _SHA_LOGIN_CACHE[sha]
    # 1. Try GitHub API (works whenever GH_TOKEN or `gh auth` is available)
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
    # 2. Extract handle from GitHub noreply email (`12345+handle@users.noreply.github.com`)
    m = re.match(r"^(?:\d+\+)?([A-Za-z0-9-]+)@users\.noreply\.github\.com$", email.strip())
    if m:
        _SHA_LOGIN_CACHE[sha] = m.group(1)
        return m.group(1)
    # 3. Fallback to repo owner if commit is by repo owner's local git name
    if "pierre" in fallback_name.lower() or "doulcet" in fallback_name.lower():
        _SHA_LOGIN_CACHE[sha] = "hexapode"
        return "hexapode"
    _SHA_LOGIN_CACHE[sha] = fallback_name
    return fallback_name


def resolve_pr_md(full_sha: str, short_sha: str, subject: str) -> str:
    if full_sha in _SHA_PR_CACHE:
        return _SHA_PR_CACHE[full_sha]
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
    md = (
        f"[#{pr_num}](https://github.com/{REPO}/pull/{pr_num})"
        if pr_num
        else f"[`{short_sha}`](https://github.com/{REPO}/commit/{full_sha})"
    )
    _SHA_PR_CACHE[full_sha] = md
    return md


def git_meta(path: str) -> tuple[str, str, str]:
    """Returns (github_login, pr_link_md, date_yyyy_mm_dd)."""
    try:
        out = subprocess.check_output(
            ["git", "log", "-1", "--format=%H|%h|%an|%ae|%cs|%s", "--", path],
            text=True,
            stderr=subprocess.DEVNULL,
        ).strip()
        full_sha, short_sha, author_name, author_email, date_str, subject = out.split("|", 5)
        login = resolve_github_login(full_sha, author_email, author_name)
        pr_md = resolve_pr_md(full_sha, short_sha, subject)
        return login, pr_md, date_str
    except Exception:
        return "hexapode", "—", "—"


def fmt_handle(login: str) -> str:
    if re.fullmatch(r"[A-Za-z0-9-]+", login):
        return f"[@{login}](https://github.com/{login})"
    return login


def main():
    cg_path = Path(sys.argv[1] if len(sys.argv) > 1 else "scorecard.callgrind.json")
    std_path = Path(sys.argv[2] if len(sys.argv) > 2 else "scorecard.std.json")
    scale_path = Path(sys.argv[3] if len(sys.argv) > 3 else "scorecard.scale.json")

    cg_entries = json.load(open(cg_path)).get("entries", {}) if cg_path.exists() else {}
    std_entries = json.load(open(std_path)).get("entries", {}) if std_path.exists() else {}
    scale_entries = json.load(open(scale_path)).get("entries", {}) if scale_path.exists() else {}

    authors = Counter()

    cg_rows = []
    for dtype in TYPES:
        for in_s, mem_s in CALLGRIND_PAIRS:
            target = f"{dtype}_{in_s}_{mem_s}"
            algo_path = f"fast_sort/src/algos/{target}.rs"
            entry = cg_entries.get(target)
            std_entry = std_entries.get(target)

            cycles = entry["score"] if entry else None
            std_cycles = std_entry["score"] if std_entry else None
            cycles_md = f"`{cycles:,.0f}`" if cycles else "—"
            std_md = f"`{std_cycles:,.0f}`" if std_cycles else "—"
            if cycles and std_cycles and cycles > 0:
                ratio = std_cycles / cycles
                vs_std_md = f"**{ratio:.2f}x**" if ratio >= 1.0 else f"{ratio:.2f}x"
            else:
                vs_std_md = "—"

            login, pr_md, date_str = git_meta(algo_path)
            if entry:
                authors[login] += 1

            cg_rows.append(
                f"| [`{target}`]({algo_path}) | {cycles_md} | {std_md} | {vs_std_md} | {fmt_handle(login)} | {pr_md} | {date_str} |"
            )

    scale_rows = []
    for dtype in TYPES:
        for in_s, mem_s in SCALE_PAIRS:
            target = f"{dtype}_{in_s}_{mem_s}"
            algo_path = f"fast_sort/src/algos/{target}.rs"
            entry = scale_entries.get(target)
            if entry and entry["score"] > 0:
                # Native scorecard stores candidate/std (lower is better); invert to show speedup vs std.
                speedup = 1.0 / entry["score"]
                vs_std_md = f"**{speedup:.2f}x**" if speedup >= 1.0 else f"{speedup:.2f}x"
            else:
                vs_std_md = "—"

            login, pr_md, date_str = git_meta(algo_path)
            authors[login] += 1
            scale_rows.append(
                f"| [`{target}`]({algo_path}) | {vs_std_md} | {fmt_handle(login)} | {pr_md} | {date_str} |"
            )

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
        "<summary><strong>Current Frontier — <code>10m</code>, <code>100m</code>, <code>1g</code>, <code>10g</code> &amp; <code>100g</code> (96 scale triplets, native vs <code>std</code>)</strong></summary>",
        "",
        "| Triplet (`type_input_mem`) | vs std (native) | Record Holder | PR | Since |",
        "| :--- | ---: | :--- | :--- | :--- |",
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
