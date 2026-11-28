#!/usr/bin/env python3
# Hi Happy Garden
# Copyright (C) 2023/2027 Antonio Salsi <passy.linux@zresa.it>
#
# This program is free software; you can redistribute it and/or modify
# it under the terms of the GNU General Public License as published by
# the Free Software Foundation; either version 2 of the License, or
# any later version.
"""Autoroutes the shield PCB with Freerouting (Specctra DSN/SES round trip).

Usage:
  route_pcb.py export <out.dsn>
  route_pcb.py import <in.ses> [--force]

Between the two steps run Freerouting, for example (offline: Freerouting 2.x sends
usage analytics otherwise):
  unshare -rn freerouting --gui.enabled=false -de out.dsn -do in.ses \\
      --router.autorouter.max_passes=100

"import" refuses to touch a board that already has tracks unless --force is given,
because once routing is edited by hand in KiCad the board is the source of truth.
"""

import os
import sys

import pcbnew

HERE = os.path.dirname(os.path.abspath(__file__))
PCB = os.path.normpath(os.path.join(HERE, "..", "hhg-shield.kicad_pcb"))


def strip_planes(dsn):
    """Removes the (plane ...) entries: otherwise Freerouting only drops a via from each GND
    pad towards the pour, and pads outside the (partial) GND pour stay unconnected.
    GND is routed as a normal net; the pour is added on top after the import."""
    with open(dsn, encoding="utf-8") as f:
        text = f.read()
    out, i = [], 0
    while True:
        j = text.find("(plane ", i)
        if j < 0:
            out.append(text[i:])
            break
        out.append(text[i:j])
        depth, k = 0, j
        while True:
            depth += {"(": 1, ")": -1}.get(text[k], 0)
            k += 1
            if depth == 0:
                break
        i = k
    with open(dsn, "w", encoding="utf-8") as f:
        f.write("".join(out))


def export(dsn):
    board = pcbnew.LoadBoard(PCB)
    if not pcbnew.ExportSpecctraDSN(board, dsn):
        sys.exit("DSN export failed")
    strip_planes(dsn)
    print("written", dsn)


def import_ses(ses):
    board = pcbnew.LoadBoard(PCB)
    if len(board.GetTracks()) and "--force" not in sys.argv:
        sys.exit("%s already has tracks: use --force to replace them." % PCB)
    for t in list(board.GetTracks()):
        board.Remove(t)
    if not pcbnew.ImportSpecctraSES(board, ses):
        sys.exit("SES import failed")
    pcbnew.ZONE_FILLER(board).Fill(board.Zones())
    board.Save(PCB)
    print("imported %s: %d tracks/vias" % (ses, len(board.GetTracks())))


def main():
    if len(sys.argv) < 3 or sys.argv[1] not in ("export", "import"):
        sys.exit(__doc__)
    (export if sys.argv[1] == "export" else import_ses)(sys.argv[2])


if __name__ == "__main__":
    main()
