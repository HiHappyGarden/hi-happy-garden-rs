#!/usr/bin/env python3
# Hi Happy Garden
# Copyright (C) 2023/2027 Antonio Salsi <passy.linux@zresa.it>
#
# This program is free software; you can redistribute it and/or modify
# it under the terms of the GNU General Public License as published by
# the Free Software Foundation; either version 2 of the License, or
# any later version.
"""Generates the 3D model of the controller enclosure, built from low-cost standard parts.

Parts:
  - Gewiss GW44208 (series 44 CE): wall-mounted junction box with smooth walls and a low
    screwed lid, 240 x 190 x 90 mm inside, 254 x 200 x 98 mm outside, IP56, IK08.
  - Gewiss GW44616: 1.5 mm galvanised steel back plate for the 240x190 boxes, 230 x 170 mm,
    fixed on the bosses of the box with the self-tapping screws supplied with it.
  - Four M3 x 10 mm female/female hex spacers holding the shield (holes 142 x 102 mm)
    on the back plate. The shield needs no change.
  - ONPOW GQ16F-10/J/S: 16 mm stainless steel momentary pushbutton (1NO, IP65, IK08,
    M16x1, cutout 16 mm, panel up to 6 mm) in the lid: front-panel Btn (GP18).
  - 1.3" SH1106 OLED module (128 x 64, I2C) screwed behind a window in the lid with four
    M2.5 x 10 countersunk screws, 3 mm spacers and nuts. A 2 mm clear polycarbonate pane
    bonded on the outside seals both the window and the screw heads.
  - Bourns PEC11R-4220F-S0012 encoder with switch (M7x0.75 bushing, 24 detents, 12 pulses:
    two edges per detent, as the firmware counts them) and a 20 mm knob. It is only IP40.
  - 5 mm RGB LED (common cathode, 4 leads) pushed into the lid from the inside until its
    flange stops it, then sealed and held with silicone.
  - Cable gland holes in the bottom wall: M20 for the valve cable, M16 for 24 VAC.

The smaller GW44207 (190 x 140 x 70) does not work: the corner reliefs of its back plate
fall on the shield holes and only 0.9 mm is left between the PCB and the lid screw columns.

The box is a simplified model (no draft, ribs, gasket groove or lid hinges) with the
dimensions measured on the STEP file Gewiss publishes on the GW44208 product page
(gw44_lc_240-190-90.stp). That file is not in the repository: pass it with --box-step to
run the interference check and the renders on the real geometry. The exported STEP files
always hold the simplified box.

Axes: X along the 240 mm side, Y along the 190 mm side, Z up from the outside of the floor
(the lid is on top; the feet under the floor go down to -2). Mounted on a wall, -Y points
down: the glands face the ground and the shield is turned 180 degrees so that its
terminals face the glands.

Usage: gen_enclosure.py [--box-step PATH] [--shield-step PATH] [--out-dir DIR]
                        [--no-render] [--with-shield-step]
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

# --- Gewiss GW44208 (measured on the official STEP, mid-height values where there is draft) ---
BOX_L, BOX_W = 250.0, 196.0           # base outside
BOX_R = 12.7                          # outside vertical corner radius
BASE_H = 70.0                         # top rim of the base
FLOOR_T = 2.4
IN_L, IN_W = 244.4, 190.4             # base inside
COL_X, COL_Y = 102.9, 75.9            # inner faces of the lid screw columns
COL_R = 9.4
SCREW_X, SCREW_Y = 224.6, 170.6       # lid screws
FOOT_H = 2.0
FOOT_D = 6.9
BOSS_POS = [(sx * x, sy * y) for x, y in ((30.0, 78.5), (50.0, 78.5), (108.5, 27.5))
            for sx in (-1, 1) for sy in (-1, 1)]   # back plate screw bosses
BOSS_TOP = 13.2
BOSS_D = 6.0
BOSS_PILOT_D = 2.6
WALL_X, WALL_Y = 194.0, 140.0         # wall fixing points (datasheet)
WALL_POST_D, WALL_POST_TOP = 18.8, 8.9
LID_TOP = 96.0
LID_T = 2.5
LID_SKIRT_L, LID_SKIRT_W = 254.2, 200.2
LID_SKIRT_Z0, LID_SKIRT_Z1 = 68.0, 75.0
LID_L, LID_W = 244.2, 190.0           # lid outside above the skirt
LID_IN_L, LID_IN_W = 239.2, 185.0
LID_COL_X, LID_COL_Y = 100.3, 73.3

# --- Gewiss GW44616 back plate (datasheet) --------------------------------------------
# It comes with its fixing holes, but the datasheet does not dimension them: not modelled.
PLATE_L, PLATE_W, PLATE_T = 230.0, 170.0, 1.5
PLATE_NOTCH = 28.0                    # corner reliefs around the lid screw columns
PLATE_NOTCH_R = 10.0                  # ASSUMED, read on the datasheet picture

# --- Shield ---------------------------------------------------------------------------
PCB_L, PCB_W, PCB_T = 150.0, 110.0, 1.6
PCB_HOLE_X, PCB_HOLE_Y = 142.0, 102.0
SHIELD_STEP_CENTRE = (125.0, -105.0)   # board centre in the KiCad STEP coordinates
PCB_Y = 15.0                # board centre in Y: 55 mm free below for the wires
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
BTN_POS = (70.0, 15.0)      # on the lid, in a row with the display and the encoder

# --- OLED module, 1.3" SH1106, 4-pin I2C ----------------------------------------------
# Modules from different makers differ: MEASURE the real one before drilling the lid.
LCD_POS = (-45.0, 15.0)               # module centre on the lid
LCD_PCB_L, LCD_PCB_W, LCD_PCB_T = 35.5, 33.7, 1.6   # T ASSUMED
LCD_HOLE_X, LCD_HOLE_Y = 30.4, 28.5   # ASSUMED, no maker drawing found
LCD_GLASS_L, LCD_GLASS_W = 34.5, 23.0
LCD_GLASS_T = 1.5                     # ASSUMED
LCD_WIN_L, LCD_WIN_W = 32.0, 20.0     # active area 29.42 x 14.7, plus room for its offset
LCD_SPACER_H, LCD_SPACER_D = 3.0, 4.5
LCD_SCREW_D, LCD_SCREW_L = 2.5, 10.0  # M2.5 countersunk, length with the head
LCD_SCREW_HOLE_D, LCD_SCREW_HEAD_D = 2.8, 5.0
LCD_NUT_AF, LCD_NUT_T = 5.0, 2.0
PANE_L, PANE_W, PANE_T = 50.0, 48.0, 2.0

# --- Encoder, Bourns PEC11R-4220F-S0012 (datasheet REV. 04/26) ------------------------
ENC_POS = (15.0, 15.0)
ENC_CUTOUT_D = 7.3                    # M7 bushing
ENC_BODY_X, ENC_BODY_Y, ENC_BODY_T = 12.5, 13.4, 6.5
ENC_PIN_T = 3.7                       # terminals behind the body
ENC_BUSH_D, ENC_BUSH_L = 7.0, 7.0
ENC_SHAFT_D, ENC_SHAFT_L = 6.0, 20.0  # from the mounting surface
ENC_NUT_AF, ENC_NUT_T = 10.0, 2.0
ENC_WASHER_D, ENC_WASHER_T = 12.0, 0.5
KNOB_D, KNOB_H = 20.0, 14.0           # ASSUMED, any knob for a 6 mm flatted shaft

# --- RGB LED, 5 mm round (T-1 3/4), common cathode ------------------------------------
# Usual dimensions of the package, no specific part chosen.
LED_POS = (42.5, 15.0)                # halfway between encoder and pushbutton
LED_CUTOUT_D = 5.2
LED_D, LED_H = 5.0, 8.6               # height with the flange
LED_FLANGE_D, LED_FLANGE_T = 5.8, 1.0
LED_LEAD_L = 8.0                      # ASSUMED, leads cut and wired

# --- Cable glands (holes only; check against the gland datasheet) ---------------------
GLANDS = [
    # (name, x, hole diameter); centre height GLAND_Z on the -Y wall
    ("M20 valves", -47.0, 20.5),   # in front of J2 (valve terminals)
    ("M16 24VAC", 59.0, 16.5),     # in front of J1 (24 VAC terminals)
]
GLAND_Z = 40.0

PLATE_Z = BOSS_TOP
PCB_Z = PLATE_Z + PLATE_T + SPACER_H
LID_INNER_Z = LID_TOP - LID_T


def corner_points(dx, dy, cx=0.0, cy=0.0):
    return [(cx + sx * dx / 2, cy + sy * dy / 2) for sx in (-1, 1) for sy in (-1, 1)]


def notched_prism(length, width, notch_x, notch_y, radius, z, height):
    """Rectangle with a relief in each corner, rounded on its inner edge.

    notch_x and notch_y are the distances of the relief faces from the centre.
    """
    nx, ny = length / 2 - notch_x, width / 2 - notch_y
    body = cq.Workplane("XY").workplane(offset=z).rect(length, width).extrude(height)
    # Each relief is drawn larger than needed towards the outside, so only the inner
    # edge ends up rounded.
    big = 2 * radius + 1
    for sx in (-1, 1):
        for sy in (-1, 1):
            relief = (cq.Workplane("XY").workplane(offset=z)
                      .center(sx * (notch_x + (nx + big) / 2), sy * (notch_y + (ny + big) / 2))
                      .rect(nx + big, ny + big).extrude(height).edges("|Z").fillet(radius))
            body = body.cut(relief)
    return body


def drill_base(base):
    """Cable gland holes in the -Y wall."""
    for _, x, d in GLANDS:
        hole = (cq.Workplane("XZ", origin=(0, -BOX_W / 2 + 10, 0))
                .center(x, GLAND_Z).circle(d / 2).extrude(20))
        base = base.cut(hole)
    return base


def cylinders(points, diameter, z, height):
    return (cq.Workplane("XY").workplane(offset=z).pushPoints(points)
            .circle(diameter / 2).extrude(height))


def lcd_holes():
    return corner_points(LCD_HOLE_X, LCD_HOLE_Y, *LCD_POS)


def lcd_screw_heads(diameter):
    """90 degree countersunk heads, flush with the outside of the lid."""
    depth = (diameter - LCD_SCREW_D) / 2
    head = cq.Solid.makeCone(LCD_SCREW_D / 2, diameter / 2, depth)
    return (cq.Workplane("XY").workplane(offset=LID_TOP - depth).pushPoints(lcd_holes())
            .eachpoint(lambda loc: head.located(loc), combine=True))


def drill_lid(lid):
    """Cutouts for pushbutton, encoder and LED, display window and its countersunk holes."""
    z, height = LID_INNER_Z - 5, LID_T + 10
    window = (cq.Workplane("XY").workplane(offset=z).center(*LCD_POS)
              .rect(LCD_WIN_L, LCD_WIN_W).extrude(height).edges("|Z").fillet(1.5))
    return (lid.cut(cylinders([BTN_POS], BTN_CUTOUT_D, z, height))
            .cut(cylinders([ENC_POS], ENC_CUTOUT_D, z, height))
            .cut(cylinders([LED_POS], LED_CUTOUT_D, z, height))
            .cut(window)
            .cut(cylinders(lcd_holes(), LCD_SCREW_HOLE_D, z, height))
            .cut(lcd_screw_heads(LCD_SCREW_HEAD_D)))


def make_lcd():
    """Display parts in assembly coordinates: (module PCB, glass, fasteners, pane)."""
    x, y = LCD_POS
    pcb_top = LID_INNER_Z - LCD_SPACER_H
    pcb = (cq.Workplane("XY").workplane(offset=pcb_top - LCD_PCB_T).center(x, y)
           .rect(LCD_PCB_L, LCD_PCB_W).extrude(LCD_PCB_T)
           .cut(cylinders(lcd_holes(), 3.0, pcb_top - LCD_PCB_T, LCD_PCB_T)))
    glass = (cq.Workplane("XY").workplane(offset=pcb_top).center(x, y)
             .rect(LCD_GLASS_L, LCD_GLASS_W).extrude(LCD_GLASS_T))
    spacers = cylinders(lcd_holes(), LCD_SPACER_D, pcb_top, LCD_SPACER_H)
    nuts = (cq.Workplane("XY").workplane(offset=pcb_top - LCD_PCB_T - LCD_NUT_T)
            .pushPoints(lcd_holes()).polygon(6, LCD_NUT_AF / 0.8660254).extrude(LCD_NUT_T))
    screws = cylinders(lcd_holes(), LCD_SCREW_D, LID_TOP - LCD_SCREW_L, LCD_SCREW_L - 1.0)
    fasteners = (spacers.union(nuts).union(screws)
                 .union(lcd_screw_heads(LCD_SCREW_HEAD_D - 0.3)))
    pane = (cq.Workplane("XY").workplane(offset=LID_TOP).center(x, y)
            .rect(PANE_L, PANE_W).extrude(PANE_T).edges("|Z").fillet(3.0))
    return pcb, glass, fasteners, pane


def make_encoder():
    """Encoder with washer and nut, and its knob, in assembly coordinates."""
    z = LID_INNER_Z           # the mounting surface rests on the inside of the lid
    enc = (cq.Workplane("XY").workplane(offset=z - ENC_BODY_T).center(*ENC_POS)
           .rect(ENC_BODY_X, ENC_BODY_Y).extrude(ENC_BODY_T))
    nut = (cq.Workplane("XY").workplane(offset=LID_TOP + ENC_WASHER_T).center(*ENC_POS)
           .polygon(6, ENC_NUT_AF / 0.8660254).extrude(ENC_NUT_T))
    enc = (enc.union(cylinders([ENC_POS], ENC_BUSH_D, z, ENC_BUSH_L))
           .union(cylinders([ENC_POS], ENC_SHAFT_D, z, ENC_SHAFT_L))
           .union(cylinders([ENC_POS], ENC_WASHER_D, LID_TOP, ENC_WASHER_T)).union(nut))
    pins = (cq.Workplane("XY").workplane(offset=z - ENC_BODY_T - ENC_PIN_T)
            .pushPoints([(ENC_POS[0] + dx, ENC_POS[1] - 7.5) for dx in (-2.5, 0, 2.5)]
                        + [(ENC_POS[0] + dx, ENC_POS[1] + 7.0) for dx in (-2.5, 2.5)])
            .rect(0.8, 0.5).extrude(ENC_PIN_T + 2))
    knob_z = z + ENC_SHAFT_L - KNOB_H + 1
    knob = (cylinders([ENC_POS], KNOB_D, knob_z, KNOB_H).faces(">Z").edges().fillet(1.0)
            .cut(cylinders([ENC_POS], ENC_SHAFT_D, knob_z, KNOB_H - 1)))
    return enc.union(pins), knob


def make_led():
    """LED with its flange against the inside of the lid, in assembly coordinates."""
    z = LID_INNER_Z - LED_FLANGE_T
    body = cylinders([LED_POS], LED_D, z, LED_H).faces(">Z").edges().fillet(LED_D / 2 - 0.05)
    leads = (cq.Workplane("XY").workplane(offset=z - LED_LEAD_L)
             .pushPoints([(LED_POS[0] + dx, LED_POS[1]) for dx in (-1.9, -0.64, 0.64, 1.9)])
             .rect(0.5, 0.5).extrude(LED_LEAD_L))
    return body.union(cylinders([LED_POS], LED_FLANGE_D, z, LED_FLANGE_T)).union(leads)


def make_base():
    body = (cq.Workplane("XY").rect(BOX_L, BOX_W).extrude(BASE_H)
            .edges("|Z").fillet(BOX_R))
    base = body.cut(notched_prism(IN_L, IN_W, COL_X, COL_Y, COL_R, FLOOR_T, BASE_H))
    base = base.cut(cq.Workplane("XY").workplane(offset=BASE_H - 20)
                    .pushPoints(corner_points(SCREW_X, SCREW_Y)).circle(2.0).extrude(20))
    posts = (cq.Workplane("XY").pushPoints(corner_points(WALL_X, WALL_Y))
             .circle(WALL_POST_D / 2).circle(WALL_POST_D / 2 - 1.5).extrude(WALL_POST_TOP))
    bosses = (cq.Workplane("XY").pushPoints(BOSS_POS).circle(BOSS_D / 2).extrude(BOSS_TOP))
    pilots = (cq.Workplane("XY").workplane(offset=FLOOR_T).pushPoints(BOSS_POS)
              .circle(BOSS_PILOT_D / 2).extrude(BOSS_TOP))
    feet = (cq.Workplane("XY").workplane(offset=-FOOT_H)
            .pushPoints([(x, y) for x in (-30.0, 30.0) for y in (-89.0, 89.0)]
                        + [(x, y) for x in (-116.0, 116.0) for y in (-27.5, 27.5)])
            .circle(FOOT_D / 2).extrude(FOOT_H))
    return drill_base(base.union(posts).union(bosses).cut(pilots).union(feet))


def make_lid():
    skirt = (cq.Workplane("XY").workplane(offset=LID_SKIRT_Z0)
             .rect(LID_SKIRT_L, LID_SKIRT_W).extrude(LID_SKIRT_Z1 - LID_SKIRT_Z0)
             .edges("|Z").fillet(BOX_R + 2)
             .cut(cq.Workplane("XY").workplane(offset=LID_SKIRT_Z0)
                  .rect(BOX_L + 0.4, BOX_W + 0.4).extrude(BASE_H - LID_SKIRT_Z0)
                  .edges("|Z").fillet(BOX_R)))
    top = (cq.Workplane("XY").workplane(offset=BASE_H).rect(LID_L, LID_W)
           .extrude(LID_TOP - BASE_H).edges("|Z").fillet(BOX_R).faces(">Z").edges().fillet(1.0))
    lid = skirt.union(top).cut(
        notched_prism(LID_IN_L, LID_IN_W, LID_COL_X, LID_COL_Y, COL_R,
                      BASE_H, LID_INNER_Z - BASE_H))
    heads = (cq.Workplane("XY").workplane(offset=LID_TOP - 3)
             .pushPoints(corner_points(SCREW_X, SCREW_Y)).circle(5.0).circle(4.0).extrude(3))
    return drill_lid(lid.cut(heads))


def load_box(path):
    """Official Gewiss STEP in the coordinates of this model, holes drilled: (base, lid)."""
    # The long side of the Gewiss file is along Y and its origin is below the box.
    box = cq.importers.importStep(path).rotate((0, 0, 0), (0, 0, 1), 90)
    bottom = min(s.BoundingBox().zmin for s in box.solids().vals())
    solids = box.translate((0, 0, -bottom - FOOT_H)).solids().vals()
    solids.sort(key=lambda s: s.BoundingBox().zmin)
    bb = solids[0].BoundingBox()
    if (len(solids) != 2 or abs(bb.xlen - BOX_L) > 0.5 or abs(bb.ylen - BOX_W) > 0.5
            or abs(solids[1].BoundingBox().zmax - LID_TOP) > 0.1):
        sys.exit(f"error: {path} does not look like the Gewiss GW44208 STEP")
    return (drill_base(cq.Workplane(obj=solids[0])), drill_lid(cq.Workplane(obj=solids[1])))


def make_plate():
    plate = notched_prism(PLATE_L, PLATE_W, PLATE_L / 2 - PLATE_NOTCH,
                          PLATE_W / 2 - PLATE_NOTCH, PLATE_NOTCH_R, PLATE_Z, PLATE_T)
    return plate.cut(cq.Workplane("XY").workplane(offset=PLATE_Z)
                     .pushPoints(corner_points(PCB_HOLE_X, PCB_HOLE_Y, 0, PCB_Y))
                     .circle(3.2 / 2).extrude(PLATE_T))


def make_spacers():
    return (cq.Workplane("XY").workplane(offset=PLATE_Z + PLATE_T)
            .pushPoints(corner_points(PCB_HOLE_X, PCB_HOLE_Y, 0, PCB_Y))
            .polygon(6, SPACER_AF / 0.8660254).extrude(SPACER_H)
            .faces(">Z").workplane()
            .pushPoints(corner_points(PCB_HOLE_X, PCB_HOLE_Y, 0, PCB_Y))
            .hole(2.5))


def make_button():
    """Pushbutton seated on the lid, in assembly coordinates."""
    top = LID_TOP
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


def overlap(a, b):
    """Common volume of two shapes, in mm3."""
    return a.val().intersect(b.val()).Volume()


def check_fit(shield, base, lid, plate, spacers, lid_parts):
    """Prints the clearances and returns False when something interferes."""
    ok = True
    pcb_low, pcb_high = PCB_Y - PCB_W / 2, PCB_Y + PCB_W / 2
    print(f"back plate at z={PLATE_Z:.2f}, PCB bottom at z={PCB_Z:.2f}, "
          f"lid inner face at z={LID_INNER_Z:.2f}")
    print(f"PCB in Y: {pcb_low:.1f} .. {pcb_high:.1f} "
          f"(inside +-{IN_W / 2:.2f}, plate +-{PLATE_W / 2:.2f})")
    print(f"free space for the wires between PCB edge and bottom wall: "
          f"{pcb_low + IN_W / 2:.1f} mm")
    if max(abs(pcb_low), abs(pcb_high)) > PLATE_W / 2:
        print("ERROR: shield goes past the back plate")
        ok = False
    if LID_T > BTN_PANEL_MAX:
        print("ERROR: lid thicker than the pushbutton panel range")
        ok = False

    pairs = [("plate / base", plate, base), ("spacers / base", spacers, base)]
    names = list(lid_parts)
    pairs += [(f"{n} / lid", lid_parts[n], lid) for n in names]
    pairs += [(f"{a} / {b}", lid_parts[a], lid_parts[b])
              for i, a in enumerate(names) for b in names[i + 1:]]
    if shield is not None:
        bb = shield.val().BoundingBox()
        lowest = min(part.val().BoundingBox().zmin for part in lid_parts.values())
        print(f"shield bounding box z: {bb.zmin:.2f} .. {bb.zmax:.2f}")
        print(f"shield bottom leads over the plate: {bb.zmin - PLATE_Z - PLATE_T:.2f} mm")
        print(f"free height above the shield: {LID_INNER_Z - bb.zmax:.2f} mm")
        print(f"lowest part on the lid z={lowest:.2f}, "
              f"{lowest - bb.zmax:.2f} mm above the tallest shield part")
        if bb.zmin < PLATE_Z + PLATE_T or lowest < bb.zmax:
            print("ERROR: shield interferes with the plate or the lid parts")
            ok = False
        hull = (cq.Workplane("XY").box(bb.xlen, bb.ylen, bb.zlen)
                .translate(bb.center.toTuple()))
        pairs += [("shield envelope / base", hull, base), ("shield envelope / lid", hull, lid)]
    if (LCD_SPACER_H < LCD_GLASS_T or ENC_BUSH_L < LID_T + ENC_WASHER_T + ENC_NUT_T
            or LCD_SCREW_L < LID_T + LCD_SPACER_H + LCD_PCB_T + LCD_NUT_T):
        print("ERROR: display or encoder fasteners too short")
        ok = False
    for name, a, b in pairs:
        volume = overlap(a, b)
        # The bosses on the official STEP end a few hundredths above BOSS_TOP.
        bad = volume > 2.0
        print(f"{name}: common volume {volume:.2f} mm3{'  ERROR' if bad else ''}")
        ok = ok and not bad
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
    ap.add_argument("--box-step", help="official Gewiss STEP, for the check and the renders")
    ap.add_argument("--shield-step", default=DEFAULT_SHIELD_STEP)
    ap.add_argument("--out-dir", default=DEFAULT_OUT_DIR)
    ap.add_argument("--no-render", action="store_true")
    ap.add_argument("--with-shield-step", action="store_true",
                    help="also write the enclosure STEP with the shield inside (~60 MB)")
    args = ap.parse_args()

    shield = load_shield(args.shield_step) if os.path.exists(args.shield_step) else None
    if shield is None:
        print(f"warning: {args.shield_step} not found, shield left out", file=sys.stderr)
    base, lid, plate, spacers = make_base(), make_lid(), make_plate(), make_spacers()
    btn, actuator = make_button()
    lcd_pcb, lcd_glass, lcd_fasteners, pane = make_lcd()
    encoder, knob = make_encoder()
    led = make_led()
    real_base, real_lid = load_box(args.box_step) if args.box_step else (base, lid)
    print("box used for the check:", "official STEP" if args.box_step else "simplified model")
    ok = check_fit(shield, real_base, real_lid, plate, spacers,
                   {"pushbutton": btn, "display module": lcd_pcb, "display glass": lcd_glass,
                    "display screws": lcd_fasteners, "pane": pane, "encoder": encoder,
                    "knob": knob, "LED": led})

    grey, clear = cq.Color(0.80, 0.80, 0.78), cq.Color(0.80, 0.80, 0.78, 0.35)
    inner = {
        "plate_GW44616": (plate, cq.Color(0.70, 0.72, 0.74)),
        "spacers_M3x10": (spacers, cq.Color(0.85, 0.75, 0.40)),
        "button_GQ16F-10-J-S": (btn, cq.Color(0.75, 0.75, 0.77)),
        "button_actuator": (actuator, cq.Color(0.60, 0.60, 0.62)),
        "display_module": (lcd_pcb, cq.Color(0.10, 0.20, 0.55)),
        "display_glass": (lcd_glass, cq.Color(0.03, 0.03, 0.05)),
        "display_fasteners": (lcd_fasteners, cq.Color(0.75, 0.75, 0.77)),
        "display_pane": (pane, cq.Color(0.75, 0.88, 0.95, 0.30)),
        "encoder_PEC11R": (encoder, cq.Color(0.65, 0.65, 0.68)),
        "encoder_knob": (knob, cq.Color(0.12, 0.12, 0.13)),
        "led_rgb_5mm": (led, cq.Color(0.95, 0.95, 0.98)),
    }
    parts = {"base_GW44208": (base, grey), "lid_GW44208": (lid, clear), **inner}
    os.makedirs(args.out_dir, exist_ok=True)
    assy = cq.Assembly(name="hhg-enclosure")
    for name, (shape, colour) in parts.items():
        assy.add(shape, name=name, color=colour)
        cq.exporters.export(shape, os.path.join(args.out_dir, f"{name}.step"))
    step = os.path.join(args.out_dir, "hhg-enclosure.step")
    assy.export(step)
    print(f"written {step}")
    shield_colour = cq.Color(0.10, 0.45, 0.20)
    if shield is not None and args.with_shield_step:
        # The shield STEP is ~20 MB and the merged file about three times that.
        full = cq.Assembly(name="hhg-enclosure-with-shield")
        full.add(assy).add(shield, name="hhg-shield", color=shield_colour)
        step = os.path.join(args.out_dir, "hhg-enclosure-with-shield.step")
        full.export(step)
        print(f"written {step}")

    if not args.no_render:
        scene = cq.Assembly(name="render")
        scene.add(real_base, color=grey).add(real_lid, color=clear)
        for shape, colour in inner.values():
            scene.add(shape, color=colour)
        if shield is not None:
            scene.add(shield, color=shield_colour)
        views = {
            "iso": ((420, -520, 420), (0, 0, 1)),
            "top": ((0, 0, 900), (0, 1, 0)),        # the lid, as seen on the wall
            "bottom": ((0, -900, 45), (0, 0, 1)),   # the gland wall
        }
        for name, (view, up) in views.items():
            path = os.path.join(args.out_dir, f"hhg-enclosure-{name}.png")
            render(scene, path, view, up)
            print(f"written {path}")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
