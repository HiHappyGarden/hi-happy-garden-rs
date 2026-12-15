#!/usr/bin/env python3
# Hi Happy Garden
# Copyright (C) 2023/2027 Antonio Salsi <passy.linux@zresa.it>
#
# This program is free software; you can redistribute it and/or modify
# it under the terms of the GNU General Public License as published by
# the Free Software Foundation; either version 2 of the License, or
# any later version.
"""Generates the 3D model of the controller enclosure, built from standard parts.

Parts:
  - Hammond 1554V2GY: polycarbonate box, 240 x 160 x 90.5 mm, IP66, UL Type 4/4X
    (drawing "1554V" REV 28.02.2020).
  - Hammond 1554VPL: 16 ga galvanised steel inner panel, 231.47 x 146.74 x 1.63 mm, fixed
    on the box's M3 brass inserts (201.5 x 127 mm).
  - Four M3 x 10 mm female/female hex spacers holding the shield (holes 142 x 102 mm)
    on the inner panel. The shield needs no change.
  - ONPOW GQ16F-10/J/S: 16 mm stainless steel momentary pushbutton (1NO, IP65, IK08,
    M16x1, cutout 16 mm, panel up to 6 mm) in the lid: front-panel Btn (GP18).
  - Cable gland holes in the bottom wall: M20 for the valve cable, M16 for 24 VAC.

The box is modelled from the outside and inside dimensions on the drawing; ribs, card
guides, DIN tabs and the gasket groove are left out. Where the drawing gives no value
(floor/lid thickness split, boss diameter, corner radius) the value is marked ASSUMED.
For the final check replace the box with the STEP model Hammond publishes.

Axes: X along the 240 mm side, Y along the 160 mm side, Z up from the bottom of the
box (the lid is on top). Mounted on a wall, -Y points down: the glands face the ground
and the shield is turned 180 degrees so that its terminals face the glands.

Usage: gen_enclosure.py [--shield-step PATH] [--out-dir DIR] [--no-render] [--with-shield-step]
Needs CadQuery (pip install cadquery); rendering also needs vtk, which CadQuery pulls in.
"""

import argparse
import os
import sys

import cadquery as cq

HERE = os.path.dirname(os.path.abspath(__file__))
DEFAULT_SHIELD_STEP = os.path.normpath(
    os.path.join(HERE, "..", "..", "shield", "3d", "hhg-shield.step"))
DEFAULT_OUT_DIR = os.path.normpath(os.path.join(HERE, "..", "3d"))

# --- Hammond 1554V2GY (drawing 1554V) -------------------------------------------------
BOX_L, BOX_W = 240.0, 160.0
BASE_H = 70.5               # outside height of the base
LID_H = 20.0                # outside height of the lid
IN_L, IN_W = 232.26, 148.26
IN_H = 83.5                 # inside height, base + lid
FLOOR_T = 4.0               # ASSUMED split: 4.00 and 3.00 on section B-B, 4 + 3 = 90.5 - 83.5
LID_T = 3.0
CORNER_R = 3.0              # ASSUMED outside vertical corner radius
COVER_SCREW_X, COVER_SCREW_Y = 227.0, 147.0   # M4 inserts, outside the gasket
COVER_COL_D = 10.0          # ASSUMED column diameter around the M4 insert
PANEL_BOSS_X, PANEL_BOSS_Y = 201.5, 127.0     # M3 brass inserts for panel / PCB
PANEL_BOSS_H = 6.0          # 6.00 on section A-A, read as boss height above the floor
PANEL_BOSS_D = 8.0          # ASSUMED

# --- Hammond 1554VPL inner panel (drawing "1554U PANEL", same outline as on 1554V) ----
PANEL_L, PANEL_W, PANEL_T = 231.47, 146.74, 1.63
PANEL_NOTCH_R = 9.53        # corner reliefs around the cover screw columns
PANEL_HOLE_D = 4.0          # ASSUMED, diameter not on the drawing

# --- Shield ---------------------------------------------------------------------------
PCB_L, PCB_W, PCB_T = 150.0, 110.0, 1.6
PCB_HOLE_X, PCB_HOLE_Y = 142.0, 102.0
SHIELD_STEP_CENTRE = (125.0, -105.0)   # board centre in the KiCad STEP coordinates
PCB_Y = 6.0                 # board centre in Y: about 25 mm free below for the wires
SPACER_H = 10.0             # M3 x 10 F/F hex spacer
SPACER_AF = 5.5             # across flats of a standard M3 spacer

# --- ONPOW GQ16F-10/J/S (product drawing "GQ16F-J") -----------------------------------
BTN_BEZEL_D = 18.0
BTN_BEZEL_H = 1.5           # above the panel
BTN_ACT_D = 11.8
BTN_THREAD_D = 16.0         # M16x1
BTN_DEPTH = 17.5            # behind the panel, terminals included
BTN_NUT_AC = 21.8           # nut across corners
BTN_NUT_T = 4.0             # ASSUMED, not on the drawing
BTN_CUTOUT_D = 16.0
BTN_PANEL_MAX = 6.0
BTN_POS = (70.0, -30.0)     # on the lid: lower right with the box on the wall

# --- Cable glands (holes only; check against the gland datasheet) ---------------------
GLANDS = [
    # (name, x, hole diameter); centre height GLAND_Z on the -Y wall
    ("M20 valves", -47.0, 20.5),   # in front of J2 (valve terminals)
    ("M16 24VAC", 59.0, 16.5),     # in front of J1 (24 VAC terminals)
]
GLAND_Z = 40.0

PANEL_Z = FLOOR_T + PANEL_BOSS_H
PCB_Z = PANEL_Z + PANEL_T + SPACER_H
LID_INNER_Z = FLOOR_T + IN_H


def corner_points(dx, dy, cx=0.0, cy=0.0):
    return [(cx + sx * dx / 2, cy + sy * dy / 2) for sx in (-1, 1) for sy in (-1, 1)]


def make_base():
    body = (cq.Workplane("XY").rect(BOX_L, BOX_W).extrude(BASE_H)
            .edges("|Z").fillet(CORNER_R))
    cavity = (cq.Workplane("XY").workplane(offset=FLOOR_T)
              .rect(IN_L, IN_W).extrude(BASE_H))
    base = body.cut(cavity)
    cols = (cq.Workplane("XY").pushPoints(corner_points(COVER_SCREW_X, COVER_SCREW_Y))
            .circle(COVER_COL_D / 2).extrude(BASE_H)
            .faces(">Z").workplane()
            .pushPoints(corner_points(COVER_SCREW_X, COVER_SCREW_Y)).hole(4.0, 15.0))
    bosses = (cq.Workplane("XY").workplane(offset=FLOOR_T)
              .pushPoints(corner_points(PANEL_BOSS_X, PANEL_BOSS_Y))
              .circle(PANEL_BOSS_D / 2).extrude(PANEL_BOSS_H)
              .faces(">Z").workplane()
              .pushPoints(corner_points(PANEL_BOSS_X, PANEL_BOSS_Y)).hole(2.5, 6.0))
    base = base.union(cols).union(bosses)
    for _, x, d in GLANDS:
        hole = (cq.Workplane("XZ", origin=(0, -BOX_W / 2 + 10, 0))
                .center(x, GLAND_Z).circle(d / 2).extrude(20))
        base = base.cut(hole)
    return base


def make_lid():
    body = (cq.Workplane("XY").workplane(offset=BASE_H)
            .rect(BOX_L, BOX_W).extrude(LID_H).edges("|Z").fillet(CORNER_R))
    cavity = (cq.Workplane("XY").workplane(offset=BASE_H)
              .rect(IN_L, IN_W).extrude(LID_H - LID_T))
    lid = body.cut(cavity)
    cols = (cq.Workplane("XY").workplane(offset=BASE_H)
            .pushPoints(corner_points(COVER_SCREW_X, COVER_SCREW_Y))
            .circle(COVER_COL_D / 2).extrude(LID_H))
    screw_holes = (cq.Workplane("XY").workplane(offset=BASE_H)
                   .pushPoints(corner_points(COVER_SCREW_X, COVER_SCREW_Y))
                   .circle(2.25).extrude(LID_H))
    cutout = (cq.Workplane("XY").workplane(offset=BASE_H)
              .center(*BTN_POS).circle(BTN_CUTOUT_D / 2).extrude(LID_H))
    return lid.union(cols).cut(screw_holes).cut(cutout)


def make_panel():
    panel = (cq.Workplane("XY").workplane(offset=PANEL_Z)
             .rect(PANEL_L, PANEL_W).extrude(PANEL_T))
    notches = (cq.Workplane("XY").workplane(offset=PANEL_Z)
               .pushPoints(corner_points(PANEL_L, PANEL_W))
               .circle(PANEL_NOTCH_R).extrude(PANEL_T))
    holes = (cq.Workplane("XY").workplane(offset=PANEL_Z)
             .pushPoints(corner_points(PANEL_BOSS_X, PANEL_BOSS_Y))
             .circle(PANEL_HOLE_D / 2).extrude(PANEL_T)
             .pushPoints(corner_points(PCB_HOLE_X, PCB_HOLE_Y, 0, PCB_Y))
             .circle(3.2 / 2).extrude(PANEL_T))
    return panel.cut(notches).cut(holes)


def make_spacers():
    return (cq.Workplane("XY").workplane(offset=PANEL_Z + PANEL_T)
            .pushPoints(corner_points(PCB_HOLE_X, PCB_HOLE_Y, 0, PCB_Y))
            .polygon(6, SPACER_AF / 0.8660254).extrude(SPACER_H)
            .faces(">Z").workplane()
            .pushPoints(corner_points(PCB_HOLE_X, PCB_HOLE_Y, 0, PCB_Y))
            .hole(2.5))


def make_button():
    """Pushbutton seated on the lid, in assembly coordinates."""
    top = BASE_H + LID_H
    x, y = BTN_POS
    bezel = (cq.Workplane("XY").workplane(offset=top).center(x, y)
             .circle(BTN_BEZEL_D / 2).extrude(BTN_BEZEL_H)
             .faces(">Z").edges().fillet(0.5))
    actuator = (cq.Workplane("XY").workplane(offset=top).center(x, y)
                .circle(BTN_ACT_D / 2).extrude(BTN_BEZEL_H + 0.1))
    body_len = BTN_DEPTH - 4.0   # last 4 mm: quick-connect tabs
    body = (cq.Workplane("XY").workplane(offset=top - body_len).center(x, y)
            .circle(BTN_THREAD_D / 2).extrude(body_len))
    nut = (cq.Workplane("XY").workplane(offset=top - LID_T - BTN_NUT_T).center(x, y)
           .polygon(6, BTN_NUT_AC).extrude(BTN_NUT_T).faces("|Z").edges().chamfer(0.4))
    tabs = (cq.Workplane("XY").workplane(offset=top - BTN_DEPTH)
            .pushPoints([(x, y - 4.25), (x, y + 4.25)])   # 8.5 mm apart
            .rect(2.8, 0.5).extrude(4.0))
    return bezel.union(body).union(nut).union(tabs), actuator


def load_shield(path):
    shield = cq.importers.importStep(path)
    cx, cy = SHIELD_STEP_CENTRE
    return (shield.translate((-cx, -cy, 0)).rotate((0, 0, 0), (0, 0, 1), 180)
            .translate((0, PCB_Y, PCB_Z)))


def check_fit(shield):
    """Prints the clearances and returns False when one is negative."""
    ok = True
    bb = shield.val().BoundingBox() if shield is not None else None
    lines = [
        f"inner panel at z={PANEL_Z:.2f}, PCB bottom at z={PCB_Z:.2f}, "
        f"lid inner face at z={LID_INNER_Z:.2f}",
        f"PCB in Y: {PCB_Y - PCB_W / 2:.1f} .. {PCB_Y + PCB_W / 2:.1f} "
        f"(cavity +-{IN_W / 2:.2f}, panel +-{PANEL_W / 2:.2f})",
        f"free space for the wires between PCB edge and bottom wall: "
        f"{PCB_Y - PCB_W / 2 + IN_W / 2:.1f} mm",
    ]
    if PCB_W / 2 + abs(PCB_Y) > PANEL_W / 2:
        lines.append("ERROR: shield goes past the inner panel")
        ok = False
    btn_bottom = BASE_H + LID_H - BTN_DEPTH
    if bb is not None:
        lines.append(f"shield bounding box z: {bb.zmin:.2f} .. {bb.zmax:.2f}")
        lines.append(f"shield bottom leads over the panel: {bb.zmin - PANEL_Z - PANEL_T:.2f} mm")
        lines.append(f"free height above the shield: {LID_INNER_Z - bb.zmax:.2f} mm")
        lines.append(f"pushbutton bottom z={btn_bottom:.2f}, "
                     f"{btn_bottom - bb.zmax:.2f} mm above the tallest shield part")
        if bb.zmin < PANEL_Z + PANEL_T or btn_bottom < bb.zmax:
            lines.append("ERROR: interference")
            ok = False
    if LID_T > BTN_PANEL_MAX:
        lines.append("ERROR: lid thicker than the pushbutton panel range")
        ok = False
    print("\n".join(lines))
    return ok


def render(assy, path, view, up):
    """Off-screen PNG render with vtk (what CadQuery uses for its viewer)."""
    import vtk
    from cadquery.occ_impl.assembly import toVTK

    renderer = toVTK(assy, tolerance=0.05, angularTolerance=0.1)
    renderer.SetBackground(1, 1, 1)
    cam = renderer.GetActiveCamera()
    cam.SetFocalPoint(0, 0, 45)
    cam.SetPosition(*view)
    cam.SetViewUp(*up)
    renderer.ResetCamera()
    cam.Zoom(1.3)
    win = vtk.vtkRenderWindow()
    win.SetOffScreenRendering(1)
    win.AddRenderer(renderer)
    win.SetSize(1400, 1000)
    win.Render()
    grab = vtk.vtkWindowToImageFilter()
    grab.SetInput(win)
    grab.Update()
    writer = vtk.vtkPNGWriter()
    writer.SetFileName(path)
    writer.SetInputConnection(grab.GetOutputPort())
    writer.Write()


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--shield-step", default=DEFAULT_SHIELD_STEP)
    ap.add_argument("--out-dir", default=DEFAULT_OUT_DIR)
    ap.add_argument("--no-render", action="store_true")
    ap.add_argument("--with-shield-step", action="store_true",
                    help="also write the enclosure STEP with the shield inside (~60 MB)")
    args = ap.parse_args()

    shield = load_shield(args.shield_step) if os.path.exists(args.shield_step) else None
    if shield is None:
        print(f"warning: {args.shield_step} not found, shield left out", file=sys.stderr)
    ok = check_fit(shield)

    grey = cq.Color(0.80, 0.80, 0.78)
    btn, actuator = make_button()
    parts = {
        "base_1554V2GY": (make_base(), grey),
        "lid_1554V2GY": (make_lid(), cq.Color(0.80, 0.80, 0.78, 0.45)),
        "panel_1554VPL": (make_panel(), cq.Color(0.70, 0.72, 0.74)),
        "spacers_M3x10": (make_spacers(), cq.Color(0.85, 0.75, 0.40)),
        "button_GQ16F-10-J-S": (btn, cq.Color(0.75, 0.75, 0.77)),
        "button_actuator": (actuator, cq.Color(0.60, 0.60, 0.62)),
    }
    os.makedirs(args.out_dir, exist_ok=True)
    assy = cq.Assembly(name="hhg-enclosure")
    for name, (shape, colour) in parts.items():
        assy.add(shape, name=name, color=colour)
        cq.exporters.export(shape, os.path.join(args.out_dir, f"{name}.step"))
    step = os.path.join(args.out_dir, "hhg-enclosure.step")
    assy.export(step)
    print(f"written {step}")
    if shield is not None:
        # The shield STEP is ~20 MB and the merged file about three times that: it is
        # used for the renders and written only on request.
        assy.add(shield, name="hhg-shield", color=cq.Color(0.10, 0.45, 0.20))
        if args.with_shield_step:
            step = os.path.join(args.out_dir, "hhg-enclosure-with-shield.step")
            assy.export(step)
            print(f"written {step}")

    if not args.no_render:
        views = {
            "iso": ((420, -520, 420), (0, 0, 1)),
            "top": ((0, 0, 900), (0, 1, 0)),        # the lid, as seen on the wall
            "bottom": ((0, -900, 45), (0, 0, 1)),   # the gland wall
        }
        for name, (view, up) in views.items():
            path = os.path.join(args.out_dir, f"hhg-enclosure-{name}.png")
            render(assy, path, view, up)
            print(f"written {path}")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
