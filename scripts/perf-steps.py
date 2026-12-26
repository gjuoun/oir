#!/usr/bin/env python3
"""Per-step latency breakdown from an oir events DB.

Reads events (ts_ns, kind, payload) and reports per-step distributions:
model round-trip (prev event -> assistant), foreground tool (assistant ->
tool_result), background/context wait (assistant -> context) and other
transitions, each with median / p90 / max. When assistant payloads carry the
self-instrumented ttft_ms / decode_ms fields (OIR-135), also reports TTFT and
decode distributions plus tok/s = output_tokens / decode_s.

Usage:
  python3 scripts/perf-steps.py /tmp/jun/p2/oir-config/oir.db \
      --match p22779-oir,p22782-oir,p22785-oir,p22786-oir
  python3 scripts/perf-steps.py oir.db            # every session with events
"""
import argparse
import json
import sqlite3
import sys
from datetime import datetime

MODEL_PREV = ("user", "steer", "tool_result", "context")


def pct(xs, p):
    if not xs:
        return 0.0
    xs = sorted(xs)
    k = (len(xs) - 1) * p
    f = int(k)
    c = min(f + 1, len(xs) - 1)
    return xs[f] + (xs[c] - xs[f]) * (k - f)


def stat(xs):
    if not xs:
        return "n=0"
    return f"n={len(xs)} med={pct(xs, 0.5):.2f}s p90={pct(xs, 0.9):.2f}s max={max(xs):.2f}s"


def parse_payload(raw):
    if isinstance(raw, (bytes, bytearray)):
        raw = raw.decode("utf-8", "replace")
    try:
        v = json.loads(raw)
        return v if isinstance(v, dict) else {}
    except Exception:
        return {}


def pick_sessions(con, matches):
    if matches:
        out = []
        for m in matches:
            row = con.execute(
                "select id, cwd from sessions where cwd like ? order by created_ns desc limit 1",
                ("%" + m + "%",),
            ).fetchone()
            if row:
                out.append((m, row[0], row[1]))
            else:
                print(f"warning: no session matches {m!r}", file=sys.stderr)
        return out
    rows = con.execute(
        "select id, cwd from sessions where parent_session is null order by created_ns"
    ).fetchall()
    return [("", sid, cwd) for sid, cwd in rows]


def analyze(con, label, sid):
    ev = con.execute(
        "select ts_ns, kind, tokens_in, tokens_out, payload from events "
        "where session_id=? order by ts_ns",
        (sid,),
    ).fetchall()
    buckets = {
        "model_user": [],
        "model_tool_result": [],
        "model_context": [],
        "tool_fg": [],
        "bg_wait": [],
        "other": [],
    }
    ttft, decode = [], []
    tok_out = 0
    steps = 0
    slow_tools = []
    prev_ts = prev_kind = None
    for ts, kind, _tin, tout, payload in ev:
        tok_out += tout or 0
        if prev_ts is not None:
            dt = (ts - prev_ts) / 1e9
            if kind == "assistant":
                steps += 1
                if prev_kind in ("user", "steer"):
                    buckets["model_user"].append(dt)
                elif prev_kind == "tool_result":
                    buckets["model_tool_result"].append(dt)
                elif prev_kind == "context":
                    buckets["model_context"].append(dt)
                else:
                    buckets["other"].append(dt)
                p = parse_payload(payload)
                if isinstance(p.get("ttft_ms"), (int, float)):
                    ttft.append(p["ttft_ms"] / 1000.0)
                if isinstance(p.get("decode_ms"), (int, float)):
                    decode.append(p["decode_ms"] / 1000.0)
            elif kind == "tool_result" and prev_kind == "assistant":
                buckets["tool_fg"].append(dt)
                p = parse_payload(payload)
                slow_tools.append((dt, label, p.get("name", "?"), p.get("is_error", False)))
            elif kind == "context" and prev_kind == "assistant":
                buckets["bg_wait"].append(dt)
            else:
                buckets["other"].append(dt)
        prev_ts, prev_kind = ts, kind
    wall = (ev[-1][0] - ev[0][0]) / 1e9 if len(ev) > 1 else 0.0
    model = (
        buckets["model_user"]
        + buckets["model_tool_result"]
        + buckets["model_context"]
    )
    tool = buckets["tool_fg"]
    return {
        "label": label,
        "sid": sid,
        "events": len(ev),
        "steps": steps,
        "wall": wall,
        "buckets": buckets,
        "model": model,
        "tool": tool,
        "ttft": ttft,
        "decode": decode,
        "tok_out": tok_out,
        "slow_tools": slow_tools,
    }


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("db", nargs="?", default="/tmp/jun/p2/oir-config/oir.db")
    ap.add_argument("--match", default="", help="comma-separated cwd substrings (latest session each)")
    ap.add_argument("--top", type=int, default=5, help="slowest foreground tools to print")
    args = ap.parse_args()

    con = sqlite3.connect(f"file:{args.db}?mode=ro", uri=True)
    matches = [m for m in args.match.split(",") if m]
    sessions = pick_sessions(con, matches)
    if not sessions:
        print("no sessions", file=sys.stderr)
        return 1

    results = []
    for label, sid, _cwd in sessions:
        r = analyze(con, label or sid[:8], sid)
        results.append(r)
        print(
            f"{r['label']}: sid={r['sid']} events={r['events']} steps={r['steps']} "
            f"wall={r['wall']:.1f}s model={sum(r['model']):.1f}s "
            f"tool={sum(r['tool']):.1f}s"
        )
        print(f"  model  {stat(r['model'])}")
        print(f"  tool   {stat(r['tool'])}")

    model = [x for r in results for x in r["model"]]
    tool = [x for r in results for x in r["tool"]]
    ttft = [x for r in results for x in r["ttft"]]
    decode = [x for r in results for x in r["decode"]]
    tok_out = sum(r["tok_out"] for r in results)
    wall = sum(r["wall"] for r in results)

    print(f"\n== TOTAL ({len(results)} sessions, wall={wall:.1f}s, steps={sum(r['steps'] for r in results)}) ==")
    for name in ("model_user", "model_tool_result", "model_context"):
        xs = [x for r in results for x in r["buckets"][name]]
        print(f"  {name:18s} {stat(xs)}")
    print(f"  {'model_total':18s} {stat(model)}")
    print(f"  {'tool_fg':18s} {stat(tool)}")
    bg = [x for r in results for x in r["buckets"]["bg_wait"]]
    print(f"  {'bg_wait':18s} {stat(bg)}")
    other = [x for r in results for x in r["buckets"]["other"]]
    print(f"  {'other':18s} {stat(other)}")
    if ttft:
        print(f"  {'ttft':18s} {stat(ttft)}")
        print(f"  {'decode':18s} {stat(decode)}")
        dec_s = sum(decode)
        if dec_s > 0:
            print(f"  decode tok/s       {tok_out / dec_s:.1f} ({tok_out} tok / {dec_s:.1f}s)")
    else:
        print("  ttft/decode        n=0 (no ttft_ms/decode_ms in payloads; pre-instrumentation run)")
    model_s = sum(model)
    if model_s > 0:
        print(f"  effective tok/s    {tok_out / model_s:.1f} ({tok_out} tok / {model_s:.1f}s model round-trip)")

    slow = sorted((x for r in results for x in r["slow_tools"]), reverse=True)[: args.top]
    if slow:
        print(f"\nslowest foreground tools (top {len(slow)}):")
        for dt, label, name, err in slow:
            print(f"  {dt:7.2f}s  {label:14s} {name:12s} err={err}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
