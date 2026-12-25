#!/bin/sh
# Creates the PNG, ICO and ICNS files from icon.swift. Needs a Mac.
set -e
cd "$(dirname "$0")"
work=$(mktemp -d "${TMPDIR:-/tmp}/assetscan-icons.XXXXXX")
trap 'rm -r "$work"' EXIT
swiftc -module-cache-path "$work/modules" icon.swift -o "$work/icon"
for kind in assetscan console; do
  for size in 16 32 64 128 256 512 1024; do
    "$work/icon" $kind $size "$work/$size.png"
  done
  cp "$work/256.png" $kind.png
  # Both formats are a small directory together with PNG files.
  python3 -I - "$work" $kind <<'PY'
import struct, sys
work, kind = sys.argv[1:]
png = {s: open(f"{work}/{s}.png", "rb").read() for s in (16, 32, 64, 128, 256, 512, 1024)}
sizes = (16, 32, 64, 256)
head, body = struct.pack("<HHH", 0, 1, len(sizes)), b""
for s in sizes:
    offset = 6 + 16 * len(sizes) + len(body)
    head += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(png[s]), offset)
    body += png[s]
open(kind + ".ico", "wb").write(head + body)
types = (("ic07", 128), ("ic08", 256), ("ic09", 512), ("ic10", 1024), ("ic11", 32), ("ic12", 64), ("ic13", 256), ("ic14", 512))
body = b"".join(t.encode() + struct.pack(">I", 8 + len(png[s])) + png[s] for t, s in types)
open(kind + ".icns", "wb").write(b"icns" + struct.pack(">I", 8 + len(body)) + body)
PY
done
