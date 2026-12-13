#!/usr/bin/env python3
"""Updates the unified 64-cell Frontier & Contributor Leaderboard in README.md (no collapse)."""
import datetime
import json
import math
import os
import re
import subprocess
import sys
from collections import Counter
from pathlib import Path

README = Path("README.md")
PROGRESS_SVG = Path("docs/progress.svg")
REPO = os.environ.get("GITHUB_REPOSITORY", "hexapode/fastSort")
HEADLINE_START = "<!-- HEADLINE_METRIC_START -->"
HEADLINE_END = "<!-- HEADLINE_METRIC_END -->"
START_MARKER = "<!-- LEADERBOARD_START -->"
END_MARKER = "<!-- LEADERBOARD_END -->"

TYPES = ["int", "float", "str", "by"]

# 30 realistic (input_size, mem_budget) cells x 4 types = 120 frontier cells in one unified table.
FRONTIER_PAIRS = [
    ("1k", "1k"),
    ("10k", "1k"), ("10k", "10k"),
    ("100k", "1k"), ("100k", "10k"), ("100k", "100k"),
    ("1m", "1k"), ("1m", "10k"), ("1m", "100k"), ("1m", "1m"),
    ("10m", "1k"), ("10m", "10k"), ("10m", "100k"), ("10m", "1m"), ("10m", "10m"),
    ("100m", "1k"), ("100m", "1m"), ("100m", "10m"), ("100m", "100m"),
    ("1g", "1k"), ("1g", "1m"), ("1g", "10m"), ("1g", "100m"), ("1g", "1g"),
    ("10g", "1k"), ("10g", "1m"), ("10g", "10m"), ("10g", "100m"), ("10g", "1g"), ("10g", "10g"),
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


def cell_speedup(cg: dict | None, std: dict | None, sc: dict | None) -> float | None:
    """Speedup vs std for one cell.

    Suite v2 entries (with `cycles`) store score = capped weighted cost ratio vs std, so the
    speedup is 1/score. Suite v1 Callgrind entries stored raw cycles, compared to that commit's
    std cycles. Native entries always stored a cost ratio.
    """
    if cg and cg.get("score", 0) > 0:
        if "cycles" in cg:
            return 1.0 / cg["score"]
        if std and std.get("score", 0) > 0 and "dists" not in std:
            return std["score"] / cg["score"]
        return None
    if sc and sc.get("score", 0) > 0:
        return 1.0 / sc["score"]
    return None


def compute_geomean_and_wins(
    cells: list[str], cg_entries: dict, std_entries: dict, scale_entries: dict
) -> tuple[float, int, int]:
    ratios: list[float] = []
    scored = 0
    beat = 0
    for c in cells:
        r = cell_speedup(cg_entries.get(c), std_entries.get(c), scale_entries.get(c))
        if r is not None and r > 0:
            scored += 1
            if r > 1.0:
                beat += 1
            ratios.append(r)
        else:
            ratios.append(1.0)
    gm = math.exp(sum(math.log(x) for x in ratios) / len(ratios)) if ratios else 1.0
    return gm, scored, beat


def load_git_blobs(specs: list[str]) -> dict[str, bytes]:
    """Batch-read git objects via a single `git cat-file --batch` subprocess."""
    if not specs:
        return {}
    proc = subprocess.Popen(
        ["git", "cat-file", "--batch"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
    )
    assert proc.stdin is not None and proc.stdout is not None
    proc.stdin.write(("\n".join(specs) + "\n").encode())
    proc.stdin.close()
    out: dict[str, bytes] = {}
    for spec in specs:
        header = proc.stdout.readline().decode("utf-8", errors="replace").strip()
        if not header or header.endswith("missing"):
            continue
        parts = header.split()
        if len(parts) >= 3:
            size = int(parts[2])
            data = proc.stdout.read(size)
            proc.stdout.read(1)  # trailing newline
            out[spec] = data
    proc.wait()
    return out


def generate_progress_svg(
    cells: list[str],
    std_entries: dict,
    cur_geomean: float,
    cur_beat: int,
    total_cells: int,
) -> None:
    try:
        log_out = subprocess.check_output(
            [
                "git", "log", "--reverse", "--format=%H|%ct",
                "--", "scorecard.callgrind.json", "scorecard.scale.json", "scorecard.std.json",
            ],
            text=True,
            stderr=subprocess.DEVNULL,
        ).strip()
    except Exception:
        return
    if not log_out:
        return

    commits = []
    specs = []
    for line in log_out.splitlines():
        sha, ts_s = line.split("|", 1)
        commits.append((sha, int(ts_s)))
        specs.append(f"{sha}:scorecard.callgrind.json")
        specs.append(f"{sha}:scorecard.scale.json")
        specs.append(f"{sha}:scorecard.std.json")

    blobs = load_git_blobs(specs)
    points: list[tuple[int, float, int]] = []
    v2_start: int | None = None
    for sha, ts in commits:
        cg_b = blobs.get(f"{sha}:scorecard.callgrind.json")
        sc_b = blobs.get(f"{sha}:scorecard.scale.json")
        st_b = blobs.get(f"{sha}:scorecard.std.json")
        try:
            st_doc = json.loads(st_b) if st_b else {}
        except Exception:
            st_doc = {}
        commit_std = st_doc.get("entries", std_entries)
        if v2_start is None and str(st_doc.get("mode", "")).endswith("_v2"):
            v2_start = ts
        try:
            cg = json.loads(cg_b).get("entries", {}) if cg_b else {}
        except Exception:
            cg = {}
        try:
            sc = json.loads(sc_b).get("entries", {}) if sc_b else {}
        except Exception:
            sc = {}
        gm, _, beat = compute_geomean_and_wins(cells, cg, commit_std, sc)
        points.append((ts, gm, beat))

    now_ts = max(int(datetime.datetime.now(datetime.timezone.utc).timestamp()), points[-1][0])
    if abs(points[-1][1] - cur_geomean) > 1e-4 or points[-1][2] != cur_beat:
        points.append((now_ts, cur_geomean, cur_beat))

    # Layout constants
    w, h = 880, 320
    pad_l, pad_r, pad_t, pad_b = 64, 32, 68, 44
    pw = w - pad_l - pad_r
    ph = h - pad_t - pad_b

    t_min = points[0][0]
    t_max = max(points[-1][0], t_min + 3600)
    vals = [p[1] for p in points]
    y_min = max(0.0, math.floor(min(min(vals), 0.5) * 4.0) / 4.0)
    y_max = math.ceil(max(max(vals) + 0.08, 1.5) * 4.0) / 4.0

    def x_px(t: int) -> float:
        return pad_l + (t - t_min) / (t_max - t_min) * pw

    def y_px(v: float) -> float:
        return pad_t + (y_max - v) / (y_max - y_min) * ph

    coords = [(x_px(t), y_px(v)) for t, v, _ in points]
    line_d = "M " + " L ".join(f"{x:.1f},{y:.1f}" for x, y in coords)
    area_d = (
        line_d
        + f" L {coords[-1][0]:.1f},{pad_t + ph:.1f} L {coords[0][0]:.1f},{pad_t + ph:.1f} Z"
    )

    # Y-axis gridlines every 0.25x
    y_grid_svg = []
    v = y_min
    while v <= y_max + 1e-6:
        yp = y_px(v)
        is_std = abs(v - 1.0) < 1e-6
        stroke = "#d29922" if is_std else "#21262d"
        dash = ' stroke-dasharray="6,4"' if is_std else ""
        sw = "1.5" if is_std else "1"
        y_grid_svg.append(
            f'  <line x1="{pad_l}" y1="{yp:.1f}" x2="{pad_l + pw}" y2="{yp:.1f}" '
            f'stroke="{stroke}" stroke-width="{sw}"{dash}/>'
        )
        lbl_fill = "#e3b341" if is_std else "#8b949e"
        lbl_wt = ' font-weight="600"' if is_std else ""
        y_grid_svg.append(
            f'  <text x="{pad_l - 10}" y="{yp + 4:.1f}" text-anchor="end" '
            f'fill="{lbl_fill}" font-size="11"{lbl_wt}>{v:.2f}x</text>'
        )
        v += 0.25

    y_std = y_px(1.0)
    std_label_svg = (
        f'  <text x="{pad_l + 8}" y="{y_std - 6:.1f}" fill="#e3b341" '
        f'font-size="11" font-weight="600">Rust std::sort_unstable (1.00x baseline)</text>'
    )

    # X-axis date ticks (up to 6 evenly spaced ticks)
    x_ticks_svg = []
    n_ticks = 5
    for i in range(n_ticks + 1):
        ts_tick = int(t_min + (t_max - t_min) * i / n_ticks)
        xp = x_px(ts_tick)
        dt = datetime.datetime.fromtimestamp(ts_tick, tz=datetime.timezone.utc)
        lbl = dt.strftime("%b %-d")
        x_ticks_svg.append(
            f'  <line x1="{xp:.1f}" y1="{pad_t + ph}" x2="{xp:.1f}" y2="{pad_t + ph + 5}" stroke="#30363d" stroke-width="1"/>'
        )
        x_ticks_svg.append(
            f'  <text x="{xp:.1f}" y="{pad_t + ph + 20}" text-anchor="middle" fill="#8b949e" font-size="11">{lbl}</text>'
        )

    suite_marker_svg = ""
    if v2_start is not None:
        xm = x_px(v2_start)
        suite_marker_svg = (
            f'  <line x1="{xm:.1f}" y1="{pad_t}" x2="{xm:.1f}" y2="{pad_t + ph}" stroke="#a371f7" stroke-width="1.5" stroke-dasharray="4,3"/>\n'
            f'  <text x="{xm - 6:.1f}" y="{pad_t + 12}" text-anchor="end" fill="#a371f7" font-size="11" font-weight="600">suite v2 rescore</text>'
        )

    last_x, last_y = coords[-1]
    badge_text = f"{cur_geomean:.2f}x vs std  ·  {cur_beat}/{total_cells} beat std"

    svg = f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}" role="img" aria-label="fastSort Frontier Progress: {cur_geomean:.2f}x vs Rust std">
  <defs>
    <linearGradient id="areaGrad" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0%" stop-color="#3fb950" stop-opacity="0.35"/>
      <stop offset="100%" stop-color="#3fb950" stop-opacity="0.02"/>
    </linearGradient>
    <linearGradient id="lineGrad" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0%" stop-color="#58a6ff"/>
      <stop offset="50%" stop-color="#39d353"/>
      <stop offset="100%" stop-color="#3fb950"/>
    </linearGradient>
  </defs>
  <style>
    text {{ font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Helvetica, Arial, sans-serif; }}
  </style>

  <!-- Card background -->
  <rect x="0.5" y="0.5" width="{w - 1}" height="{h - 1}" rx="12" fill="#0d1117" stroke="#30363d"/>

  <!-- Header -->
  <text x="{pad_l}" y="28" fill="#f0f6fc" font-size="16" font-weight="700">fastSort Frontier Progress</text>
  <text x="{pad_l}" y="46" fill="#8b949e" font-size="12">Geomean speedup across all {total_cells} (type, size, RAM) cells vs Rust slice::sort_unstable</text>

  <!-- Live pill badge -->
  <rect x="{w - pad_r - 226}" y="14" width="226" height="26" rx="13" fill="#162b1f" stroke="#2ea043" stroke-width="1"/>
  <text x="{w - pad_r - 113}" y="31" text-anchor="middle" fill="#3fb950" font-size="12" font-weight="700">{badge_text}</text>

  <!-- Gridlines & axes -->
{chr(10).join(y_grid_svg)}
{std_label_svg}
  <line x1="{pad_l}" y1="{pad_t + ph}" x2="{pad_l + pw}" y2="{pad_t + ph}" stroke="#30363d" stroke-width="1"/>
{chr(10).join(x_ticks_svg)}

{suite_marker_svg}

  <!-- Area & line -->
  <path d="{area_d}" fill="url(#areaGrad)"/>
  <path d="{line_d}" fill="none" stroke="url(#lineGrad)" stroke-width="2.75" stroke-linejoin="round" stroke-linecap="round"/>

  <!-- Live endpoint -->
  <circle cx="{last_x:.1f}" cy="{last_y:.1f}" r="7" fill="#3fb950" fill-opacity="0.25"/>
  <circle cx="{last_x:.1f}" cy="{last_y:.1f}" r="3.8" fill="#3fb950" stroke="#0d1117" stroke-width="1.5"/>
  <text x="{last_x - 8:.1f}" y="{last_y - 10:.1f}" text-anchor="end" fill="#f0f6fc" font-size="12" font-weight="700">{cur_geomean:.2f}x</text>

  <!-- Footer -->
  <text x="{w - pad_r}" y="{h - 10}" text-anchor="end" fill="#6e7681" font-size="10">{len(points)} frontier snapshots · auto-updated on every merged PR</text>
</svg>
"""
    PROGRESS_SVG.parent.mkdir(parents=True, exist_ok=True)
    PROGRESS_SVG.write_text(svg)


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
                cycles = cg.get("cycles", cg["score"])
                cycles_md = f"`{cycles:,.0f} cyc`"
                ratio = cell_speedup(cg, std, None)
                std_md = f"`{std['score']:,.0f} cyc`" if std else "—"
                if ratio is not None:
                    vs_std_md = f"**{ratio:.2f}x**" if ratio >= 1.0 else f"{ratio:.2f}x"
                else:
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

    cells = [f"{dtype}_{in_s}_{mem_s}" for dtype in TYPES for in_s, mem_s in FRONTIER_PAIRS]
    generate_progress_svg(cells, std_entries, overall_geomean, beat_std_count, total_cells)

    headline_block = "\n".join([
        HEADLINE_START,
        f"### ⚡ Overall Speedup vs Default Rust: **{overall_geomean:.2f}x**",
        f"> Geometric mean across all **{total_cells}** `(type, input_size, mem_budget)` frontier cells (**{scored_count}** scored, **{unscored_count}** unscored counted as `1.00x`; **{beat_std_count}/{scored_count}** scored cells beat Rust `slice::sort_unstable`).",
        HEADLINE_END,
    ])

    lines = [
        START_MARKER,
        "![fastSort Frontier Progress](docs/progress.svg)",
        "",
        "_Scoring suite **v2** (see [Scoring history](#scoring-history)): `vs std` is the weighted geometric mean, over 20 distributions, of the per-distribution speedup vs Rust's `slice::sort_unstable`, each capped at `4x` (`uniform_random` weighs 3, `zipf_power_law` 2, others 1). Deterministic Callgrind (`Estimated Cycles`) for `1k`–`1m`; native interleaved timing for `10m`–`10g`. The cycle and time columns are raw totals. Per-distribution ratios are in `scorecard.*.json` (`dists`)._",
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
