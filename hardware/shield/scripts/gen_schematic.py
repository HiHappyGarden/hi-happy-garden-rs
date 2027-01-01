#!/usr/bin/env python3
# Hi Happy Garden
# Copyright (C) 2023/2027 Antonio Salsi <passy.linux@zresa.it>
#
# This program is free software; you can redistribute it and/or modify
# it under the terms of the GNU General Public License as published by
# the Free Software Foundation; either version 2 of the License, or
# any later version.
"""Generates the Hi Happy Garden shield schematic (KiCad 9): root + 4 A3 sub-sheets.

Every pin is connected through a short wire stub and a net label (or a power
symbol), so the netlist is defined entirely by the PARTS table below.
The design is described in documents/hardware_shield.md.

Usage: gen_schematic.py [--force]
Refuses to overwrite an existing schematic without --force, because the
schematic is meant to be edited by hand in KiCad after the first generation.
"""

import json
import math
import os
import re
import sys
import uuid as uuidlib

KICAD_SYM_DIR = "/usr/share/kicad/symbols"
OUT_DIR = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
PROJECT = "hhg-shield"
SCH_VERSION = "20250114"

# Deterministic UUIDs, so that re-generating gives a stable diff.
_NS = uuidlib.UUID("6f1c1d2e-8a4b-4c55-9a77-3b0d2f6e1a01")
_uuid_counter = 0


def new_uuid():
    global _uuid_counter
    _uuid_counter += 1
    return str(uuidlib.uuid5(_NS, str(_uuid_counter)))


# ---------------------------------------------------------------- S-expressions

_TOKEN = re.compile(r'\(|\)|"(?:\\.|[^"\\])*"|[^\s()]+')


def sexpr_parse(text):
    stack = [[]]
    for tok in _TOKEN.findall(text):
        if tok == "(":
            stack.append([])
        elif tok == ")":
            node = stack.pop()
            stack[-1].append(node)
        else:
            stack[-1].append(tok)
    return stack[0]


def sexpr_dump(node, indent=0):
    if not isinstance(node, list):
        return node
    pad = "\t" * indent
    if all(not isinstance(c, list) for c in node):
        return pad + "(" + " ".join(node) + ")"
    head = [c for c in node if not isinstance(c, list)]
    out = pad + "(" + " ".join(head)
    for c in node:
        if isinstance(c, list):
            out += "\n" + sexpr_dump(c, indent + 1)
    return out + "\n" + pad + ")"


def q(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n") + '"'


def unq(s):
    return s[1:-1] if s.startswith('"') else s


def child(node, key):
    for c in node:
        if isinstance(c, list) and c and c[0] == key:
            return c
    return None


# ---------------------------------------------------------------- symbol library

_lib_cache = {}


def _load_lib(lib):
    if lib not in _lib_cache:
        with open(os.path.join(KICAD_SYM_DIR, lib + ".kicad_sym"), encoding="utf-8") as f:
            tree = sexpr_parse(f.read())[0]
        _lib_cache[lib] = {unq(s[1]): s for s in tree if isinstance(s, list) and s[0] == "symbol"}
    return _lib_cache[lib]


def _rename_units(node, old, new):
    for c in node:
        if isinstance(c, list) and c[0] == "symbol":
            name = unq(c[1])
            if name.startswith(old + "_"):
                c[1] = q(new + name[len(old):])


def flat_symbol(lib_id):
    """Returns the symbol definition with any `extends` resolved."""
    lib, name = lib_id.split(":")
    syms = _load_lib(lib)
    sym = syms[name]
    ext = child(sym, "extends")
    if ext is None:
        return [c if not isinstance(c, list) else _deep(c) for c in sym]
    base = flat_symbol(lib + ":" + unq(ext[1]))
    base[1] = q(name)
    _rename_units(base, unq(ext[1]), name)
    props = {unq(c[1]): c for c in sym if isinstance(c, list) and c[0] == "property"}
    for i, c in enumerate(base):
        if isinstance(c, list) and c[0] == "property" and unq(c[1]) in props:
            base[i] = _deep(props.pop(unq(c[1])))
    insert_at = max(i for i, c in enumerate(base) if isinstance(c, list) and c[0] == "property") + 1
    for p in props.values():
        base.insert(insert_at, _deep(p))
        insert_at += 1
    return base


def _deep(node):
    return [_deep(c) if isinstance(c, list) else c for c in node]


def symbol_pins(sym):
    """Returns {pin number: (x, y, angle, unit)}; unit 0 means common to all units."""
    name = unq(sym[1]).split(":")[-1]
    pins = {}
    for sub in sym:
        if not (isinstance(sub, list) and sub[0] == "symbol"):
            continue
        unit = int(unq(sub[1])[len(name) + 1:].split("_")[0])
        for p in sub:
            if isinstance(p, list) and p[0] == "pin":
                at = child(p, "at")
                num = unq(child(p, "number")[1])
                pins[num] = (float(at[1]), float(at[2]), float(at[3]) if len(at) > 3 else 0.0, unit)
    return pins


def lib_flag(sym, key):
    """yes/no flag of a library symbol (e.g. mounting holes are not in the BOM)."""
    node = child(sym, key)
    return node[1] if node else "yes"


def symbol_properties(sym):
    return {unq(c[1]): c for c in sym if isinstance(c, list) and c[0] == "property"}


# ---------------------------------------------------------------- design

POWER_NETS = {"GND": "power:GND", "+5V": "power:+5V", "+3V3": "power:+3V3"}
NC = None

FP_R = "Resistor_SMD:R_0805_2012Metric"
FP_R_HV = "Resistor_SMD:R_1206_3216Metric"
FP_C = "Capacitor_SMD:C_0805_2012Metric"
FP_C_BIG = "Capacitor_SMD:C_1206_3216Metric"
FP_C_HV = "Capacitor_SMD:C_1210_3225Metric"
FP_TVS = "Diode_SMD:D_SMB"

# Orderable part numbers of the parts that are not generic, by value (MPN field of the symbol).
# Only parts whose lifecycle and ratings were checked: see documents/hardware_shield.md, 9.2.
MPN = {
    "0.5A 60V": "MF-MSMF050/60X-2",
    "1.1A 60V": "2920L110/60MR",
    "DF04S": "DF04S",
    "TPS54360BDDA": "TPS54360BDDAR",
    "33uH": "SRP1265A-330M",
    "LTV-814S": "LTV-814S-TA1-A",
    "ACS724LLCTR-05AB-T": "ACS724LLCTR-05AB-T",
    "DS3231SN#": "DS3231SN#",
    "LM393B": "LM393BIDR",              # -40..85 C; the plain LM393 is only specified for 0..70 C
    "B360": "B360-13-F",
    "SS14": "SS14-E3/61T",
    "SMBJ40CA": "SMBJ40CA",
    "1N4148W": "1N4148W-7-F",
    "BAT54S": "BAT54S-7-F",
    "MMBT2222A": "MMBT2222A-7-F",
    "SRD-05VDC-SL-C": "SRD-05VDC-SL-C",
    "4.7uF 100V": "C3225X7S2A475K200AB",
    "47uF 10V": "GRM31CR61A476KE15L",
    "470uF 63V": "EEU-FR1J471",
    "CR2032": "3034",                   # Keystone holder, the cell is not included
    "24VAC_IN": "1715721",              # Phoenix Contact MKDS 1,5/ 2-5,08
    "VALVES": "1710726",                # Phoenix Contact MKDS 1,5/ 6-5,08
    "RESET": "B3F-1000",
}

# Hierarchy: one A3 sub-sheet per functional area, all in the root sheet.
# (name, file, page title). Nets used on more than one sheet get global labels.
SHEETS = [
    ("Power", "power.kicad_sch", "24 VAC input and 5 V buck"),
    ("MCU", "mcu.kicad_sch", "Pico 2 W, RTC and connectors"),
    ("Outputs", "outputs.kicad_sch", "Relays, valve terminal and zone feedback"),
    ("Sensing", "sensing.kicad_sch", "Valve current, short-circuit comparator, 24 V presence"),
]

# (ref prefix or explicit ref, lib_id, value, footprint, x, y, {pin: net}, unit, sheet)
PARTS = []
FLAGS = []      # (net, x, y, sheet)
TEXTS = []      # (text, x, y, size, sheet)
BOXES = []      # (x1, y1, x2, y2, sheet)

# Current sheet and offset (in 2.54 mm grid steps, so pins stay on the grid). The block
# coordinates in design() are the ones of the first single-sheet draft, moved by the offset.
_CUR = {"sheet": None, "dx": 0.0, "dy": 0.0}


def on_sheet(sheet, dx_steps=0, dy_steps=0):
    assert sheet in [s[0] for s in SHEETS], sheet
    _CUR.update(sheet=sheet, dx=dx_steps * 2.54, dy=dy_steps * 2.54)


def snap(v):
    """Library pins sit on the 2.54 mm grid relative to the symbol origin."""
    return round(v / 2.54) * 2.54


def part(ref, lib_id, value, footprint, x, y, pins, unit=1):
    PARTS.append(dict(ref=ref, lib_id=lib_id, value=value, footprint=footprint,
                      x=snap(snap(x) + _CUR["dx"]), y=snap(snap(y) + _CUR["dy"]), pins=pins, unit=unit,
                      sheet=_CUR["sheet"]))


def pwr_flag(net, x, y):
    FLAGS.append((net, x + _CUR["dx"], y + _CUR["dy"], _CUR["sheet"]))


def _upright(a, b):
    """Non-polarized vertical parts: supply on the top pin, ground on the bottom one."""
    if a == "GND" or b in ("+5V", "+3V3"):
        return b, a
    return a, b


def R(x, y, value, a, b, fp=FP_R):
    a, b = _upright(a, b)
    part("R", "Device:R", value, fp, x, y, {"1": a, "2": b})


def C(x, y, value, a, b, fp=FP_C):
    a, b = _upright(a, b)
    part("C", "Device:C", value, fp, x, y, {"1": a, "2": b})


def block(title, x1, y1, x2, y2):
    dx, dy, s = _CUR["dx"], _CUR["dy"], _CUR["sheet"]
    BOXES.append((x1 + dx, y1 + dy, x2 + dx, y2 + dy, s))
    TEXTS.append((title, x1 + dx + 2.54, y1 + dy + 5.08, 2.54, s))


def note(text, x, y):
    TEXTS.append((text, x + _CUR["dx"], y + _CUR["dy"], 1.27, _CUR["sheet"]))


def design():
    # ---------------------------------------------------- 24 VAC input
    on_sheet("Power", 2, 4)
    block("24 VAC input and protection", 15, 15, 205, 80)
    part("J", "Connector:Screw_Terminal_01x02", "24VAC_IN",
         "TerminalBlock_Phoenix:TerminalBlock_Phoenix_MKDS-1,5-2-5.08_1x02_P5.08mm_Horizontal",
         45, 45, {"1": "AC_A", "2": "AC_B"})
    part("F", "Device:Polyfuse", "0.5A 60V", "Fuse:Fuse_1812_4532Metric",
         65, 45, {"1": "AC_A", "2": "AC_L"})
    part("F", "Device:Polyfuse", "1.1A 60V", "Fuse:Fuse_2920_7451Metric",
         85, 45, {"1": "AC_A", "2": "AC_V"})
    part("D", "Device:D_TVS", "SMBJ40CA", FP_TVS, 110, 45, {"1": "AC_L", "2": "AC_B"})
    part("D", "Diode_Bridge:DF04S", "DF04S", "Diode_SMD:Diode_Bridge_OnSemi_SDIP-4L",
         140, 45, {"4": "AC_L", "3": "AC_B", "1": "VDC", "2": "GND"})
    part("C", "Device:C_Polarized", "470uF 63V", "Capacitor_THT:CP_Radial_D12.5mm_P5.00mm",
         165, 45, {"1": "VDC", "2": "GND"})
    C(180, 45, "100nF 100V", "VDC", "GND")
    pwr_flag("VDC", 195, 40)
    note("F1/F2: PTC hold current, rating >= 60 V (1812 stops at 33 V for 1.1 A, so F2 is a 2920). AC_L: logic supply after F1. AC_V: valve supply\n"
         "after F2 (separate PTC, so a valve short does not reset the Pico).\n"
         "DC bus about 34 V nominal, up to about 42 V unloaded.", 20, 70)

    # ---------------------------------------------------- buck 5 V
    on_sheet("Power", 2, 6)
    block("5 V buck (TPS54360B, Vin up to 60 V)", 15, 85, 290, 175)
    part("U", "Regulator_Switching:TPS54360DDA", "TPS54360BDDA", "Package_SO:TI_SO-PowerPAD-8_ThermalVias",
         50, 115, {"2": "VDC", "4": "BUCK_RT", "3": NC, "7": "GND", "9": "GND",
                   "1": "BUCK_BOOT", "8": "BUCK_SW", "6": "BUCK_COMP", "5": "BUCK_FB"})
    C(80, 115, "4.7uF 100V", "VDC", "GND", FP_C_HV)
    R(95, 115, "243k", "BUCK_RT", "GND")
    C(120, 115, "100nF", "BUCK_BOOT", "BUCK_SW")
    R(135, 115, "6.98k", "BUCK_COMP", "BUCK_CC")
    C(150, 115, "27nF", "BUCK_CC", "GND")
    C(165, 115, "120pF", "BUCK_COMP", "GND")
    R(180, 115, "52.3k", "+5V", "BUCK_FB")
    R(195, 115, "10k", "BUCK_FB", "GND")
    part("D", "Diode:B360", "B360", "Diode_SMD:D_SMC", 40, 150, {"1": "BUCK_SW", "2": "GND"})
    part("L", "Device:L", "33uH", "Inductor_SMD:L_Bourns_SRP1245A",
         65, 150, {"1": "+5V", "2": "BUCK_SW"})
    C(85, 150, "47uF 10V", "+5V", "GND", FP_C_BIG)
    C(100, 150, "47uF 10V", "+5V", "GND", FP_C_BIG)
    pwr_flag("+5V", 115, 140)
    part("D", "Diode:SS14", "SS14", "Diode_SMD:D_SMA", 140, 150, {"1": "VSYS", "2": "+5V"})
    C(165, 150, "10uF 16V", "VSYS", "GND", FP_C_BIG)
    pwr_flag("VSYS", 180, 140)
    note("Sized with datasheet SLVSBB4G 8.2.2\n"
         "(Iout 1.5 A, Vin up to 45 V):\n"
         "RT 243k: fsw 400 kHz.\n"
         "FB 52.3k / 10k 1%: 4.98 V.\n"
         "L1 33uH, Isat 11 A (SRP1265A).\n"
         "Cout 2x 47uF 10V X5R/X7R.\n"
         "Cin 2x 4.7uF 100V 1210 (C3, C22).\n"
         "COMP 6.98k + 27nF // 120pF,\n"
         "fco about 12.8 kHz.\n"
         "EN open: enabled (7.4.1).\n"
         "SS14: OR-ing with Pico VBUS diode.", 235, 125)

    # ---------------------------------------------------- Pico 2 W
    on_sheet("MCU", -108, 4)
    block("Raspberry Pi Pico 2 W (2x 1x20 female headers)", 295, 15, 412, 175)
    pico = {
        "1": "UART_TX", "2": "UART_RX", "4": "I2C1_SDA", "5": "I2C1_SCL",
        "6": "RELAY_MASTER", "7": NC, "9": "RELAY0", "10": "RELAY1", "11": "RELAY2", "12": "RELAY3",
        "14": "FB0", "15": "FB1", "16": "FB2", "17": "LED_R", "19": "LED_G", "20": "LED_B",
        "21": "I2C0_SDA", "22": "I2C0_SCL", "24": "BTN", "25": "ENC_BTN", "26": "ENC_CCW",
        "27": "ENC_CW", "29": "FB3", "30": "RUN", "31": "I_SENSE", "32": "OC_FAULT_N",
        "33": "AGND", "34": "SUP_SENSE", "35": NC, "36": "+3V3", "37": NC, "39": "VSYS", "40": NC,
    }
    for gnd in ("3", "8", "13", "18", "23", "28", "38"):
        pico[gnd] = "GND"
    part("U", "MCU_Module:RaspberryPi_Pico_W", "Pico 2 W", "Module:RaspberryPi_Pico_Common_THT",
         355, 85, pico)
    part("SW", "Switch:SW_Push", "RESET", "Button_Switch_THT:SW_PUSH_6mm", 320, 150, {"1": "RUN", "2": "GND"})
    part("NT", "Device:NetTie_2", "AGND-GND", "NetTie:NetTie-2_SMD_Pad0.5mm", 350, 150, {"1": "AGND", "2": "GND"})
    note("GP5 free. GP23/24/25/29 used by CYW43.\nNet names follow firmware GpioPeripheral.", 300, 165)

    # ---------------------------------------------------- relays
    on_sheet("Outputs", 0, -61)
    block("Relays: K1-K4 zones, K5 master (cuts valve supply, feeds MV)", 15, 180, 401, 290)
    relays = [("RELAY0", "VALVE_BUS", "Z1", "0"), ("RELAY1", "VALVE_BUS", "Z2", "1"),
              ("RELAY2", "VALVE_BUS", "Z3", "2"), ("RELAY3", "VALVE_BUS", "Z4", "3"),
              ("RELAY_MASTER", "AC_V", "VALVE_BUS", "M")]
    for i, (drive, com, out, tag) in enumerate(relays):
        bx = 20 + i * 75
        base, coil = "Q_B_" + tag, "K_COIL_" + tag
        R(bx + 5, 220, "1k", drive, base)
        R(bx + 15, 245, "10k", base, "GND")
        part("Q", "Transistor_BJT:MMBT2222A", "MMBT2222A", "Package_TO_SOT_SMD:SOT-23",
             bx + 30, 230, {"1": base, "3": coil, "2": "GND"})
        part("D", "Diode:1N4148W", "1N4148W", "Diode_SMD:D_SOD-123", bx + 45, 205, {"1": "+5V", "2": coil})
        part("K", "Relay:SANYOU_SRD_Form_C", "SRD-05VDC-SL-C",
             "Relay_THT:Relay_SPDT_SANYOU_SRD_Series_Form_C",
             bx + 55, 240, {"5": "+5V", "2": coil, "1": com, "4": NC, "3": out})
        part("D", "Device:D_TVS", "SMBJ40CA", FP_TVS, bx + 50, 275, {"1": out, "2": "VALVE_COM"})
    note("SRD contacts: 1 = COM, 3 = NO, 4 = NC, 2/5 = coil (verified on Sanyou SRD datasheet V3.2, 1c layout).",
         20, 287)

    # ---------------------------------------------------- feedback
    on_sheet("Outputs", 0, -59)
    block("Zone output feedback (LTV-814S, active low)", 15, 295, 400, 360)
    for i in range(4):
        bx = 25 + i * 94
        zone, fb = "Z%d" % (i + 1), "FB%d" % i
        mid, led = "FB_R%d" % i, "FB_LED%d" % i
        R(bx + 5, 325, "3.3k", zone, mid, FP_R_HV)
        R(bx + 20, 325, "3.3k", mid, led, FP_R_HV)
        part("U", "Isolator:LTV-814", "LTV-814S", "Package_DIP:SMDIP-4_W9.53mm",
             bx + 45, 325, {"1": led, "2": "VALVE_COM", "4": fb, "3": "GND"})
        R(bx + 65, 325, "10k", "+3V3", fb)
        C(bx + 80, 325, "1uF", fb, "GND")
    note("Sense after the relay contact: detects welded / not closing contacts. 3.3k: 1206, >= 0.25 W each.\n"
         "RC 10k x 1uF filters the 100 Hz zero-crossing pulses.", 20, 354)

    # ---------------------------------------------------- current sense + comparator
    on_sheet("Sensing", -156, 4)
    block("Valve current (ACS724 on COM return), short-circuit comparator", 416, 15, 578, 175)
    part("U", "Sensor_Current:ACS724xLCTR-05AB", "ACS724LLCTR-05AB-T", "Package_SO:SOIC-8_3.9x4.9mm_P1.27mm",
         442, 50, {"1": "VALVE_COM", "2": "VALVE_COM", "3": "AC_B", "4": "AC_B",
                   "8": "+5V", "5": "GND", "7": "I_RAW", "6": "I_FILT"})
    C(472, 50, "1nF", "I_FILT", "GND")
    C(487, 50, "100nF", "+5V", "GND")
    R(507, 50, "10k", "I_RAW", "I_DIV")
    R(522, 50, "20k", "I_DIV", "AGND")
    R(537, 50, "1k", "I_DIV", "I_SENSE")
    C(552, 50, "100nF", "I_SENSE", "AGND")
    part("U_CMP", "Comparator:LM393", "LM393B", "Package_SO:SOIC-8_3.9x4.9mm_P1.27mm",
         442, 105, {"3": "VTH_HI", "2": "I_RAW", "1": "OC_FAULT_N"}, unit=1)
    part("U_CMP", "Comparator:LM393", "LM393B", "Package_SO:SOIC-8_3.9x4.9mm_P1.27mm",
         442, 135, {"5": "I_RAW", "6": "VTH_LO", "7": "OC_FAULT_N"}, unit=2)
    part("U_CMP", "Comparator:LM393", "LM393B", "Package_SO:SOIC-8_3.9x4.9mm_P1.27mm",
         477, 120, {"8": "+5V", "4": "GND"}, unit=3)
    C(492, 120, "100nF", "+5V", "GND")
    R(507, 105, "18k", "+5V", "VTH_HI")
    R(522, 105, "12k", "VTH_HI", "VTH_LO")
    R(537, 105, "18k", "VTH_LO", "GND")
    C(507, 135, "100nF", "VTH_HI", "GND")
    C(522, 135, "100nF", "VTH_LO", "GND")
    R(552, 120, "10k", "+3V3", "OC_FAULT_N")
    note("ACS724 05AB: 2.5 V +/- 0.4 V/A. Divider 10k/20k 1% (x0.667): ADC is not 5 V tolerant.\n"
         "Ladder 18k/12k/18k 1%: window 1.875 V / 3.125 V = +/-1.56 A peak.\n"
         "OC_FAULT_N: open collector, wired-OR, pull-up to 3V3.", 421, 162)

    # ---------------------------------------------------- RTC
    on_sheet("MCU", -101, -61)
    block("RTC DS3231SN (I2C0, 0x68) and I2C pull-ups", 416, 180, 578, 255)
    part("U", "Timer_RTC:DS3231M", "DS3231SN#", "Package_SO:SOIC-16W_7.5x10.3mm_P1.27mm",
         447, 222, {"16": "I2C0_SCL", "15": "I2C0_SDA", "4": NC, "2": ("+3V3", 10.16), "14": "VBAT",
                    "1": NC, "3": NC, **{str(n): "GND" for n in range(5, 14)}})
    part("BT", "Device:Battery_Cell", "CR2032", "Battery:BatteryHolder_Keystone_3034_1x20mm",
         477, 222, {"1": "VBAT", "2": "GND"})
    pwr_flag("VBAT", 487, 200)
    C(502, 222, "100nF", "+3V3", "GND")
    R(517, 222, "4.7k", "+3V3", "I2C0_SDA")
    R(532, 222, "4.7k", "+3V3", "I2C0_SCL")
    R(547, 222, "4.7k", "+3V3", "I2C1_SDA")
    R(562, 222, "4.7k", "+3V3", "I2C1_SCL")

    # ---------------------------------------------------- supply sense
    on_sheet("Sensing", -85, -92)
    block("24 V presence (DC bus -> ADC2)", 416, 260, 578, 310)
    R(432, 290, "100k", "VDC", "SUP_SENSE")
    R(447, 290, "7.5k", "SUP_SENSE", "AGND")
    C(462, 290, "100nF", "SUP_SENSE", "AGND")
    part("D", "Diode:BAT54S", "BAT54S", "Package_TO_SOT_SMD:SOT-23",
         492, 290, {"1": "AGND", "3": "SUP_SENSE", "2": "+3V3"})
    note("7.5k 1%: 34 V -> 2.37 V, 42 V -> 2.93 V.", 510, 300)

    # ---------------------------------------------------- connectors
    on_sheet("Outputs", -157, -38)
    block("Valve terminal", 416, 314, 470, 368)
    part("J", "Connector:Screw_Terminal_01x06", "VALVES",
         "TerminalBlock_Phoenix:TerminalBlock_Phoenix_MKDS-1,5-6-5.08_1x06_P5.08mm_Horizontal",
         442, 335, {"1": "Z1", "2": "Z2", "3": "Z3", "4": "Z4", "5": "VALVE_BUS", "6": "VALVE_COM"})
    note("Pin 5 = MV (master valve / pump)", 421, 356)
    on_sheet("MCU", -101, -78)
    block("Connectors and mechanics", 474, 314, 578, 368)
    part("J", "Connector_Generic:Conn_02x06_Odd_Even", "PANEL", "Connector_IDC:IDC-Header_2x06_P2.54mm_Vertical",
         490, 335, {"1": ("+3V3", 10.16), "2": ("GND", 10.16), "3": "I2C1_SDA", "4": "I2C1_SCL",
                    "5": ("GND", 10.16), "6": "LED_R",
                    "7": "LED_G", "8": "LED_B", "9": "BTN", "10": "ENC_BTN", "11": "ENC_CCW", "12": "ENC_CW"})
    part("J", "Connector_Generic:Conn_01x03", "UART", "Connector_PinHeader_2.54mm:PinHeader_1x03_P2.54mm_Vertical",
         545, 330, {"1": "UART_TX", "2": "UART_RX", "3": "GND"})
    for i in range(4):
        part("H", "Mechanical:MountingHole_Pad", "M3", "MountingHole:MountingHole_3.2mm_M3_Pad",
             530 + i * 10, 353, {"1": "GND"})

    # ---------------------------------------------------- additions (kept last: refs stay stable)
    on_sheet("Power", 2, 6)
    # Second buck input capacitor: the datasheet asks for >= 3 uF effective X5R/X7R (8.2.2.6).
    C(107, 130, "4.7uF 100V", "VDC", "GND", FP_C_HV)


# ---------------------------------------------------------------- emitter

STUB = 2.54


def rnd(v):
    return round(v + 0.0, 4)


def fmt(v):
    v = rnd(v)
    return ("%.4f" % v).rstrip("0").rstrip(".") if v != int(v) else str(int(v))


class Design:
    """State shared by all sheets: references, power symbol numbering, expected netlist."""

    def __init__(self):
        self.root_uuid = new_uuid()
        self.counters = {}
        self.refs = {}
        self.pwr_count = 0
        self.expected = {}       # (ref, pin) -> (sheet, net) or None
        self.global_nets = set()

    def next_ref(self, prefix):
        self.counters[prefix] = self.counters.get(prefix, 0) + 1
        return "%s%d" % (prefix, self.counters[prefix])

    def resolve_ref(self, key):
        """Explicit refs (with '_', e.g. 'U_CMP') share one reference across units."""
        if "_" not in key:
            return self.next_ref(key)
        if key not in self.refs:
            self.refs[key] = self.next_ref(key.split("_")[0])
        return self.refs[key]


class Sheet:
    def __init__(self, design, name=None, title="", page=1):
        """name None is the root sheet; the others are A3 sub-sheets placed in the root."""
        self.d = design
        self.name = name
        self.title = title
        self.page = page
        self.uuid = design.root_uuid if name is None else new_uuid()      # file uuid
        self.sheet_uuid = None if name is None else new_uuid()            # sheet symbol in root
        self.path = "/" + design.root_uuid + ("" if name is None else "/" + self.sheet_uuid)
        self.items = []
        self.lib_symbols = {}

    def lib(self, lib_id):
        if lib_id not in self.lib_symbols:
            sym = flat_symbol(lib_id)
            sym[1] = q(lib_id)
            self.lib_symbols[lib_id] = sym
        return self.lib_symbols[lib_id]

    def symbol(self, lib_id, x, y, ref, value, footprint, unit=1, rot=0, power=False):
        sym = self.lib(lib_id)
        props = symbol_properties(sym)
        node = ["symbol", ["lib_id", q(lib_id)], ["at", fmt(x), fmt(y), str(rot)], ["unit", str(unit)],
                ["exclude_from_sim", "no"], ["in_bom", "no" if power else lib_flag(sym, "in_bom")],
                ["on_board", "no" if power else "yes"], ["dnp", "no"], ["uuid", q(new_uuid())]]
        values = {"Reference": ref, "Value": value, "Footprint": footprint or unq(props["Footprint"][2])}
        for name in ("Reference", "Value", "Footprint", "Datasheet", "Description"):
            lp = props.get(name)
            if lp is None:
                continue
            at = child(lp, "at")
            px, py = float(at[1]), float(at[2])
            ang = float(at[3]) if len(at) > 3 else 0.0
            dx, dy = rotate(px, -py, rot)
            effects = _deep(child(lp, "effects"))
            val = values.get(name, unq(lp[2]))
            node.append(["property", q(name), q(val), ["at", fmt(x + dx), fmt(y + dy), fmt((ang + rot) % 360)], effects])
        if value in MPN and not power:
            node.append(["property", q("MPN"), q(MPN[value]), ["at", fmt(x), fmt(y), "0"],
                         ["effects", ["font", ["size", "1.27", "1.27"]], ["hide", "yes"]]])
        for num, (_, _, _, u) in symbol_pins(sym).items():
            if u in (0, unit):
                node.append(["pin", q(num), ["uuid", q(new_uuid())]])
        node.append(["instances", ["project", q(PROJECT),
                                   ["path", q(self.path), ["reference", q(ref)], ["unit", str(unit)]]]])
        self.items.append(node)

    def wire(self, x1, y1, x2, y2):
        self.items.append(["wire", ["pts", ["xy", fmt(x1), fmt(y1)], ["xy", fmt(x2), fmt(y2)]],
                           ["stroke", ["width", "0"], ["type", "default"]], ["uuid", q(new_uuid())]])

    def label(self, net, x, y, angle):
        if net in self.d.global_nets:
            just = ["justify", "left" if angle in (0, 90) else "right"]
            self.items.append(["global_label", q(net), ["shape", "passive"], ["at", fmt(x), fmt(y), str(angle)],
                               ["fields_autoplaced", "yes"], ["effects", ["font", ["size", "1.27", "1.27"]], just],
                               ["uuid", q(new_uuid())],
                               ["property", q("Intersheetrefs"), q("${INTERSHEET_REFS}"),
                                ["at", fmt(x), fmt(y), "0"],
                                ["effects", ["font", ["size", "1.27", "1.27"]], ["hide", "yes"]]]])
            return
        just = ["justify", "left", "bottom"] if angle in (0, 90) else ["justify", "right", "bottom"]
        self.items.append(["label", q(net), ["at", fmt(x), fmt(y), str(angle)], ["fields_autoplaced", "yes"],
                           ["effects", ["font", ["size", "1.27", "1.27"]], just], ["uuid", q(new_uuid())]])

    def no_connect(self, x, y):
        self.items.append(["no_connect", ["at", fmt(x), fmt(y)], ["uuid", q(new_uuid())]])

    def power(self, net, x, y, out_dx, out_dy):
        """Power symbol at (x, y). Never drawn upside down: a supply pin pointing down or a
        ground pin pointing up gets a short horizontal jog and an upright symbol."""
        if (net == "GND" and out_dy == -1) or (net != "GND" and out_dy == 1):
            self.wire(x, y, x + 2 * STUB, y)
            x, out_dx, out_dy = x + 2 * STUB, 0, (1 if net == "GND" else -1)
        if net == "GND":
            rot = {(0, 1): 0, (1, 0): 90, (-1, 0): 270}[(out_dx, out_dy)]
        else:
            rot = {(0, -1): 0, (-1, 0): 90, (1, 0): 270}[(out_dx, out_dy)]
        self.d.pwr_count += 1
        self.symbol(POWER_NETS[net], x, y, "#PWR%03d" % self.d.pwr_count, net, "", rot=rot, power=True)

    def terminal(self, net, x, y, out_dx, out_dy):
        """Power symbol or net label at the end of a stub."""
        if net in POWER_NETS:
            self.power(net, x, y, out_dx, out_dy)
        else:
            angle = {(1, 0): 0, (0, -1): 90, (-1, 0): 180, (0, 1): 270}[(out_dx, out_dy)]
            self.label(net, x, y, angle)

    def place(self, p):
        ref = self.d.resolve_ref(p["ref"])
        sym = self.lib(p["lib_id"])
        pins = symbol_pins(sym)
        self.symbol(p["lib_id"], p["x"], p["y"], ref, p["value"], p["footprint"], unit=p["unit"])
        ends = {}   # pin end -> (net, stub, out_dx, out_dy); stacked pins share one entry
        for num, net in p["pins"].items():
            net, stub = net if isinstance(net, tuple) else (net, STUB)
            px, py, ang, u = pins[num]
            assert u in (0, p["unit"]), (ref, num)
            self.d.expected[(ref, num)] = self.net_name(net)
            out = math.radians(ang + 180)
            key = (rnd(p["x"] + px), rnd(p["y"] - py))
            ends.setdefault(key, (net, stub, round(math.cos(out)), -round(math.sin(out))))
        unit_pins = {n for n, (_, _, _, u) in pins.items() if u in (0, p["unit"])}
        missing = unit_pins - set(p["pins"])
        assert not missing, "%s: pins without a net: %s" % (ref, sorted(missing))

        # Adjacent pins on the same side and net (e.g. two GND pins) share one symbol or label.
        def order(e):
            (ax, ay), (_, _, dx, dy) = e
            return (dx, dy, ay, ax) if dx == 0 else (dx, dy, ax, ay)

        runs = []
        for (ax, ay), (net, stub, dx, dy) in sorted(ends.items(), key=order):
            if net is None:
                self.no_connect(ax, ay)
                continue
            ex, ey = rnd(ax + dx * stub), rnd(ay + dy * stub)
            self.wire(ax, ay, ex, ey)
            last = runs[-1] if runs else None
            if last and last["sig"] == (net, dx, dy, stub):
                lx, ly = last["end"]
                same_line = (ey == ly) if dx == 0 else (ex == lx)
                gap = abs(ex - lx) if dx == 0 else abs(ey - ly)
                if same_line and gap <= 2.54 + 1e-6:
                    self.wire(lx, ly, ex, ey)
                    last["end"] = (ex, ey)
                    continue
            runs.append({"sig": (net, dx, dy, stub), "start": (ex, ey), "end": (ex, ey)})
        for r in runs:
            net, dx, dy, _ = r["sig"]
            self.terminal(net, r["start"][0], r["start"][1], dx, dy)

    def flag(self, net, x, y):
        x, y = snap(x), snap(y)
        self.d.pwr_count += 1
        self.symbol("power:PWR_FLAG", x, y, "#FLG%03d" % self.d.pwr_count, "PWR_FLAG", "", power=True)
        self.wire(x, y, x + 3 * STUB, y)
        if net in POWER_NETS:
            self.power(net, x + 3 * STUB, y, 0, 1 if net == "GND" else -1)
        else:
            self.label(net, x + 3 * STUB, y, 0)

    def text(self, s, x, y, size):
        font = ["font", ["size", fmt(size), fmt(size)]] + ([["bold", "yes"]] if size > 2 else [])
        self.items.append(["text", q(s), ["exclude_from_sim", "no"], ["at", fmt(x), fmt(y), "0"],
                           ["effects", font, ["justify", "left", "bottom"]], ["uuid", q(new_uuid())]])

    def box(self, x1, y1, x2, y2):
        self.items.append(["rectangle", ["start", fmt(x1), fmt(y1)], ["end", fmt(x2), fmt(y2)],
                           ["stroke", ["width", "0"], ["type", "dash"]], ["fill", ["type", "none"]],
                           ["uuid", q(new_uuid())]])

    def net_name(self, net):
        """Net name as KiCad reports it: local labels are prefixed with the sheet path."""
        if net is None or net in POWER_NETS or net in self.d.global_nets:
            return net
        return "/%s/%s" % (self.name, net) if self.name else "/" + net

    def sheet_symbol(self, sub, x, y, w, h):
        """Sheet symbol for a sub-sheet (no sheet pins: inter-sheet nets use global labels)."""
        font = ["effects", ["font", ["size", "1.524", "1.524"]]]
        self.items.append(["sheet", ["at", fmt(x), fmt(y)], ["size", fmt(w), fmt(h)],
                           ["exclude_from_sim", "no"], ["in_bom", "yes"], ["on_board", "yes"], ["dnp", "no"],
                           ["stroke", ["width", "0.1524"], ["type", "solid"]],
                           ["fill", ["color", "0", "0", "0", "0.0000"]], ["uuid", q(sub.sheet_uuid)],
                           ["property", q("Sheetname"), q(sub.name), ["at", fmt(x), fmt(y - 0.7625), "0"],
                            font + [["justify", "left", "bottom"]]],
                           ["property", q("Sheetfile"), q(sub.file), ["at", fmt(x), fmt(y + h + 0.5875), "0"],
                            font + [["justify", "left", "top"]]],
                           ["instances", ["project", q(PROJECT),
                                          ["path", q("/" + self.d.root_uuid), ["page", q(str(sub.page))]]]]])

    def render(self):
        title = "Hi Happy Garden shield - " + self.name if self.name else "Hi Happy Garden - Pico 2 W shield"
        tree = ["kicad_sch", ["version", SCH_VERSION], ["generator", q("eeschema")],
                ["generator_version", q("9.0")], ["uuid", q(self.uuid)], ["paper", q("A3")],
                ["title_block", ["title", q(title)], ["date", q("2027-01-01")],
                 ["rev", q("0.3 draft")], ["company", q("Hi Happy Garden")],
                 ["comment", "1", q("Generated by hardware/shield/scripts/gen_schematic.py")],
                 ["comment", "2", q("Design notes: documents/hardware_shield.md")]],
                ["lib_symbols"] + list(self.lib_symbols.values())]
        tree += self.items
        if self.name is None:
            tree.append(["sheet_instances", ["path", q("/"), ["page", q("1")]]])
        tree.append(["embedded_fonts", "no"])
        return sexpr_dump(tree) + "\n"


def rotate(dx, dy, rot):
    """Rotates a screen-space offset counter-clockwise (as seen on screen) by rot degrees."""
    r = math.radians(rot)
    return (rnd(dx * math.cos(r) + dy * math.sin(r)), rnd(-dx * math.sin(r) + dy * math.cos(r)))


KICAD_PRO_TEMPLATE = "/usr/share/kicad/template/kicad.kicad_pro"


def write_project(root, subs):
    """Project file from KiCad's own template on first run; afterwards only the sheet list is
    updated, so the net classes written by gen_pcb.py (and edits made in KiCad) are kept."""
    pro = os.path.join(OUT_DIR, PROJECT + ".kicad_pro")
    src = pro if os.path.exists(pro) else KICAD_PRO_TEMPLATE
    with open(src, encoding="utf-8") as f:
        data = json.load(f)
    data["meta"]["filename"] = PROJECT + ".kicad_pro"
    data["sheets"] = [[root.uuid, "Root"]] + [[s.sheet_uuid, s.name] for s in subs]
    with open(pro, "w", encoding="utf-8") as f:
        json.dump(data, f, indent=2)
        f.write("\n")


def root_overview(root, subs):
    """Root sheet: one sheet symbol per functional area and a short description."""
    root.text("Hi Happy Garden - Pico 2 W shield (24 VAC irrigation controller)", 25.4, 30.48, 3.0)
    root.text("Sheets are linked by global labels (same name = same net) and by the power symbols\n"
              "GND, +5V, +3V3. Local labels are private to their sheet.", 25.4, 40.64, 1.524)
    contents = {
        "Power": "J1 24 VAC in, F1/F2 PTC, TVS, bridge, bulk C\nTPS54360B buck 5 V, SS14 OR-ing into VSYS",
        "MCU": "Pico 2 W on 2x 1x20 female headers, RESET\nDS3231 RTC + CR2032, I2C pull-ups\n"
               "J3 front panel (2x6 IDC), J4 UART, M3 holes",
        "Outputs": "K1-K4 zone relays, K5 master (MV) with drivers\nJ2 valve terminal, TVS per output\n"
                   "LTV-814S zone output feedback FB0..FB3",
        "Sensing": "ACS724 on valve COM return, I_SENSE (ADC0)\nLM393 window comparator OC_FAULT_N\n"
                   "24 V presence divider SUP_SENSE (ADC2)",
    }
    for i, sub in enumerate(subs):
        x, y = 25.4 + (i % 2) * 190.5, 60.96 + (i // 2) * 88.9
        root.sheet_symbol(sub, x, y, 76.2, 38.1)
        root.text("%s (page %d): %s" % (sub.name, sub.page, sub.title), x + 81.28, y + 5.08, 1.524)
        root.text(contents[sub.name], x + 81.28, y + 12.7, 1.27)
        nets = sorted(n for n in root.d.global_nets if sub.name in root.d.net_sheets[n])
        lines, line = [], ""
        for n in nets:
            if len(line) + len(n) > 70:
                lines.append(line.rstrip(", "))
                line = ""
            line += n + ", "
        lines.append(line.rstrip(", "))
        root.text("Global nets:\n" + "\n".join(lines), x, y + 38.1 + 7.62 + 1.27 * len(lines), 1.27)


def main():
    out = os.path.join(OUT_DIR, PROJECT + ".kicad_sch")
    files = [out] + [os.path.join(OUT_DIR, f) for _, f, _ in SHEETS]
    existing = [f for f in files if os.path.exists(f)]
    if existing and "--force" not in sys.argv:
        sys.exit("%s exist: they may contain manual edits. Use --force to overwrite." % ", ".join(existing))
    design()
    d = Design()
    # A net used on more than one sheet becomes a global label everywhere it appears.
    d.net_sheets = {}
    for p in PARTS:
        for net in p["pins"].values():
            net = net[0] if isinstance(net, tuple) else net
            if net is not None and net not in POWER_NETS:
                d.net_sheets.setdefault(net, set()).add(p["sheet"])
    for net, _, _, sh in FLAGS:
        if net not in POWER_NETS:
            d.net_sheets.setdefault(net, set()).add(sh)
    d.global_nets = {n for n, s in d.net_sheets.items() if len(s) > 1}

    root = Sheet(d)
    subs = []
    for page, (name, fname, title) in enumerate(SHEETS, start=2):
        sub = Sheet(d, name, title, page)
        sub.file = fname
        subs.append(sub)
    by_name = {s.name: s for s in subs}
    root_overview(root, subs)
    for *b, sh in BOXES:
        by_name[sh].box(*b)
    for *t, sh in TEXTS:
        by_name[sh].text(*t)
    for p in PARTS:
        by_name[p["sheet"]].place(p)
    for *f, sh in FLAGS:
        by_name[sh].flag(*f)
    for sheet, path in [(root, out)] + [(s, os.path.join(OUT_DIR, s.file)) for s in subs]:
        with open(path, "w", encoding="utf-8") as f:
            f.write(sheet.render())
        print("written", path)
    with open(os.path.join(OUT_DIR, "scripts", "expected_nets.tsv"), "w", encoding="utf-8") as f:
        for (ref, pin), net in sorted(d.expected.items()):
            f.write("%s\t%s\t%s\n" % (ref, pin, net if net is not None else "-"))
    write_project(root, subs)


if __name__ == "__main__":
    main()
