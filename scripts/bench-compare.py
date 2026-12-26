#!/usr/bin/env python3
"""Compare oir and pi bench runs on the "stronger" (capability) metrics.

Usage:
    python3 scripts/bench-compare.py <runs-dir> [--tasks 79,82,85,86] [--json]

<runs-dir> is a bench run directory laid out like runs27:
    <task>-oir.out   oir --output-format json result line (uses result.stats)
    <task>-pi.out    pi --mode json JSONL event stream
    <task>-<h>.status  "79 oir exit=0 wall_s=713" (optional wall clock)

Metrics:
    tool error rate   outer tool_errors / tool_calls, inner inner_tool_errors / inner_tool_calls
    poll rate         poll_calls / steps (process status/list calls; target <= 10%)
    step latency      wall_s / steps
    stop_reasons      per-step stop reason distribution
New oir builds carry result.stats; older outputs without it show n/a.
"""

from __future__ import annotations

import json
import os
import re
import sys
from collections import Counter


def parse_args(argv: list[str]) -> tuple[str, list[str] | None, bool]:
    runs_dir = ""
    tasks: list[str] | None = None
    as_json = False
    i = 0
    while i < len(argv):
        arg = argv[i]
        if arg == "--json":
            as_json = True
        elif arg == "--tasks" and i + 1 < len(argv):
            i += 1
            tasks = [t.strip() for t in argv[i].split(",") if t.strip()]
        elif not arg.startswith("--") and not runs_dir:
            runs_dir = arg
        else:
            raise SystemExit(f"unknown argument: {arg}")
        i += 1
    if not runs_dir:
        raise SystemExit(__doc__)
    return runs_dir, tasks, as_json


def read_wall(runs_dir: str, task: str, harness: str) -> float | None:
    path = os.path.join(runs_dir, f"{task}-{harness}.status")
    try:
        text = open(path, encoding="utf-8").read()
    except OSError:
        return None
    match = re.search(r"wall_s\s*=\s*([0-9]+(?:\.[0-9]+)?)", text)
    return float(match.group(1)) if match else None


def rate(num: int | None, den: int | None) -> float | None:
    if num is None or den in (None, 0):
        return None
    return num / den


def parse_oir(path: str) -> dict:
    try:
        text = open(path, encoding="utf-8").read()
    except OSError:
        return {}
    result = None
    for line in text.splitlines():
        line = line.strip()
        if not line.startswith("{"):
            continue
        try:
            obj = json.loads(line)
        except json.JSONDecodeError:
            continue
        if obj.get("type") == "result" or "steps" in obj:
            result = obj
    if result is None:
        return {}
    stats = result.get("stats") or {}
    usage = result.get("usage") or {}
    cost = result.get("cost") or {}
    stop_reasons = stats.get("stop_reasons")
    if not stop_reasons:
        stop = result.get("stop_reason")
        stop_reasons = {stop: 1} if stop else {}
    has_stats = bool(stats)
    return {
        "steps": result.get("steps"),
        "stop_reason": result.get("stop_reason"),
        "is_error": result.get("is_error"),
        "tool_calls": stats.get("tool_calls") if has_stats else None,
        "tool_errors": stats.get("tool_errors") if has_stats else None,
        "inner_tool_calls": stats.get("inner_tool_calls") if has_stats else None,
        "inner_tool_errors": stats.get("inner_tool_errors") if has_stats else None,
        "poll_calls": stats.get("poll_calls") if has_stats else None,
        "retries": stats.get("retries") if has_stats else None,
        "stop_reasons": dict(stop_reasons),
        "usage": usage,
        "cost_total": cost.get("total"),
        "has_stats": has_stats,
    }


def parse_pi(path: str) -> dict:
    try:
        handle = open(path, encoding="utf-8")
    except OSError:
        return {}
    steps = 0
    outer = inner = outer_err = inner_err = polls = 0
    stop_reasons: Counter[str] = Counter()
    input_tokens = output_tokens = cache_read = cache_write = 0
    cost = 0.0
    with handle:
        for line in handle:
            line = line.strip()
            if not line:
                continue
            try:
                event = json.loads(line)
            except json.JSONDecodeError:
                continue
            etype = event.get("type")
            if etype == "message_end":
                message = event.get("message") or {}
                if message.get("role") != "assistant":
                    continue
                steps += 1
                stop = message.get("stopReason") or "none"
                stop_reasons[stop] += 1
                usage = message.get("usage") or {}
                input_tokens += usage.get("input", 0) or 0
                output_tokens += usage.get("output", 0) or 0
                cache_read += usage.get("cacheRead", 0) or 0
                cache_write += usage.get("cacheWrite", 0) or 0
                cost += (usage.get("cost") or {}).get("total", 0) or 0
            elif etype == "tool_execution_start":
                if event.get("toolName") == "process":
                    action = (event.get("args") or {}).get("action")
                    if action in ("status", "list"):
                        polls += 1
            elif etype == "tool_execution_end":
                is_error = bool(event.get("isError"))
                if event.get("parentToolCallId"):
                    inner += 1
                    inner_err += int(is_error)
                else:
                    outer += 1
                    outer_err += int(is_error)
    return {
        "steps": steps,
        "stop_reason": None,
        "is_error": None,
        "tool_calls": outer,
        "tool_errors": outer_err,
        "inner_tool_calls": inner,
        "inner_tool_errors": inner_err,
        "poll_calls": polls,
        "retries": None,
        "stop_reasons": dict(stop_reasons),
        "usage": {
            "input_tokens": input_tokens,
            "output_tokens": output_tokens,
            "cache_read_tokens": cache_read,
            "cache_write_tokens": cache_write,
        },
        "cost_total": cost,
        "has_stats": True,
    }


def discover_tasks(runs_dir: str, wanted: list[str] | None) -> list[str]:
    found = set()
    for name in os.listdir(runs_dir):
        match = re.match(r"(.+)-(?:oir|pi)\.out$", name)
        if match:
            found.add(match.group(1))
    tasks = sorted(found, key=lambda t: (len(t), t))
    if wanted:
        tasks = [t for t in tasks if t in wanted]
    return tasks


def fmt(value, digits=1, suffix="") -> str:
    if value is None:
        return "n/a"
    if isinstance(value, float):
        return f"{value:.{digits}f}{suffix}"
    return f"{value}{suffix}"


def pct(value: float | None) -> str:
    return "n/a" if value is None else f"{value * 100:.1f}%"


def stop_text(reasons: dict) -> str:
    if not reasons:
        return "n/a"
    return ",".join(f"{k}={v}" for k, v in sorted(reasons.items()))


def enrich(row: dict, wall: float | None) -> dict:
    steps = row.get("steps")
    row["wall_s"] = wall
    row["step_s"] = (wall / steps) if wall is not None and steps else None
    row["outer_error_rate"] = rate(row.get("tool_errors"), row.get("tool_calls"))
    row["inner_error_rate"] = rate(row.get("inner_tool_errors"), row.get("inner_tool_calls"))
    row["poll_rate"] = rate(row.get("poll_calls"), steps)
    return row


def totals(rows: list[dict]) -> dict:
    def sum_field(key: str):
        values = [r.get(key) for r in rows]
        if any(v is None for v in values):
            return None
        return sum(values)

    steps = sum_field("steps")
    wall = sum_field("wall_s")
    total = {
        "steps": steps,
        "wall_s": wall,
        "step_s": (wall / steps) if wall is not None and steps else None,
        "tool_calls": sum_field("tool_calls"),
        "tool_errors": sum_field("tool_errors"),
        "inner_tool_calls": sum_field("inner_tool_calls"),
        "inner_tool_errors": sum_field("inner_tool_errors"),
        "poll_calls": sum_field("poll_calls"),
        "retries": sum_field("retries"),
        "cost_total": sum_field("cost_total"),
        "stop_reasons": sum((Counter(r.get("stop_reasons") or {}) for r in rows), Counter()),
    }
    return enrich(total, wall)


def main() -> int:
    runs_dir, wanted, as_json = parse_args(sys.argv[1:])
    tasks = discover_tasks(runs_dir, wanted)
    if not tasks:
        raise SystemExit(f"no <task>-{{oir,pi}}.out pairs in {runs_dir}")
    report = {"runs_dir": runs_dir, "tasks": {}, "totals": {}}
    table_rows: list[list[str]] = []
    by_harness: dict[str, list[dict]] = {"oir": [], "pi": []}
    headers = [
        "task",
        "harness",
        "steps",
        "wall_s",
        "s/step",
        "calls",
        "errs",
        "err%",
        "inner",
        "in_err",
        "in_err%",
        "polls",
        "poll%",
        "retries",
        "cost$",
        "stop_reasons",
    ]
    for task in tasks:
        report["tasks"][task] = {}
        for harness, parser in (("oir", parse_oir), ("pi", parse_pi)):
            path = os.path.join(runs_dir, f"{task}-{harness}.out")
            row = enrich(parser(path), read_wall(runs_dir, task, harness))
            report["tasks"][task][harness] = row
            if row.get("steps") is not None:
                by_harness[harness].append(row)
            table_rows.append(
                [
                    task,
                    harness,
                    fmt(row.get("steps")),
                    fmt(row.get("wall_s"), 0),
                    fmt(row.get("step_s"), 1),
                    fmt(row.get("tool_calls")),
                    fmt(row.get("tool_errors")),
                    pct(row.get("outer_error_rate")),
                    fmt(row.get("inner_tool_calls")),
                    fmt(row.get("inner_tool_errors")),
                    pct(row.get("inner_error_rate")),
                    fmt(row.get("poll_calls")),
                    pct(row.get("poll_rate")),
                    fmt(row.get("retries")),
                    fmt(row.get("cost_total"), 4),
                    stop_text(row.get("stop_reasons")),
                ]
            )
    for harness in ("oir", "pi"):
        total = totals(by_harness[harness])
        report["totals"][harness] = total
        table_rows.append(
            [
                "TOTAL",
                harness,
                fmt(total.get("steps")),
                fmt(total.get("wall_s"), 0),
                fmt(total.get("step_s"), 1),
                fmt(total.get("tool_calls")),
                fmt(total.get("tool_errors")),
                pct(total.get("outer_error_rate")),
                fmt(total.get("inner_tool_calls")),
                fmt(total.get("inner_tool_errors")),
                pct(total.get("inner_error_rate")),
                fmt(total.get("poll_calls")),
                pct(total.get("poll_rate")),
                fmt(total.get("retries")),
                fmt(total.get("cost_total"), 4),
                stop_text(dict(total.get("stop_reasons") or {})),
            ]
        )
    if as_json:
        print(json.dumps(report, indent=2, ensure_ascii=False))
        return 0
    widths = [max(len(headers[i]), *(len(r[i]) for r in table_rows)) for i in range(len(headers))]
    print(" ".join(h.ljust(widths[i]) for i, h in enumerate(headers)))
    for row in table_rows:
        print(" ".join(cell.ljust(widths[i]) for i, cell in enumerate(row)))
    print()
    print("compare (oir vs pi):")
    oir = report["totals"]["oir"]
    pi = report["totals"]["pi"]
    for label, a, b, kind in (
        ("outer tool error rate", oir.get("outer_error_rate"), pi.get("outer_error_rate"), "pct"),
        ("inner tool error rate", oir.get("inner_error_rate"), pi.get("inner_error_rate"), "pct"),
        ("poll rate (/step)", oir.get("poll_rate"), pi.get("poll_rate"), "pct"),
        ("step latency (s/step)", oir.get("step_s"), pi.get("step_s"), "num"),
    ):
        if kind == "pct":
            left, right = pct(a), pct(b)
        else:
            left, right = fmt(a, 1), fmt(b, 1)
        delta = ""
        if a is not None and b:
            delta = f" ({(a - b) / b * 100:+.1f}%)"
        print(f"  {label}: oir {left} vs pi {right}{delta}")
    if not any(r.get("has_stats") for r in by_harness["oir"]):
        print("note: oir outputs have no result.stats (older build); re-run with the current oir build.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
