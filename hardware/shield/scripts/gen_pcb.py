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
works afterwards), places the parts by functional area, draws the outline and the
GND pours (both layers, buck and logic area), and writes the net classes into the
project file. Only the 5 V buck is routed here, by hand and locked (switching loop,
compensation and GND vias); everything else is routed by route_pcb.py.

Usage: gen_pcb.py [--force]
       gen_pcb.py --update-models
       gen_pcb.py --update-fields
Refuses to overwrite an existing board without --force. --update-models only replaces the 3D
models of the existing board (see MODELS_3D), without touching placement or routing;
--update-fields does the same for the values and the part numbers (MPN) of the schematic.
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
    # optocoupler inputs: low current, but on the 24 VAC side
    ("ACsig", 0.3, 0.5, 0.8, 0.4, ["*/FB_R?", "*/FB_LED?"]),
    ("Power", 0.5, 0.2, 0.8, 0.4, ["GND", "+5V", "+3V3", "*VDC", "*VSYS", "*BUCK_SW", "*AGND"]),
]

# 3D models replacing the library ones, by footprint: (file in ../3dmodels, offset x, y, z in mm).
# The library files are missing from kicad-packages3D: the Pico 2 W (same outline as the Pico W)
# is shown with headers on the female strips, the fuse and the inductor use the simplified models
# written by gen_3dmodels.py.
MODELS_3D_DIR = "${KIPRJMOD}/3dmodels/"
MODELS_3D = {
    "Module:RaspberryPi_Pico_Common_THT": [
        ("RaspberryPi_Pico_PinSockets_H8.50mm.step", 8.89, -24.13, 0),
        ("RaspberryPi_Pico_WH.step", 8.89, -24.13, 8.5),
    ],
    "Fuse:Fuse_1812_4532Metric": [("Fuse_1812_4532Metric.step", 0, 0, 0)],
    "Fuse:Fuse_2920_7451Metric": [("Fuse_2920_7451Metric.step", 0, 0, 0)],
    # the SRP1265A uses the SRP1245A footprint (same recommended layout in the two datasheets)
    "Inductor_SMD:L_Bourns_SRP1245A": [("L_Bourns_SRP1265A.step", 0, 0, 0)],
}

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
    "F1": (31, 5, 0, "c"), "F2": (31, 12, 0, "c"), "D1": (42, 5, 0, "c"),
    "D2": (32, 25, 0, "c"), "C1": (14, 26, 0, "c"), "C2": (42, 20, 270, "c"),
    # 5 V buck (left, middle), routed in BUCK_TRACKS: power stage above U1 (SW is pin 8, top
    # right), compensation and feedback below it (pins 4-6), away from the SW node.
    "U1": (16, 47, 0, "c"), "C3": (6.7, 45, 90, "c"), "C22": (10.2, 45, 90, "c"), "C4": (15, 42.6, 0, "c"),
    "D3": (22, 39.5, 180, "c"), "L1": (34.5, 45.09, 180, "c"), "C7": (44, 45, 90, "c"), "C8": (47, 45, 90, "c"),
    "R1": (13.3, 52.5, 270, "c"), "R3": (16.8, 52.5, 90, "c"), "R4": (19.6, 52.5, 270, "c"),
    "R2": (23, 52.5, 270, "c"), "C6": (25.8, 52.5, 270, "c"), "C5": (23, 56, 270, "c"),
    # VSYS OR-ing diode at the +5V exit of the buck (free space under the K5 driver, which
    # has no feedback optocoupler); VSYS is routed from here to the Pico
    "D4": (55, 55, 180, "c"), "C9": (61, 55, 90, "c"),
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
    PLACEMENT[rb] = (c - 5, 49, 90, "c")
    PLACEMENT[rpd] = (c - 1.5, 49, 90, "c")
# Zone feedback: opto inputs up (AC side), outputs down (logic side). The gap between the
# driver resistors and the optocouplers is the lane for VALVE_COM (1 mm, 0.5 mm clearance).
FEEDBACK = {"K1": ("U3", "R15", "R16", "R17", "C10"), "K2": ("U4", "R18", "R19", "R20", "C11"),
            "K3": ("U5", "R21", "R22", "R23", "C12"), "K4": ("U6", "R24", "R25", "R26", "C13")}
for k, (u, r1, r2, rpu, c) in FEEDBACK.items():
    x = RELAY_X[k]
    PLACEMENT[u] = (x + 2, 59.5, 270, "c")   # gull-wing pads: lower, leaves room for the VALVE_COM lane
    PLACEMENT[r1] = (x - 7, 58, 270, "c")   # Z pad on top: the 24 VAC side stays up
    PLACEMENT[r2] = (x - 4, 58, 90, "c")
    PLACEMENT[rpu] = (x + 7, 56, 90, "c")
    PLACEMENT[c] = (x + 7, 61.5, 90, "c")

# GND pours on both layers: buck and DC side on the left, everything below the optocouplers.
# The 24 VAC side (terminals, relay contacts, optocoupler inputs) has no GND copper.
GND_POUR = [(0, 31), (48.8, 31), (48.8, 64), (150, 64), (150, 110), (0, 110)]

# Buck copper, locked (route_pcb.py keeps the autorouter out of the buck area).
# (net, layer, width, points); a point is (x, y) or "REF.PAD".
BUCK_TRACKS = [
    # input: C3/C22 -> VIN, plus the stub the autorouter connects VDC to
    ("VDC", "F.Cu", 1.0, [(3, 32.5), (3, 46.47), "C3.1", "C22.1"]),
    ("VDC", "F.Cu", 0.6, ["C22.1", "U1.2"]),
    # second VDC stub along the left edge, away from SW: supply sense divider (R38) below
    ("VDC", "F.Cu", 0.5, [(3, 46.47), (3, 61)]),
    # SW node: pin 8 -> D3 cathode -> L1, bootstrap capacitor
    ("/Power/BUCK_SW", "F.Cu", 0.6, ["U1.8", (20.5, 45.09)]),
    ("/Power/BUCK_SW", "F.Cu", 1.5, [(20.5, 45.09), "L1.2"]),
    ("/Power/BUCK_SW", "F.Cu", 1.5, ["D3.1", (25.4, 45.09)]),
    ("/Power/BUCK_SW", "F.Cu", 0.5, ["C4.2", (17.5, 42.6), (18.7, 43.8), "U1.8"]),
    ("/Power/BUCK_BOOT", "F.Cu", 0.4, ["C4.1", (13.3, 43.35), "U1.1"]),
    # output: L1 -> C7/C8, plus the stub towards the relays and D4
    ("+5V", "F.Cu", 1.5, ["L1.1", (41.6, 45.09), (43.0, 46.47), "C8.1"]),
    ("+5V", "F.Cu", 1.0, ["C8.1", (49.4, 46.47)]),
    # power GND on top: C7/C8 -> D3 anode -> C3/C22 (input loop closes through D3)
    ("GND", "F.Cu", 1.5, ["C7.2", (44, 34.5)]),
    ("GND", "F.Cu", 1.5, ["C8.2", (47, 34.5), (16, 34.5), (16, 39.5)]),
    ("GND", "F.Cu", 1.5, ["D3.2", (6.7, 39.5), "C3.2"]),
    ("GND", "F.Cu", 1.5, [(10.2, 39.5), "C22.2"]),
    ("GND", "F.Cu", 0.6, ["U1.7", (16.6, 46.36)]),
    # compensation, RT and feedback (feedback divider sensed at C7)
    ("/Power/BUCK_COMP", "F.Cu", 0.3, ["U1.6", (23, 47.64), "R2.1"]),
    ("/Power/BUCK_COMP", "F.Cu", 0.3, [(23, 50.2), (25.8, 50.2), "C6.1"]),
    ("/Power/BUCK_CC", "F.Cu", 0.3, ["R2.2", "C5.1"]),
    ("/Power/BUCK_RT", "F.Cu", 0.3, ["U1.4", "R1.1"]),
    ("/Power/BUCK_FB", "F.Cu", 0.3, ["U1.5", (19.6, 48.91), "R4.1", "R3.2"]),
    ("+5V", "F.Cu", 0.3, ["R3.1", (16.8, 58.5), (44, 58.5), "C7.1"]),
    # analog GND to vias
    ("GND", "F.Cu", 0.4, ["R1.2", (13.3, 55.2)]),
    ("GND", "F.Cu", 0.4, ["R4.2", (19.6, 55.2)]),
    ("GND", "F.Cu", 0.4, ["C6.2", (25.8, 55.2)]),
    ("GND", "F.Cu", 0.4, ["C5.2", (24.6, 56.95)]),
    # bottom spine: joins the vias and the U1 thermal pad; the stub at (16, 61) is
    # where the autorouter connects the rest of GND
    ("GND", "B.Cu", 0.8, [(6.7, 41.5), (16, 41.5), (16, 61)]),
    ("GND", "B.Cu", 0.8, [(16, 37), (16, 41.5)]),
    ("GND", "B.Cu", 0.8, [(13.3, 55.2), (25.8, 55.2)]),
    ("GND", "B.Cu", 0.8, [(24.6, 55.2), (24.6, 56.95)]),
]
BUCK_VIAS = [  # GND, 0.8/0.4
    (6.7, 41.5), (10.2, 41.5), (16, 37), (22, 34.5), (28, 34.5), (34, 34.5), (40, 34.5), (44, 38), (47, 38),
    (13.3, 55.2), (19.6, 55.2), (25.8, 55.2), (24.6, 56.95),
]

SILK_TEXT = [("24VAC", 16.5, 14.6), ("HI HAPPY GARDEN shield v0.1", 75, 108), ("SWD", 64, 96)]
# No room for these references next to the valve terminal legend: they stay on the fab layer.
HIDDEN_REFS = ("D6", "D8", "D10", "D12", "D14")
# Valve terminal legend, one label under each pin of J2 (pad 1 at x=135.4, pitch 5.08, rotated).
SILK_TEXT += [(t, 135.4 - i * 5.08, 13.6) for i, t in enumerate(("Z1", "Z2", "Z3", "Z4", "MV", "COM"))]


def mm(v):
    return pcbnew.FromMM(v)


def pt(x, y):
    return pcbnew.VECTOR2I(mm(OX + x), mm(OY + y))


def mpn_of(comp):
    return next((f.text for f in comp.iter("field") if f.get("name") == "MPN"), None)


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
        comps.append(dict(ref=c.get("ref"), value=c.findtext("value"), mpn=mpn_of(c), footprint=c.findtext("footprint"),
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


def pad_pos(board, spec):
    ref, num = spec.split(".")
    pads = [p for p in board.FindFootprintByReference(ref).Pads() if p.GetNumber() == num]
    return pads[0].GetPosition()


def add_buck_copper(board, nets):
    for net, layer, width, points in BUCK_TRACKS:
        pos = [pad_pos(board, p) if isinstance(p, str) else pt(*p) for p in points]
        for a, b in zip(pos, pos[1:]):
            t = pcbnew.PCB_TRACK(board)
            t.SetStart(a)
            t.SetEnd(b)
            t.SetWidth(mm(width))
            t.SetLayer(board.GetLayerID(layer))
            t.SetNet(nets[net])
            t.SetLocked(True)
            board.Add(t)
    for x, y in BUCK_VIAS:
        v = pcbnew.PCB_VIA(board)
        v.SetPosition(pt(x, y))
        v.SetWidth(pcbnew.F_Cu, mm(0.8))
        v.SetDrill(mm(0.4))
        v.SetNet(nets["GND"])
        v.SetLocked(True)
        board.Add(v)


def add_gnd_pour(board, nets, layer, name):
    zone = pcbnew.ZONE(board)
    zone.SetLayer(layer)
    zone.SetNet(nets["GND"])
    zone.SetZoneName(name)
    zone.SetLocalClearance(mm(0.3))
    zone.SetMinThickness(mm(0.25))
    # SMD pads solid (low impedance, no starved thermals between fine-pitch pins),
    # through-hole pads with thermal relief (hand soldering)
    zone.SetPadConnection(pcbnew.ZONE_CONNECTION_THT_THERMAL)
    outline = zone.Outline()
    outline.NewOutline()
    for x, y in GND_POUR:
        outline.Append(mm(OX + x), mm(OY + y))
    board.Add(zone)


def silk_offenders(path):
    """References involved in silkscreen DRC violations (overlap or clipped by the mask)."""
    with tempfile.TemporaryDirectory() as tmp:
        out = os.path.join(tmp, "drc.json")
        subprocess.run(["kicad-cli", "pcb", "drc", "--severity-all", "--format", "json", "-o", out, path],
                       check=True, capture_output=True)
        with open(out, encoding="utf-8") as f:
            violations = json.load(f)["violations"]
    refs = set()
    for v in violations:
        if v["type"].startswith("silk"):
            for i in v["items"]:
                if i["description"].startswith("Reference field of "):
                    refs.add(i["description"].split()[-1])
    return refs


def fix_silk(path, rounds=6):
    """Moves each reference that collides on the silkscreen around its footprint (above,
    below, left, right, horizontal text) until the DRC is clean; the ones that never fit
    go to the fab layer."""
    tries = {}
    for _ in range(rounds):
        refs = silk_offenders(path)
        if not refs:
            break
        board = pcbnew.LoadBoard(path)
        for ref in refs:
            fp = board.FindFootprintByReference(ref)
            field = fp.Reference()
            bb = courtyard_bbox(fp)
            half = len(ref) * 0.45 + 0.3   # mm, half the text length at 1 mm height
            c = bb.GetCenter()
            cands = [(c.x, bb.GetTop() - mm(0.8)), (c.x, bb.GetBottom() + mm(0.8)),
                     (bb.GetLeft() - mm(half), c.y), (bb.GetRight() + mm(half), c.y)]
            k = tries.get(ref, 0)
            tries[ref] = k + 1
            if k < len(cands):
                field.SetTextAngle(pcbnew.EDA_ANGLE(0, pcbnew.DEGREES_T))
                field.SetPosition(pcbnew.VECTOR2I(int(cands[k][0]), int(cands[k][1])))
            else:
                field.SetLayer(pcbnew.F_Fab)
        board.Save(path)
    left = silk_offenders(path)
    print("silkscreen: %d references moved, still colliding: %s" % (len(tries), sorted(left) or "none"))


def set_3d_models(fp):
    """Replaces the library 3D models of fp with the MODELS_3D ones, if it has an entry."""
    fpid = fp.GetFPID()
    models = MODELS_3D.get("%s:%s" % (fpid.GetLibNickname(), fpid.GetLibItemName()))
    if not models:
        return
    fp.Models().clear()
    for name, x, y, z in models:
        m = pcbnew.FP_3DMODEL()
        m.m_Filename = MODELS_3D_DIR + name
        m.m_Offset = pcbnew.VECTOR3D(x, y, z)
        fp.Models().push_back(m)


def set_mpn(fp, mpn):
    if mpn:
        fp.SetField("MPN", mpn)
        fp.GetFieldByName("MPN").SetVisible(False)


def update_fields(out):
    comps, _ = read_netlist()
    board = pcbnew.LoadBoard(out)
    for c in comps:
        fp = board.FindFootprintByReference(c["ref"])
        assert fp is not None and fp.GetFPIDAsString() == c["footprint"], "%s: footprint changed" % c["ref"]
        fp.SetValue(c["value"])
        set_mpn(fp, c["mpn"])
    board.Save(out)
    print("values and part numbers updated in", out)


def update_models(out):
    board = pcbnew.LoadBoard(out)
    for fp in board.GetFootprints():
        set_3d_models(fp)
    board.Save(out)
    print("3D models updated in", out)


def main():
    out = os.path.join(OUT_DIR, PROJECT + ".kicad_pcb")
    if "--update-models" in sys.argv:
        update_models(out)
        return
    if "--update-fields" in sys.argv:
        update_fields(out)
        return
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
        set_3d_models(fp)
        fp.SetReference(c["ref"])
        fp.SetValue(c["value"])
        set_mpn(fp, c["mpn"])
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
        if c["ref"] in HIDDEN_REFS:
            fp.Reference().SetLayer(pcbnew.F_Fab)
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

    add_buck_copper(board, nets)
    add_gnd_pour(board, nets, pcbnew.B_Cu, "GND_B")
    add_gnd_pour(board, nets, pcbnew.F_Cu, "GND_F")
    pcbnew.ZONE_FILLER(board).Fill(board.Zones())

    board.Save(out)
    fix_silk(out)
    print("written", out)


if __name__ == "__main__":
    main()
