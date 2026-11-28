#!/usr/bin/env python3
# Hi Happy Garden
# Copyright (C) 2023/2027 Antonio Salsi <passy.linux@zresa.it>
#
# This program is free software; you can redistribute it and/or modify
# it under the terms of the GNU General Public License as published by
# the Free Software Foundation; either version 2 of the License, or
# any later version.
"""Generates the first placement of the Hi Happy Garden shield PCB (KiCad 9).

Reads the netlist from the schematic (kicad-cli), loads every footprint with the
pcbnew API, assigns nets and the symbol links (so "Update PCB from Schematic"
works afterwards), places the parts by functional area, draws the outline and a
GND pour on the bottom layer of the logic area, and writes the net classes into
the project file. Tracks are not routed.

Usage: gen_pcb.py [--force]
Refuses to overwrite an existing board without --force.
"""

import json
import os
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET

import pcbnew

HERE = os.path.dirname(os.path.abspath(__file__))
OUT_DIR = os.path.normpath(os.path.join(HERE, ".."))
PROJECT = "hhg-shield"
FP_DIR = "/usr/share/kicad/footprints"

BOARD_W, BOARD_H = 150.0, 110.0
OX, OY = 50.0, 50.0          # board top-left corner on the page

# Net classes (written to the project file). On the board, local labels are "/Sheet/NAME"
# and global labels are "NAME", so the patterns accept both.
NETCLASSES = [
    # name, track, clearance, via diameter, via drill, patterns
    ("AC24V", 1.0, 0.5, 1.0, 0.5, ["*AC_*", "*VALVE_*", "*/Z?"]),
    ("Power", 0.5, 0.2, 0.8, 0.4, ["GND", "+5V", "+3V3", "*VDC", "*VSYS", "*BUCK_SW", "*AGND"]),
]

# ref: (x, y, rotation, anchor) in board coordinates (mm, y down, rotation CCW in degrees).
# anchor "c" = courtyard centre, "1" = pad 1.
# J2 is rotated 180 deg (wire entries towards the edge): COM, MV, Z4..Z1 from left to right,
# so the relays follow the same order.
RELAY_X = {"K5": 58, "K4": 76, "K3": 94, "K2": 112, "K1": 130}
PLACEMENT = {
    # mounting holes
    "H1": (4, 4, 0, "c"), "H2": (146, 4, 0, "c"), "H3": (4, 106, 0, "c"), "H4": (146, 106, 0, "c"),
    # 24 VAC input and protection (top left)
    "J1": (19.08, 6.5, 180, "1"),
    "F1": (31, 5, 0, "c"), "F2": (31, 11, 0, "c"), "D1": (42, 5, 0, "c"),
    "D2": (32, 25, 0, "c"), "C1": (14, 26, 0, "c"), "C2": (42, 20, 90, "c"),
    # 5 V buck (left, middle)
    "C3": (6, 43, 90, "c"), "C22": (10, 43, 90, "c"), "U1": (16, 44, 0, "c"), "C4": (25, 40, 0, "c"), "L1": (37, 46, 0, "c"),
    "R1": (6, 53, 90, "c"), "R2": (10, 53, 90, "c"), "C5": (14, 53, 90, "c"), "C6": (18, 53, 90, "c"),
    "R3": (22, 53, 90, "c"), "R4": (26, 53, 90, "c"),
    "D3": (10, 62, 0, "c"), "C7": (21, 62, 90, "c"), "C8": (25, 62, 90, "c"),
    "D4": (35, 62, 0, "c"), "C9": (42, 62, 90, "c"),
    # Pico 2 W: horizontal, USB end towards the left edge, SWD end (right) kept clear
    "U2": (11, 104, 90, "1"),
    "SW1": (110, 100, 0, "c"), "NT1": (22, 79, 0, "c"),
    # analog front end next to the ADC pins (GP26/27/28, AGND)
    "R29": (26, 78, 90, "c"), "C16": (29.5, 78, 90, "c"), "R38": (33, 78, 90, "c"),
    "R39": (36.5, 78, 90, "c"), "C21": (40, 78, 90, "c"), "D15": (45, 78, 0, "c"),
    # current sensor on the COM return, divider next to it
    "U7": (101, 9, 270, "c"), "C14": (95, 9, 90, "c"), "C15": (91.5, 9, 90, "c"),
    "R27": (88, 9, 90, "c"), "R28": (84.5, 9, 90, "c"),
    # comparator and thresholds
    "U8": (120, 70, 0, "c"), "C17": (113, 70, 90, "c"), "R30": (127, 70, 90, "c"),
    "R31": (130.5, 70, 90, "c"), "R32": (134, 70, 90, "c"), "C18": (137.5, 70, 90, "c"),
    "C19": (141, 70, 90, "c"), "R33": (144.5, 70, 90, "c"),
    # RTC
    "U9": (80, 74, 0, "c"), "C20": (88.5, 72, 90, "c"), "BT1": (82, 97, 0, "c"),
    "R34": (93, 80, 90, "c"), "R35": (96.5, 80, 90, "c"), "R36": (100, 80, 90, "c"), "R37": (103.5, 80, 90, "c"),
    # connectors
    "J2": (135.4, 6.5, 180, "1"), "J3": (138, 91, 0, "c"), "J4": (125, 96, 0, "c"),
}
# Zone output TVS row under the valve terminal: Z1..Z4, MV.
for ref, x in zip(("D6", "D8", "D10", "D12", "D14"), (134, 126, 118, 110, 102)):
    PLACEMENT[ref] = (x, 17.2, 0, "c")
# Relays: vertical, NO/NC contacts up (terminal side), coil and COM down (driver side).
DRIVERS = {"K1": ("Q1", "R5", "R6", "D5"), "K2": ("Q2", "R7", "R8", "D7"), "K3": ("Q3", "R9", "R10", "D9"),
           "K4": ("Q4", "R11", "R12", "D11"), "K5": ("Q5", "R13", "R14", "D13")}
for k, c in RELAY_X.items():
    q, rb, rpd, d = DRIVERS[k]
    PLACEMENT[k] = (c, 30, 90, "c")
    PLACEMENT[q] = (c - 4, 45, 0, "c")
    PLACEMENT[d] = (c + 4, 45, 0, "c")
    PLACEMENT[rb] = (c - 5, 50, 90, "c")
    PLACEMENT[rpd] = (c - 1.5, 50, 90, "c")
# Zone feedback: opto inputs up (AC side), outputs down (logic side).
FEEDBACK = {"K1": ("U3", "R15", "R16", "R17", "C10"), "K2": ("U4", "R18", "R19", "R20", "C11"),
            "K3": ("U5", "R21", "R22", "R23", "C12"), "K4": ("U6", "R24", "R25", "R26", "C13")}
for k, (u, r1, r2, rpu, c) in FEEDBACK.items():
    x = RELAY_X[k]
    PLACEMENT[u] = (x + 2, 57, 270, "c")
    PLACEMENT[r1] = (x - 7, 57, 90, "c")
    PLACEMENT[r2] = (x - 4, 57, 90, "c")
    PLACEMENT[rpu] = (x + 7, 55, 90, "c")
    PLACEMENT[c] = (x + 7, 60.5, 90, "c")

# GND pour on B.Cu: logic area only (buck on the left, everything below the optocouplers).
GND_POUR = [(0, 36), (48, 36), (48, 64), (150, 64), (150, 110), (0, 110)]

SILK_TEXT = [("24VAC", 16.5, 13.6), ("HI HAPPY GARDEN shield v0.1", 75, 108), ("SWD", 64, 96)]
# Valve terminal legend, one label under each pin of J2 (pad 1 at x=135.4, pitch 5.08, rotated).
SILK_TEXT += [(t, 135.4 - i * 5.08, 13.6) for i, t in enumerate(("Z1", "Z2", "Z3", "Z4", "MV", "COM"))]


def mm(v):
    return pcbnew.FromMM(v)


def pt(x, y):
    return pcbnew.VECTOR2I(mm(OX + x), mm(OY + y))


def read_netlist():
    sch = os.path.join(OUT_DIR, PROJECT + ".kicad_sch")
    with tempfile.TemporaryDirectory() as tmp:
        out = os.path.join(tmp, "net.xml")
        subprocess.run(["kicad-cli", "sch", "export", "netlist", "--format", "kicadxml", "-o", out, sch],
                       check=True, capture_output=True)
        root = ET.parse(out).getroot()
    comps = []
    for c in root.find("components"):
        sp = c.find("sheetpath")
        comps.append(dict(ref=c.get("ref"), value=c.findtext("value"), footprint=c.findtext("footprint"),
                          tstamp=c.findtext("tstamps"), sheet_tstamps=sp.get("tstamps"),
                          sheet_names=sp.get("names")))
    sheet_files = {s.get("name"): s.find("title_block").findtext("source")
                   for s in root.find("design").findall("sheet")}
    for c in comps:
        c["sheet_file"] = sheet_files[c["sheet_names"]]
    pins = {}
    for net in root.find("nets"):
        name = net.get("name")
        if name.startswith("unconnected-("):
            # The XML export unescapes pin names; KiCad keeps "/" escaped inside these names.
            name = "unconnected-(" + name[len("unconnected-("):].replace("/", "{slash}")
        for node in net.findall("node"):
            pins[(node.get("ref"), node.get("pin"))] = name
    return comps, pins


def write_netclasses():
    pro = os.path.join(OUT_DIR, PROJECT + ".kicad_pro")
    with open(pro, encoding="utf-8") as f:
        data = json.load(f)
    ns = data.setdefault("net_settings", {})
    default = {"name": "Default", "clearance": 0.2, "track_width": 0.25, "via_diameter": 0.6, "via_drill": 0.3,
               "bus_width": 12, "wire_width": 6, "line_style": 0, "microvia_diameter": 0.3, "microvia_drill": 0.1,
               "diff_pair_gap": 0.25, "diff_pair_via_gap": 0.25, "diff_pair_width": 0.2,
               "pcb_color": "rgba(0, 0, 0, 0.000)", "schematic_color": "rgba(0, 0, 0, 0.000)",
               "priority": 2147483647}
    classes = [default]
    patterns = []
    for prio, (name, track, clear, via_d, via_h, pats) in enumerate(NETCLASSES):
        cls = dict(default, name=name, track_width=track, clearance=clear, via_diameter=via_d, via_drill=via_h,
                   priority=prio)
        classes.append(cls)
        patterns += [{"netclass": name, "pattern": p} for p in pats]
    ns["classes"] = classes
    ns["meta"] = {"version": 4}
    ns["netclass_patterns"] = patterns
    ns.setdefault("net_colors", None)
    ns.setdefault("netclass_assignments", None)
    with open(pro, "w", encoding="utf-8") as f:
        json.dump(data, f, indent=2)
        f.write("\n")


def courtyard_bbox(fp):
    fp.BuildCourtyardCaches()
    poly = fp.GetCourtyard(pcbnew.F_CrtYd)
    if poly.OutlineCount():
        return poly.BBox()
    return fp.GetBoundingBox(False)


def place(fp, x, y, rot, anchor):
    fp.SetOrientationDegrees(rot)
    fp.SetPosition(pcbnew.VECTOR2I(0, 0))
    if anchor == "1":
        pad = next(p for p in fp.Pads() if p.GetNumber() == "1")
        ref = pad.GetPosition()
    else:
        ref = courtyard_bbox(fp).GetCenter()
    target = pt(x, y)
    fp.SetPosition(pcbnew.VECTOR2I(target.x - ref.x, target.y - ref.y))


def main():
    out = os.path.join(OUT_DIR, PROJECT + ".kicad_pcb")
    if os.path.exists(out) and "--force" not in sys.argv:
        sys.exit("%s exists: it may contain manual edits. Use --force to overwrite." % out)
    comps, pins = read_netlist()
    write_netclasses()

    board = pcbnew.NewBoard(out)
    nets = {}
    for name in sorted(set(pins.values())):
        nets[name] = pcbnew.NETINFO_ITEM(board, name)
        board.Add(nets[name])

    missing = [c["ref"] for c in comps if c["ref"] not in PLACEMENT]
    assert not missing, "no placement for %s" % missing
    for c in comps:
        lib, name = c["footprint"].split(":")
        fp = pcbnew.FootprintLoad(os.path.join(FP_DIR, lib + ".pretty"), name)
        assert fp is not None, c["footprint"]
        fp.SetFPID(pcbnew.LIB_ID(lib, name))
        fp.SetReference(c["ref"])
        fp.SetValue(c["value"])
        # Path = sheet symbol uuid(s) + symbol uuid: links the footprint to its symbol.
        fp.SetPath(pcbnew.KIID_PATH(c["sheet_tstamps"] + c["tstamp"]))
        fp.SetSheetfile(c["sheet_file"])
        fp.SetSheetname(c["sheet_names"])
        for pad in fp.Pads():
            net = pins.get((c["ref"], pad.GetNumber()))
            if net:
                pad.SetNet(nets[net])
        if c["ref"].startswith("H"):
            fp.Reference().SetVisible(False)
        board.Add(fp)
        place(fp, *PLACEMENT[c["ref"]])

    edge = pcbnew.PCB_SHAPE(board)
    edge.SetShape(pcbnew.SHAPE_T_RECT)
    edge.SetStart(pt(0, 0))
    edge.SetEnd(pt(BOARD_W, BOARD_H))
    edge.SetLayer(pcbnew.Edge_Cuts)
    edge.SetWidth(mm(0.1))
    board.Add(edge)

    for text, x, y in SILK_TEXT:
        t = pcbnew.PCB_TEXT(board)
        t.SetText(text)
        t.SetPosition(pt(x, y))
        t.SetLayer(pcbnew.F_SilkS)
        t.SetTextSize(pcbnew.VECTOR2I(mm(1.2), mm(1.2)))
        t.SetTextThickness(mm(0.18))
        board.Add(t)

    zone = pcbnew.ZONE(board)
    zone.SetLayer(pcbnew.B_Cu)
    zone.SetNet(nets["GND"])
    zone.SetZoneName("GND_LOGIC")
    zone.SetLocalClearance(mm(0.3))
    zone.SetMinThickness(mm(0.25))
    outline = zone.Outline()
    outline.NewOutline()
    for x, y in GND_POUR:
        outline.Append(mm(OX + x), mm(OY + y))
    board.Add(zone)
    pcbnew.ZONE_FILLER(board).Fill(board.Zones())

    board.Save(out)
    print("written", out)


if __name__ == "__main__":
    main()
