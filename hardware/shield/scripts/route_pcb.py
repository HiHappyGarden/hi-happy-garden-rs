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
  route_pcb.py route <freerouting> [--force]

<freerouting> is the launcher of the Freerouting 2.5.0 Linux bundle
(freerouting-2.5.0-linux-x64/bin/freerouting, it ships its own Java runtime). It is always
run without network (unshare -rn), because Freerouting 2.x sends usage analytics.

Steps:
  1. 24 VAC nets (classes AC24V, ACsig) only, kept out of the logic area and of the buck,
     preferring the top layer; then they are locked.
  2. All the other nets except the buck-internal ones (routed by hand in gen_pcb.py), with
     the bottom layer made expensive so that the bottom GND pour stays as whole as possible.
  3. The nets that went through the buck (VDC and +5V always, since the router does not
     see the locked buck connections) are rerouted with a keepout on the buck, reaching
     it only through the locked stubs.
  4. Tracks that Freerouting necked down below the class width are widened back where
     the DRC allows it, clearances rounded just below the rule are fixed, GND stitching
     vias are added where both pours are present, and the zones are refilled.

Locked tracks and vias (the buck) are kept. The command refuses to touch a board that
already has unlocked tracks unless --force is given, because once routing is edited by
hand in KiCad the board is the source of truth.
"""

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile

import pcbnew

HERE = os.path.dirname(os.path.abspath(__file__))
PCB = os.path.normpath(os.path.join(HERE, "..", "hhg-shield.kicad_pcb"))
OX, OY = 50.0, 50.0  # board top-left corner on the page (same as gen_pcb.py)

AC_CLASSES = ("AC24V", "ACsig")
# Areas in board coordinates (mm). Logic: below the optocouplers; buck: left middle.
LOGIC_AREA = [(0, 31), (49, 31), (49, 61.5), (150, 61.5), (150, 110), (0, 110)]
BUCK_AREA = [(1.8, 33.2), (48.8, 33.2), (48.8, 60), (1.8, 60)]
# Nets that live only inside the buck: complete in gen_pcb.py, never given to the router.
BUCK_NETS = ("/Power/BUCK_SW", "/Power/BUCK_BOOT", "/Power/BUCK_COMP", "/Power/BUCK_CC", "/Power/BUCK_FB",
             "/Power/BUCK_RT")
EDGE = 0.6  # mm, copper-free strip along the board edge (board 150 x 110)
EDGE_AREAS = [[(0, 0), (150, 0), (150, EDGE), (0, EDGE)], [(0, 110 - EDGE), (150, 110 - EDGE), (150, 110), (0, 110)],
              [(0, 0), (EDGE, 0), (EDGE, 110), (0, 110)], [(150 - EDGE, 0), (150, 0), (150, 110), (150 - EDGE, 110)]]

# Layer costs: (preferred direction, against preferred direction).
COSTS_AC = {"F.Cu": ("horizontal", 1.0, 1.5), "B.Cu": ("vertical", 2.0, 3.0)}
COSTS_SIGNAL = {"F.Cu": ("horizontal", 1.0, 1.6), "B.Cu": ("vertical", 3.0, 4.0)}

STITCH_PITCH = 5.0   # mm
STITCH_VIA = (0.6, 0.3)
MIN_NECK = 0.2       # mm, floor when the class width does not fit


def mm(v):
    return pcbnew.FromMM(v)


def dsn_xy(x, y):
    # KiCad DSN: micrometres, y up
    return "%d %d" % (round((OX + x) * 1000), -round((OY + y) * 1000))


def strip_planes(text):
    """Removes the (plane ...) entries: otherwise Freerouting only drops a via from each GND
    pad towards the pour, and pads outside the pour stay unconnected. GND is routed as a
    normal net; the pours are filled on top after the import."""
    out, i = [], 0
    while True:
        j = text.find("(plane ", i)
        if j < 0:
            out.append(text[i:])
            return "".join(out)
        out.append(text[i:j])
        depth, k = 0, j
        while True:
            depth += {"(": 1, ")": -1}.get(text[k], 0)
            k += 1
            if depth == 0:
                break
        i = k


def blocks(text, start, end):
    """Yields (begin, stop) of the top-level "(...)" blocks in text[start:end], honouring
    double-quoted tokens (net names such as "unconnected-(K1-Pad4)")."""
    i = start
    while i < end:
        if text[i] != "(":
            i += 1
            continue
        depth, k, quoted = 0, i, False
        while True:
            c = text[k]
            if c == '"':
                quoted = not quoted
            elif not quoted:
                depth += {"(": 1, ")": -1}.get(c, 0)
            k += 1
            if depth == 0:
                break
        yield i, k
        i = k


def section(text, name):
    """(begin, end) of the content of a top-level section such as "  (network"."""
    i = text.index("\n  (%s\n" % name) + 1
    for b, e in blocks(text, i, len(text)):
        return b + len(name) + 1, e - 1


def net_of(block):
    """Net name of a "(net NAME ...)" block, or of the "(net NAME)" inside a wire/via."""
    j = block.index("(net ") + 5
    if block[j] == '"':
        return block[j + 1:block.index('"', j + 1)]
    k = j
    while block[k] not in " )\n":
        k += 1
    return block[j:k]


def keep_only_nets(text, keep, drop_pins=frozenset()):
    """Removes the pins of every net not in `keep`: their pads become netless obstacles and
    their wires stay as obstacles, so Freerouting has nothing to connect on those nets.
    The pins in `drop_pins` ("REF-PAD") are removed from the kept nets too."""
    b0, e0 = section(text, "network")
    out, last = [], b0
    for b, e in blocks(text, b0, e0):
        blk = text[b:e]
        if not blk.startswith("(net "):
            continue
        if net_of(blk) not in keep:
            name = blk[5:].split("\n")[0].split(" (")[0].strip()
            out.append(text[last:b] + "(net %s)" % name)
            last = e
        elif drop_pins:
            new = re.sub(r"(?<=[\s(])(\S+-\S+)(?=[\s)])",
                         lambda m: "" if m.group(1) in drop_pins else m.group(1), blk)
            out.append(text[last:b] + new)
            last = e
    out.append(text[last:e0])
    return text[:b0] + "".join(out) + text[e0:]


def structure_extras(areas, costs):
    # autoroute_settings must come before the keepouts: in the other order Freerouting
    # 2.5.0 loads an empty board.
    rules = " ".join("(layer_rule %s (active on) (preferred_direction %s) (preferred_direction_trace_costs %s)"
                     " (against_preferred_direction_trace_costs %s))" % (layer, d, p, a)
                     for layer, (d, p, a) in costs.items())
    lines = ["    (autoroute_settings (fanout off) (autoroute on) (postroute on) (vias on) (via_costs 50)"
             " (plane_via_costs 5) (start_ripup_costs 100) %s)" % rules]
    for area in areas:
        pts = " ".join(dsn_xy(x, y) for x, y in area + area[:1])
        for layer in ("F.Cu", "B.Cu"):
            lines.append('    (keepout "" (polygon %s 0 %s))' % (layer, pts))
    return "\n".join(lines) + "\n"


def net_names(board, pred):
    return {str(n.GetNetname()) for n in board.GetNetInfo().NetsByNetcode().values() if pred(n)}


def export_dsn(board, dsn, areas, costs, keep=None, drop_pins=frozenset()):
    """keep: names of the nets given to the router (None: all). Keepouts are only safe when
    no kept net has pads or locked copper inside them: Freerouting counts those as
    violations and then considers the net unconnected."""
    if not pcbnew.ExportSpecctraDSN(board, dsn):
        sys.exit("DSN export failed")
    with open(dsn, encoding="utf-8") as f:
        text = strip_planes(f.read())
    if keep is not None:
        text = keep_only_nets(text, keep, drop_pins)
    marker = "  (placement"
    k = text.rfind("  )\n", 0, text.index(marker))
    text = text[:k] + structure_extras(areas, costs) + text[k:]
    with open(dsn, "w", encoding="utf-8") as f:
        f.write(text)


def run_freerouting(freerouting, dsn, ses, neckdown):
    cmd = ["unshare", "-rn", freerouting, "--gui.enabled=false", "-de", dsn, "-do", ses,
           "--router.autorouter.max_passes=100", "--router.automatic_neckdown=%s" % str(neckdown).lower(),
           "--router.fanout.enabled=false"]
    print("running:", " ".join(cmd))
    res = subprocess.run(cmd, capture_output=True, text=True)
    log = res.stdout + res.stderr
    with open(ses + ".log", "w", encoding="utf-8") as f:
        f.write(log)
    if res.returncode != 0 or not os.path.exists(ses):
        sys.exit("Freerouting failed, see %s.log" % ses)
    for line in log.splitlines():
        if "unrouted" in line.lower() or "incomplete" in line.lower() or "CLI router setting" in line:
            print("  ", line.strip()[-160:])


def xy(p):
    return (p.x, p.y)


def snapshot_locked(board):
    items = []
    for t in board.GetTracks():
        if not t.IsLocked():
            continue
        if t.GetClass() == "PCB_VIA":
            items.append(("via", xy(t.GetPosition()), t.GetWidth(pcbnew.F_Cu), t.GetDrill(), t.GetNetCode()))
        else:
            items.append(("track", xy(t.GetStart()), xy(t.GetEnd()), t.GetWidth(), t.GetLayer(), t.GetNetCode()))
    return items


def restore_locked(board, items):
    """SES import replaces all the tracks: puts back the locked ones that went missing and
    re-locks the ones Freerouting returned as protected wires."""
    present = {}
    for t in board.GetTracks():
        if t.GetClass() == "PCB_VIA":
            present[("via", xy(t.GetPosition()), t.GetNetCode())] = t
        else:
            present[("track", xy(t.GetStart()), xy(t.GetEnd()), t.GetLayer(), t.GetNetCode())] = t
            present[("track", xy(t.GetEnd()), xy(t.GetStart()), t.GetLayer(), t.GetNetCode())] = t
    added = 0
    for it in items:
        if it[0] == "via":
            key = ("via", it[1], it[4])
        else:
            key = ("track", it[1], it[2], it[4], it[5])
        if key in present:
            present[key].SetLocked(True)
            continue
        if it[0] == "via":
            v = pcbnew.PCB_VIA(board)
            v.SetPosition(pcbnew.VECTOR2I(*it[1]))
            v.SetWidth(pcbnew.F_Cu, it[2])
            v.SetDrill(it[3])
            v.SetNetCode(it[4])
            v.SetLocked(True)
            board.Add(v)
        else:
            t = pcbnew.PCB_TRACK(board)
            t.SetStart(pcbnew.VECTOR2I(*it[1]))
            t.SetEnd(pcbnew.VECTOR2I(*it[2]))
            t.SetWidth(it[3])
            t.SetLayer(it[4])
            t.SetNetCode(it[5])
            t.SetLocked(True)
            board.Add(t)
        added += 1
    return added


def route_phase(board, freerouting, tmp, name, areas, costs, keep=None, drop_pins=frozenset(), neckdown=True):
    dsn, ses = os.path.join(tmp, name + ".dsn"), os.path.join(tmp, name + ".ses")
    export_dsn(board, dsn, areas + EDGE_AREAS, costs, keep, drop_pins)
    locked = snapshot_locked(board)
    run_freerouting(freerouting, dsn, ses, neckdown)
    if not pcbnew.ImportSpecctraSES(board, ses):
        sys.exit("SES import failed: " + ses)
    added = restore_locked(board, locked)
    print("%s: %d tracks/vias (%d locked items restored)" % (name, len(board.GetTracks()), added))


def drc(board, tmp):
    """Runs the KiCad DRC on a saved copy; returns the violations (JSON)."""
    path = os.path.join(tmp, "drc.kicad_pcb")
    shutil.copy(PCB.replace(".kicad_pcb", ".kicad_pro"), os.path.join(tmp, "drc.kicad_pro"))
    pcbnew.ZONE_FILLER(board).Fill(board.Zones())
    board.Save(path)
    out = os.path.join(tmp, "drc.json")
    subprocess.run(["kicad-cli", "pcb", "drc", "--format", "json", "--severity-error", "-o", out, path],
                   check=True, capture_output=True)
    with open(out, encoding="utf-8") as f:
        return json.load(f)["violations"]


def widen_necks(board, tmp):
    """Freerouting narrows tracks to pass between pads. Widen them back to the class width,
    or at least to MIN_NECK, wherever the DRC stays clean."""
    narrow = {}
    for t in board.GetTracks():
        if t.GetClass() != "PCB_TRACK":
            continue
        cls = board.GetDesignSettings().m_NetSettings.GetNetClassByName(t.GetNetClassName()).GetTrackWidth()
        if t.GetWidth() < cls:
            narrow[t.m_Uuid.AsString()] = (t, t.GetWidth(), cls)
    for target in ("class", "min"):
        for t, orig, cls in narrow.values():
            t.SetWidth(cls if target == "class" else max(orig, min(cls, mm(MIN_NECK))))
        bad = set()
        for v in drc(board, tmp):
            bad.update(i["uuid"] for i in v["items"])
        for uid in list(narrow):
            t, orig, cls = narrow[uid]
            if uid in bad:
                t.SetWidth(orig)
            else:
                del narrow[uid]
    left = sorted(round(pcbnew.ToMM(t.GetWidth()), 3) for t, _, _ in narrow.values())
    print("necks left below the target width:", left)


def fix_clearances(board, tmp):
    """Freerouting rounds some clearances just below the rule (0.19 instead of 0.2 mm):
    narrows the offending unlocked track by the missing amount."""
    tracks = {t.m_Uuid.AsString(): t for t in board.GetTracks() if t.GetClass() == "PCB_TRACK"}
    fixed = 0
    for v in drc(board, tmp):
        m = re.search(r"clearance ([\d.]+) mm; actual ([\d.]+) mm", v["description"])
        if v["type"] != "clearance" or not m:
            continue
        missing = float(m.group(1)) - float(m.group(2))
        for i in v["items"]:
            t = tracks.get(i["uuid"])
            if t is not None and not t.IsLocked():
                t.SetWidth(max(mm(0.15), t.GetWidth() - mm(2 * missing + 0.01)))
                fixed += 1
                break
    print("tracks narrowed for clearance:", fixed)


def in_area(p, area):
    xs, ys = [a[0] for a in area], [a[1] for a in area]
    x, y = pcbnew.ToMM(p.x) - OX, pcbnew.ToMM(p.y) - OY
    return min(xs) < x < max(xs) and min(ys) < y < max(ys)


def crosses(t, area):
    if t.GetClass() == "PCB_VIA":
        return in_area(t.GetPosition(), area)
    a, b = t.GetStart(), t.GetEnd()
    return any(in_area(pcbnew.VECTOR2I(int(a.x + (b.x - a.x) * k / 20), int(a.y + (b.y - a.y) * k / 20)), area)
               for k in range(21))


def report_buck(board):
    """The buck nets are not given to the router; VDC and +5V are, and should only reach the
    locked stubs. Prints what the router added inside the buck area, for review."""
    extra = [str(t.GetNetname()) for t in board.GetTracks()
             if not t.IsLocked() and str(t.GetNetname()) in ("VDC", "+5V") and crosses(t, BUCK_AREA)]
    print("router tracks of VDC/+5V inside the buck:", len(extra))


def gnd_zones(board):
    zones = {}
    for z in board.Zones():
        if z.GetNetname() == "GND" and not z.GetIsRuleArea():
            zones[z.GetLayer()] = z
    return zones


def add_stitching(board):
    zones = gnd_zones(board)
    pcbnew.ZONE_FILLER(board).Fill(board.Zones())
    gnd = board.GetNetcodeFromNetname("GND")
    r = mm(STITCH_VIA[0] / 2 + 0.35)   # via radius + clearance margin to the pour edge
    ring = [pcbnew.VECTOR2I(int(r * c), int(r * s)) for c, s in
            ((1, 0), (-1, 0), (0, 1), (0, -1), (0.7, 0.7), (-0.7, 0.7), (0.7, -0.7), (-0.7, -0.7))]
    holes = [(p.GetPosition(), p.GetDrillSize().x) for p in board.GetPads() if p.GetDrillSize().x > 0]
    holes += [(t.GetPosition(), t.GetDrill()) for t in board.GetTracks() if t.GetClass() == "PCB_VIA"]

    def far_from_holes(p):
        # hole-to-hole 0.25 mm (board default) plus margin
        return all((p - h).EuclideanNorm() > (d + mm(STITCH_VIA[1])) / 2 + mm(0.5) for h, d in holes)

    added = 0
    y = 1.0
    while y < 110:
        x = 1.0
        while x < 150:
            p = pcbnew.VECTOR2I(mm(OX + x), mm(OY + y))
            if far_from_holes(p) and all(all(zones[layer].GetFilledPolysList(layer).Contains(p + d) for d in ring)
                                         for layer in (pcbnew.F_Cu, pcbnew.B_Cu)):
                v = pcbnew.PCB_VIA(board)
                v.SetPosition(p)
                v.SetWidth(pcbnew.F_Cu, mm(STITCH_VIA[0]))
                v.SetDrill(mm(STITCH_VIA[1]))
                v.SetNetCode(gnd)
                board.Add(v)
                added += 1
            x += STITCH_PITCH
        y += STITCH_PITCH
    pcbnew.ZONE_FILLER(board).Fill(board.Zones())
    print("stitching vias:", added)


def fix_starved_thermals(board, tmp):
    """Pads whose thermal relief is cut by tracks get a solid zone connection."""
    pads = {p.m_Uuid.AsString(): p for p in board.GetPads()}
    fixed = []
    for v in drc(board, tmp):
        if v["type"] == "starved_thermal":
            for i in v["items"]:
                p = pads.get(i["uuid"])
                if p is not None:
                    p.SetLocalZoneConnection(pcbnew.ZONE_CONNECTION_FULL)
                    fixed.append("%s.%s" % (p.GetParentFootprint().GetReference(), p.GetNumber()))
    if fixed:
        pcbnew.ZONE_FILLER(board).Fill(board.Zones())
    print("pads switched to solid zone connection:", fixed)


def route(freerouting):
    board = pcbnew.LoadBoard(PCB)
    unlocked = [t for t in board.GetTracks() if not t.IsLocked()]
    if unlocked and "--force" not in sys.argv:
        sys.exit("%s already has unlocked tracks: use --force to replace them." % PCB)
    for t in unlocked:
        board.Delete(t)  # Delete, not Remove: Remove() confuses the SWIG ownership
    with tempfile.TemporaryDirectory() as tmp:
        # Neckdown stays on (the 1 mm AC tracks must reach the 1.27 mm pitch pins of the
        # ACS724); widen_necks() restores the widths afterwards.
        ac = net_names(board, lambda n: n.GetNetClassName() in AC_CLASSES)
        route_phase(board, freerouting, tmp, "ac", [LOGIC_AREA], COSTS_AC, keep=ac)
        for t in board.GetTracks():
            if t.GetNetClassName() in AC_CLASSES:
                t.SetLocked(True)
        # No buck keepout here: VDC, +5V and GND have pads inside it (see export_dsn). The AC
        # nets stay in the DSN (removing their pins would drop their 0.5 mm clearance); the
        # router sees some of their necked-down locked tracks as incomplete and adds copies,
        # which are removed afterwards.
        others = net_names(board, lambda n: str(n.GetNetname()) not in BUCK_NETS)
        route_phase(board, freerouting, tmp, "signals", [], COSTS_SIGNAL, keep=others)
        copies = [t for t in board.GetTracks() if not t.IsLocked() and t.GetNetClassName() in AC_CLASSES]
        for t in copies:
            board.Delete(t)  # Delete, not Remove: Remove() confuses the SWIG ownership
        print("router copies of AC tracks removed:", len(copies))
        # Reroute with the buck keepout every net that went through the buck (VDC and +5V
        # included: they must reach the buck only through the locked stubs). The pins inside
        # the buck are hidden from the router, which would otherwise count them as keepout
        # violations. The other unlocked tracks may be moved by the router to make room, so
        # the check is repeated.
        inside = {"%s-%s" % (p.GetParentFootprint().GetReference(), p.GetNumber())
                  for p in board.GetPads() if in_area(p.GetPosition(), BUCK_AREA)}
        for attempt in range(3):
            detour = {str(t.GetNetname()) for t in board.GetTracks()
                      if not t.IsLocked() and crosses(t, BUCK_AREA) and str(t.GetNetname()) != "GND"}
            if not detour:
                break
            print("rerouting around the buck:", sorted(detour))
            for t in list(board.GetTracks()):
                if not t.IsLocked() and str(t.GetNetname()) in detour:
                    board.Delete(t)  # Delete, not Remove: Remove() confuses the SWIG ownership
            route_phase(board, freerouting, tmp, "detour%d" % attempt, [BUCK_AREA], COSTS_SIGNAL, keep=others,
                        drop_pins=inside)
        report_buck(board)
        widen_necks(board, tmp)
        fix_clearances(board, tmp)
        add_stitching(board)
        fix_starved_thermals(board, tmp)
    board.Save(PCB)
    print("saved", PCB)
    with tempfile.TemporaryDirectory() as tmp:
        out = os.path.join(tmp, "drc.json")
        subprocess.run(["kicad-cli", "pcb", "drc", "--schematic-parity", "--severity-all", "--format", "json",
                        "-o", out, PCB], check=True, capture_output=True)
        with open(out, encoding="utf-8") as f:
            rep = json.load(f)
    counts = {}
    for v in rep["violations"]:
        counts[v["type"]] = counts.get(v["type"], 0) + 1
    print("DRC:", counts, "unconnected:", len(rep["unconnected_items"]),
          "parity:", len(rep["schematic_parity"]))


def main():
    if len(sys.argv) < 3 or sys.argv[1] != "route":
        sys.exit(__doc__)
    route(os.path.abspath(sys.argv[2]))


if __name__ == "__main__":
    main()
