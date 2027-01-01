#!/usr/bin/env python3
# Hi Happy Garden
# Copyright (C) 2023/2027 Antonio Salsi <passy.linux@zresa.it>
#
# This program is free software; you can redistribute it and/or modify
# it under the terms of the GNU General Public License as published by
# the Free Software Foundation; either version 2 of the License, or
# any later version.
"""Generates simplified STEP models for the shield parts that have none in the KiCad library.

The KiCad 9 library references Fuse_1812_4532Metric.step, Fuse_2920_7451Metric.step and
L_Bourns_SRP1245A.step, but none of them exists in kicad-packages3D. This writes block models (coloured boxes: body and
terminals) into ../3dmodels/, sized from the footprint fabrication outline. They are good
enough for the 3D view, the STEP export and the enclosure fit, not for the part's exact shape.
The heights are maximum values to be checked against the datasheet of the part actually used.

Usage: gen_3dmodels.py
"""

import os

HERE = os.path.dirname(os.path.abspath(__file__))
OUT_DIR = os.path.normpath(os.path.join(HERE, "..", "3dmodels"))

TIN = (0.82, 0.82, 0.80)
DARK = (0.20, 0.20, 0.22)
PTC = (0.62, 0.68, 0.30)

# name: list of (xmin, ymin, zmin, xmax, ymax, zmax, colour) in mm, footprint coordinates
# (origin at the footprint centre, z up from the board surface).
MODELS = {
    # 1812 PTC: fab outline 4.5 x 3.2 mm, height 1.0 mm (varies by part, check the datasheet)
    "Fuse_1812_4532Metric": [
        (-1.75, -1.6, 0.0, 1.75, 1.6, 1.0, PTC),
        (-2.25, -1.6, 0.0, -1.75, 1.6, 1.0, TIN),
        (1.75, -1.6, 0.0, 2.25, 1.6, 1.0, TIN),
    ],
    # 2920 PTC: body 7.4 x 5.1 mm, height 1.5 mm (varies by part, check the datasheet)
    "Fuse_2920_7451Metric": [
        (-3.0, -2.55, 0.0, 3.0, 2.55, 1.5, PTC),
        (-3.7, -2.55, 0.0, -3.0, 2.55, 1.5, TIN),
        (3.0, -2.55, 0.0, 3.7, 2.55, 1.5, TIN),
    ],
    # Bourns SRP1265A: 13.5 x 12.5 mm over the terminals, height 6.2 +/- 0.3 mm
    "L_Bourns_SRP1265A": [
        (-6.4, -6.25, 0.0, 6.4, 6.25, 6.5, DARK),
        (-6.75, -2.35, 0.0, -6.4, 2.35, 2.75, TIN),
        (6.4, -2.35, 0.0, 6.75, 2.35, 2.75, TIN),
    ],
}

# Box faces as vertex indices (bit 0 = x, bit 1 = y, bit 2 = z), counter-clockwise seen
# from outside, with their outward normal.
FACES = [
    ((0, 2, 3, 1), (0, 0, -1)),
    ((4, 5, 7, 6), (0, 0, 1)),
    ((0, 1, 5, 4), (0, -1, 0)),
    ((2, 6, 7, 3), (0, 1, 0)),
    ((0, 4, 6, 2), (-1, 0, 0)),
    ((1, 3, 7, 5), (1, 0, 0)),
]


class Step:
    def __init__(self):
        self.lines = []

    def add(self, text):
        self.lines.append(text)
        return "#%d" % len(self.lines)


def f(v):
    return "%.6f" % v


def triple(v):
    return "(%s,%s,%s)" % tuple(f(c) for c in v)


def add_box(s, box):
    x0, y0, z0, x1, y1, z1 = box
    pts = [(x1 if i & 1 else x0, y1 if i & 2 else y0, z1 if i & 4 else z0) for i in range(8)]
    verts = [s.add("VERTEX_POINT('',%s)" % s.add("CARTESIAN_POINT('',%s)" % triple(p))) for p in pts]
    edges = {}

    def edge(a, b):
        key = (min(a, b), max(a, b))
        if key not in edges:
            pa, pb = pts[key[0]], pts[key[1]]
            d = tuple(pb[k] - pa[k] for k in range(3))
            length = max(abs(c) for c in d)
            direction = s.add("DIRECTION('',%s)" % triple(tuple(c / length for c in d)))
            line = s.add("LINE('',%s,%s)" % (
                s.add("CARTESIAN_POINT('',%s)" % triple(pa)),
                s.add("VECTOR('',%s,1.)" % direction)))
            edges[key] = s.add("EDGE_CURVE('',%s,%s,%s,.T.)" % (verts[key[0]], verts[key[1]], line))
        return s.add("ORIENTED_EDGE('',*,*,%s,%s)" % (edges[key], ".T." if a < b else ".F."))

    faces = []
    for idx, normal in FACES:
        loop = s.add("EDGE_LOOP('',(%s))" % ",".join(edge(idx[k], idx[(k + 1) % 4]) for k in range(4)))
        bound = s.add("FACE_OUTER_BOUND('',%s,.T.)" % loop)
        ref = (1, 0, 0) if normal[0] == 0 else (0, 1, 0)
        axis = s.add("AXIS2_PLACEMENT_3D('',%s,%s,%s)" % (
            s.add("CARTESIAN_POINT('',%s)" % triple(pts[idx[0]])),
            s.add("DIRECTION('',%s)" % triple(normal)),
            s.add("DIRECTION('',%s)" % triple(ref))))
        plane = s.add("PLANE('',%s)" % axis)
        faces.append(s.add("ADVANCED_FACE('',(%s),%s,.T.)" % (bound, plane)))
    shell = s.add("CLOSED_SHELL('',(%s))" % ",".join(faces))
    return s.add("MANIFOLD_SOLID_BREP('',%s)" % shell)


def write_model(name, boxes):
    s = Step()
    mm_unit = s.add("(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.))")
    rad_unit = s.add("(NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.))")
    sr_unit = s.add("(NAMED_UNIT(*) SI_UNIT($,.STERADIAN.) SOLID_ANGLE_UNIT())")
    unc = s.add("UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-07),%s,'distance_accuracy_value','')"
                % mm_unit)
    ctx = s.add(
        "(GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((%s)) "
        "GLOBAL_UNIT_ASSIGNED_CONTEXT((%s,%s,%s)) REPRESENTATION_CONTEXT('',''))"
        % (unc, mm_unit, rad_unit, sr_unit))

    app = s.add("APPLICATION_CONTEXT('core data for automotive mechanical design processes')")
    s.add("APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,%s)" % app)
    pctx = s.add("PRODUCT_CONTEXT('',%s,'mechanical')" % app)
    product = s.add("PRODUCT('%s','%s','',(%s))" % (name, name, pctx))
    s.add("PRODUCT_RELATED_PRODUCT_CATEGORY('part',$,(%s))" % product)
    pdf = s.add("PRODUCT_DEFINITION_FORMATION('','',%s)" % product)
    pdctx = s.add("PRODUCT_DEFINITION_CONTEXT('part definition',%s,'design')" % app)
    pd = s.add("PRODUCT_DEFINITION('design','',%s,%s)" % (pdf, pdctx))
    pds = s.add("PRODUCT_DEFINITION_SHAPE('','',%s)" % pd)

    origin = s.add("AXIS2_PLACEMENT_3D('',%s,%s,%s)" % (
        s.add("CARTESIAN_POINT('',(0.,0.,0.))"),
        s.add("DIRECTION('',(0.,0.,1.))"),
        s.add("DIRECTION('',(1.,0.,0.))")))
    solids = [(add_box(s, b[:6]), b[6]) for b in boxes]
    shape_rep = s.add("SHAPE_REPRESENTATION('',(%s),%s)" % (origin, ctx))
    brep_rep = s.add("ADVANCED_BREP_SHAPE_REPRESENTATION('',(%s,%s),%s)"
                     % (",".join(sol for sol, _ in solids), origin, ctx))
    s.add("SHAPE_DEFINITION_REPRESENTATION(%s,%s)" % (pds, shape_rep))
    s.add("SHAPE_REPRESENTATION_RELATIONSHIP('','',%s,%s)" % (shape_rep, brep_rep))

    styled = []
    for sol, (r, g, b) in solids:
        colour = s.add("COLOUR_RGB('',%s,%s,%s)" % (f(r), f(g), f(b)))
        fill = s.add("FILL_AREA_STYLE('',(%s))" % s.add("FILL_AREA_STYLE_COLOUR('',%s)" % colour))
        side = s.add("SURFACE_SIDE_STYLE('',(%s))" % s.add("SURFACE_STYLE_FILL_AREA(%s)" % fill))
        psa = s.add("PRESENTATION_STYLE_ASSIGNMENT((%s))" % s.add("SURFACE_STYLE_USAGE(.BOTH.,%s)" % side))
        styled.append(s.add("STYLED_ITEM('color',(%s),%s)" % (psa, sol)))
    s.add("MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION('',(%s),%s)" % (",".join(styled), ctx))

    header = (
        "ISO-10303-21;\nHEADER;\n"
        "FILE_DESCRIPTION(('Hi Happy Garden simplified model'),'2;1');\n"
        "FILE_NAME('%s.step','',(''),(''),'gen_3dmodels.py','','');\n"
        "FILE_SCHEMA(('AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }'));\nENDSEC;\nDATA;\n" % name)
    body = "".join("#%d=%s;\n" % (i + 1, line) for i, line in enumerate(s.lines))
    path = os.path.join(OUT_DIR, name + ".step")
    with open(path, "w") as out:
        out.write(header + body + "ENDSEC;\nEND-ISO-10303-21;\n")
    print("written", path)


def main():
    os.makedirs(OUT_DIR, exist_ok=True)
    for name, boxes in MODELS.items():
        write_model(name, boxes)


if __name__ == "__main__":
    main()
