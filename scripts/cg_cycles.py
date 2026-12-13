#!/usr/bin/env python3
"""Prints Callgrind `Estimated Cycles` (Ir + 10 x L1 misses + 100 x LL misses + 20 x mispredicts)."""
import sys

events, summary = [], []
with open(sys.argv[1]) as f:
    for line in f:
        if line.startswith("events:"):
            events = line.split()[1:]
        elif line.startswith("summary:"):
            summary = [int(x) for x in line.split()[1:]]
            break
m = dict(zip(events, summary))
ir = m.get("Ir", 0)
l1 = m.get("D1mr", 0) + m.get("D1mw", 0) + m.get("I1mr", 0)
ll = m.get("DLmr", 0) + m.get("DLmw", 0) + m.get("ILmr", 0)
br = m.get("Bcm", 0) + m.get("Bim", 0)
print(f"{ir + 10 * l1 + 100 * ll + 20 * br:.0f}")
