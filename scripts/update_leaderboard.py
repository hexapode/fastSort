#!/usr/bin/env python3
"""Updates the unified 64-cell Frontier & Contributor Leaderboard in README.md (no collapse)."""
import json
import math
import os
import re
import subprocess
import sys
from collections import Counter
from pathlib import Path

README = Path("README.md")
REPO = os.environ.get("GITHUB_REPOSITORY", "hexapode/fastSort")
HEADLINE_START = "<!-- HEADLINE_METRIC_START -->"
HEADLINE_END = "<!-- HEADLINE_METRIC_END -->"
START_MARKER = "<!-- LEADERBOARD_START -->"
END_MARKER = "<!-- LEADERBOARD_END -->"

TYPES = ["int", "float", "str", "by"]

# 36 realistic (input_size, mem_budget) cells x 4 types = 144 frontier cells in one unified table.
FRONTIER_PAIRS = [
    ("1k", "1k"),
    ("10k", "1k"), ("10k", "10k"),
    ("100k", "1k"), ("100k", "10k"), ("100k", "100k"),
    ("1m", "1k"), ("1m", "10k"), ("1m", "100k"), ("1m", "1m"),
    ("10m", "1k"), ("10m", "10k"), ("10m", "100k"), ("10m", "1m"), ("10m", "10m"),
    ("100m", "1k"), ("100m", "1m"), ("100m", "10m"), ("100m", "100m"),
    ("1g", "1k"), ("1g", "1m"), ("1g", "10m"), ("1g", "100m"), ("1g", "1g"),
    ("10g", "1k"), ("10g", "1m"), ("10g", "10m"), ("10g", "100m"), ("10g", "1g"), ("10g", "10g"),
    ("100g", "1k"), ("100g", "1m"), ("100g", "10m"), ("100g", "100m"), ("100g", "1g"), ("100g", "10g"),
]

_SHA_LOGIN_CACHE: dict[str, str] = {}
_AUTHOR_LOGIN_CACHE: dict[tuple[str, str], str] = {}
_SHA_PR_CACHE: dict[str, str] = {}


def resolve_github_login(sha: str, email: str, fallback_name: str) -> str:
    if sha in _SHA_LOGIN_CACHE:
        return _SHA_LOGIN_CACHE[sha]
    author_key = (email.strip().lower(), fallback_name.strip().lower())
    if author_key in _AUTHOR_LOGIN_CACHE:
        login = _AUTHOR_LOGIN_CACHE[author_key]
        _SHA_LOGIN_CACHE[sha] = login
        return login
    m = re.match(r"^(?:\d+\+)?([A-Za-z0-9-]+)@users\.noreply\.github\.com$", email.strip())
    if m:
        login = m.group(1)
        _AUTHOR_LOGIN_CACHE[author_key] = login
        _SHA_LOGIN_CACHE[sha] = login
        return login
    if "pierre" in fallback_name.lower() or "doulcet" in fallback_name.lower():
        _AUTHOR_LOGIN_CACHE[author_key] = "hexapode"
        _SHA_LOGIN_CACHE[sha] = "hexapode"
        return "hexapode"
    try:
        login = subprocess.check_output(
            ["gh", "api", f"repos/{REPO}/commits/{sha}", "--jq", ".author.login"],
            text=True,
            stderr=subprocess.DEVNULL,
        ).strip()
        if login and login != "null":
            _AUTHOR_LOGIN_CACHE[author_key] = login
            _SHA_LOGIN_CACHE[sha] = login
            return login
    except Exception:
        pass
    _AUTHOR_LOGIN_CACHE[author_key] = fallback_name
    _SHA_LOGIN_CACHE[sha] = fallback_name
    return fallback_name


def resolve_pr_md(full_sha: str, short_sha: str, subject: str) -> str:
    if full_sha in _SHA_PR_CACHE:
        return _SHA_PR_CACHE[full_sha]
    m = re.search(r"\(#(\d+)\)", subject)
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
    rows = []
    all_ratios: list[float] = []
    scored_count = 0
    beat_std_count = 0

    for dtype in TYPES:
        for in_s, mem_s in FRONTIER_PAIRS:
            target = f"{dtype}_{in_s}_{mem_s}"
            algo_path = f"fast_sort/src/algos/{target}.rs"
            cg = cg_entries.get(target)
            std = std_entries.get(target)
            sc = scale_entries.get(target)

            ratio: float | None = None
            if cg:
                cycles = cg["score"]
                cycles_md = f"`{cycles:,.0f} cyc`"
                if std and cycles > 0:
                    std_md = f"`{std['score']:,.0f} cyc`"
                    ratio = std["score"] / cycles
                    vs_std_md = f"**{ratio:.2f}x**" if ratio >= 1.0 else f"{ratio:.2f}x"
                else:
                    std_md = "—"
                    vs_std_md = "—"
            elif sc and sc["score"] > 0:
                c_ms = sc.get("cand_ms")
                s_ms = sc.get("std_ms")
                if c_ms is not None and s_ms is not None:
                    cycles_md = f"`{c_ms/1000:.2f} s`" if c_ms >= 1000 else f"`{c_ms:.1f} ms`"
                    std_md = f"`{s_ms/1000:.2f} s`" if s_ms >= 1000 else f"`{s_ms:.1f} ms`"
                else:
                    cycles_md = "_native_"
                    std_md = "_native_"
                ratio = 1.0 / sc["score"]
                vs_std_md = f"**{ratio:.2f}x**" if ratio >= 1.0 else f"{ratio:.2f}x"
            else:
                cycles_md = "_external_" if in_s == "100g" else "—"
                std_md = "—"
                vs_std_md = "—"

            if ratio is not None and ratio > 0:
                scored_count += 1
                if ratio > 1.0:
                    beat_std_count += 1
                all_ratios.append(ratio)
            else:
                # Assume 1.00x (baseline Rust std) for cells with no measurement yet.
                all_ratios.append(1.0)

            login, pr_md, date_str = git_meta(algo_path)
            authors[login] += 1

            rows.append(
                f"| [`{target}`]({algo_path}) | {cycles_md} | {std_md} | {vs_std_md} | {fmt_handle(login)} | {pr_md} | {date_str} |"
            )

    total_cells = len(all_ratios)
    unscored_count = total_cells - scored_count
    overall_geomean = (
        math.exp(sum(math.log(r) for r in all_ratios) / total_cells) if total_cells else 1.0
    )

    headline_block = "\n".join([
        HEADLINE_START,
        f"### ⚡ Overall Speedup vs Default Rust: **{overall_geomean:.2f}x**",
        f"> Geometric mean across all **{total_cells}** `(type, input_size, mem_budget)` frontier cells (**{scored_count}** scored, **{unscored_count}** unscored counted as `1.00x`; **{beat_std_count}/{scored_count}** scored cells beat Rust `slice::sort_unstable`).",
        HEADLINE_END,
    ])

    lines = [
        START_MARKER,
        "_Deterministic Callgrind (`Estimated Cycles`, 0.00% host-load noise) for `1k`/`1m`, native interleaved vs `std` for `10m`–`10g`, and external disk-streaming for `100g`. `vs std` > `1.00x` beats Rust's `slice::sort_unstable`._",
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
        f"### Current Frontier ({len(rows)} Triplets)",
        "",
        "| Triplet (`type_input_mem`) | fast_sort | Rust std lib (baseline) | vs std lib | Record Holder | PR | Since |",
        "| :--- | ---: | ---: | ---: | :--- | :--- | :--- |",
    ])
    lines.extend(rows)
    lines.append(END_MARKER)

    block = "\n".join(lines)
    content = README.read_text()
    if HEADLINE_START in content and HEADLINE_END in content:
        h_before = content.split(HEADLINE_START)[0]
        h_after = content.split(HEADLINE_END)[1]
        content = h_before + headline_block + h_after
    if START_MARKER in content and END_MARKER in content:
        before = content.split(START_MARKER)[0]
        after = content.split(END_MARKER)[1]
        README.write_text(before + block + after)
        print(
            f"Updated unified leaderboard in {README} ({len(rows)} frontier cells, overall {overall_geomean:.2f}x vs std)."
        )
    else:
        print("Markers not found in README.md", file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
