#!/usr/bin/env python3
"""Desk case for inkday: Waveshare 7.5" e-Paper V1 (raw panel) + Raspberry Pi 3B with the
universal e-Paper Driver HAT. Needs build123d (`pip install build123d`).

    python3 case.py            # writes stl/*.stl and case.step, checks for collisions

The frame leans back by TILT degrees. Behind it sits a wedge-shaped pod that holds the Pi and
doubles as the stand: its floor is the desk, its back is vertical and closed by a lid.

Coordinates (mm): "frame" coordinates, X to the right as seen from the front, Y up along the
frame, Z backwards, perpendicular to the frame. The front face of the frame is Z = 0 and its
bottom edge Y = 0. `world()` turns frame coordinates into desk coordinates (Y up).

Printed parts (all without supports, in the orientation they are exported in):
    bezel   front frame with the window, the glass lies in a pocket behind the window
    backer  ring that holds the glass from behind
    back    back plate with the pod; the Pi is screwed onto it
    lid     closes the pod from behind
    fit_test  a thin ring to check the glass pocket before printing the bezel

Hardware: 6x M3x8 countersunk (back to bezel), 4x M3x8 countersunk (lid), 4x M2.5x6 (Pi),
all self-tapping into the printed holes.
"""
import math
import pathlib
import sys

from build123d import (
    Axis, Box, Compound, Cone, Cylinder, Keep, Plane, Polygon, Pos, Rectangle,
    RectangleRounded, Rot, chamfer, export_step, export_stl, extrude, fillet, split,
)

OUT = pathlib.Path(__file__).resolve().parent

TILT = 15.0
S, C, T = (f(math.radians(TILT)) for f in (math.sin, math.cos, math.tan))

# --- panel (Good Display GDEW075T8 drawing; Waveshare 7.5" V1 raw panel) -----------------------
GLASS_W, GLASS_H, GLASS_T = 170.2, 111.2, 1.18
AA_W, AA_H = 163.2, 97.92          # active area
BORDER = 3.5                        # glass edge to active area, left/right/top
BORDER_FPC = 9.78                   # ... on the FPC side, which is at the bottom
FPC_W, FPC_LEN = 22.0, 24.0         # flex cable width at the glass and length beyond it

# --- frame ----------------------------------------------------------------------------------------
M_SIDE, M_TOP, M_BOT = 13.0, 13.0, 19.0   # bezel width around the window (the chin is wider)
W = AA_W + 2 * M_SIDE                      # 189.2
H = AA_H + M_TOP + M_BOT                   # 129.92
R_CORNER = 6.0
FRONT = 2.0             # thickness in front of the glass
POCKET = 1.5            # glass pocket depth
CLR = 0.3               # clearance around the glass
BEZEL_D = 11.0          # bezel depth: front + pocket + room for the folded flex cable
WALL = 2.4              # bezel walls
WALL_BOT = 4.5          # bottom wall is thicker: the desk bevel eats into it
PLATE = 2.5             # back plate
Z_PLATE = BEZEL_D       # front face of the back plate
Z_BACK = BEZEL_D + PLATE

WIN_Y0 = M_BOT
GLASS_Y0 = WIN_Y0 - BORDER_FPC
GLASS_CY = GLASS_Y0 + GLASS_H / 2

SCREWS = [(-(W / 2 - 5.4), 7.5), (W / 2 - 5.4, 7.5), (-(W / 2 - 5.4), H - 5.4),
          (W / 2 - 5.4, H - 5.4), (-60, H - 5.4), (60, H - 5.4)]

# --- Pi 3B -----------------------------------------------------------------------------------------
# Pi local coordinates: x along the 85 mm edge from the microSD end, y along the 56 mm edge from
# the power/HDMI edge, n up from the component side. The Pi stands upright in the pod, microSD end
# down, component side facing backwards: frame X = PI_X - y, Y = PI_Y + x, Z = PI_Z + n.
PI_X, PI_Y = 28.0, 26.0
STANDOFF = 4.0
PI_Z = Z_BACK + STANDOFF            # underside of the Pi's board
PI_HOLES = [(3.5, 3.5), (61.5, 3.5), (3.5, 52.5), (61.5, 52.5)]

# Bounding boxes on the Pi (x0, x1, y0, y1, n0, n1); generous, for the collision check.
PI_PARTS = {
    "board": (0, 85, 0, 56, 0, 1.4),
    "usb": (69, 87.2, 21.5, 54.5, 1.4, 17.4),
    "ethernet": (65, 87.6, 2, 18.5, 1.4, 14.9),
    "header": (7, 58, 49.5, 55.5, 1.4, 10),
    # e-Paper Driver HAT (65 x 30.2) on the header, plus its connector and a cable bend
    "hat": (-2, 67, 24, 58, 1.4, 21),
    "micro_usb": (6.5, 14.7, -1.5, 5, 1.4, 4.5),
    "hdmi": (24.5, 39.5, -1.5, 11.5, 1.4, 8),
    "audio": (50, 57, -2.5, 12, 1.4, 7.5),
    "sd_card": (-3, 15, 22, 34, -1.6, 0),
    "underside": (0, 85, 0, 56, -2.0, 0),
}
POWER_PLUG = (13.0, 9.0)            # hole for the micro-USB plug: along Y, along Z

# --- pod -------------------------------------------------------------------------------------------
POD_WALL = 2.5
POD_IN_X = 33.0                     # inner half width
TAB = 5.5                           # thickness of the lid's screw tabs
POD_IN_TOP = PI_Y + 87.6 + 1.5 + TAB  # room above the Ethernet/USB overhang for the top tab
POD_TOP = POD_IN_TOP + POD_WALL
LID = 2.5
LID_CLR = 0.3


def world_z(y, z):
    return y * S + z * C


def frame_of_world(Y, Z):
    """(frame y, frame z) of a point given in desk coordinates."""
    return Y * C + Z * S, -Y * S + Z * C


def pi_box(x0, x1, y0, y1, n0, n1):
    """A box given in Pi coordinates, as a frame-coordinates solid."""
    return Pos(PI_X - (y0 + y1) / 2, PI_Y + (x0 + x1) / 2, PI_Z + (n0 + n1) / 2) * Box(
        y1 - y0, x1 - x0, n1 - n0)


# The lid's outer face is a vertical plane in desk coordinates, far enough back to clear every
# part of the Pi by 1.5 mm.
def _needed_zw():
    worst = 0.0
    for name, (x0, x1, y0, y1, n0, n1) in PI_PARTS.items():
        worst = max(worst, world_z(PI_Y + x1, PI_Z + n1))
    return worst + 1.5 + LID


ZW = math.ceil(_needed_zw() * 2) / 2


def desk_cut(shape, offset=0.0):
    """Keep what is above the desk (frame y >= z * tan(TILT) + offset / cos(TILT))."""
    p = Plane(origin=(0, offset / C, 0), z_dir=(0, C, -S))
    return split(shape, bisect_by=p, keep=Keep.TOP)


def back_cut(shape, zw, keep=Keep.BOTTOM):
    y, z = frame_of_world(0, zw)
    return split(shape, bisect_by=Plane(origin=(0, y, z), z_dir=(0, S, C)), keep=keep)


def rrect(w, h, r, cx, cy, z0, depth):
    return Pos(cx, cy, z0) * extrude(RectangleRounded(w, h, r), amount=depth)


def box(x0, x1, y0, y1, z0, z1):
    return Pos((x0 + x1) / 2, (y0 + y1) / 2, (z0 + z1) / 2) * Box(x1 - x0, y1 - y0, z1 - z0)


def zcyl(r, x, y, z0, z1):
    return Pos(x, y, (z0 + z1) / 2) * Cylinder(r, z1 - z0)


def countersink(x, y, z_face, axis_dir, depth=20.0):
    """M3 countersunk screw hole entering a face at z_face along -axis_dir (+1: from +z side)."""
    hole = Pos(0, 0, -depth / 2) * Cylinder(1.7, depth)
    head = Pos(0, 0, -0.875) * Cone(1.7, 3.45, 1.75)
    s = hole + head + Pos(0, 0, 2) * Cylinder(3.45, 4)
    if axis_dir < 0:
        s = Rot(180, 0, 0) * s
    return Pos(x, y, z_face) * s


# ---------------------------------------------------------------------------------------------------
def bezel():
    body = rrect(W, H, R_CORNER, 0, H / 2, 0, BEZEL_D)
    body = chamfer(body.edges().group_by(Axis.Z)[0], 1.0)
    # window, chamfered towards the front
    body -= box(-AA_W / 2, AA_W / 2, WIN_Y0, WIN_Y0 + AA_H, -1, FRONT + 1)
    body -= extrude(Pos(0, WIN_Y0 + AA_H / 2, 0) * Rectangle(AA_W + 2.4, AA_H + 2.4),
                    amount=1.2, taper=45)
    # glass pocket and the space behind the glass
    body -= box(-GLASS_W / 2 - CLR, GLASS_W / 2 + CLR, GLASS_Y0 - CLR, GLASS_Y0 + GLASS_H + CLR,
                FRONT, FRONT + POCKET + 0.01)
    body -= rrect(W - 2 * WALL, H - WALL - WALL_BOT, 4, 0, (WALL_BOT + H - WALL) / 2,
                  FRONT + POCKET, BEZEL_D)
    # the flex cable bends around the bottom edge of the glass
    body -= box(-FPC_W / 2 - 8, FPC_W / 2 + 8, WALL_BOT + 0.5, GLASS_Y0 + 1, FRONT, BEZEL_D)
    for x, y in SCREWS:
        boss = zcyl(3.25, x, y, FRONT + POCKET - 0.01, BEZEL_D)
        if y > H / 2:
            boss += box(x - 3.25, x + 3.25, y, H - 1, FRONT + POCKET - 0.01, BEZEL_D)
        else:
            boss += box(x - 3.25, x + 3.25, 2, y, FRONT + POCKET - 0.01, BEZEL_D)
        if abs(x) > 1:
            side = 1 if x > 0 else -1
            boss += box(min(x, side * (W / 2 - 1)), max(x, side * (W / 2 - 1)), y - 3.25,
                        y + 3.25, FRONT + POCKET - 0.01, BEZEL_D)
        boss = boss & rrect(W - 0.2, H - 0.2, R_CORNER, 0, H / 2, 0, BEZEL_D)
        body += boss
        body -= zcyl(1.25, x, y, BEZEL_D - 7, BEZEL_D + 1)
    return desk_cut(body)


def backer():
    """Ring that holds the glass from behind; it sits in the bezel between glass and back plate."""
    z0, z1 = FRONT + POCKET, BEZEL_D
    ox, oy0, oy1 = W / 2 - WALL - 0.4, WALL_BOT + 0.4, H - WALL - 0.4
    gx0, gx1 = GLASS_W / 2 - 3.2, GLASS_W / 2 - 0.8      # strip pressing on the glass border
    gy0, gy1 = GLASS_Y0 + 0.8, GLASS_Y0 + GLASS_H - 0.8
    ring = box(-gx1, gx1, gy0, gy1, z0, z1) - box(-gx0, gx0, gy0 + 2.4, gy1 - 2.4, z0 - 1, z1 + 1)
    # tabs that locate the ring against the bezel walls
    for y in (GLASS_CY - 30, GLASS_CY + 30):
        ring += box(-ox, -gx0, y - 4, y + 4, z0, z1) + box(gx0, ox, y - 4, y + 4, z0, z1)
    for x in (-40, 40):
        ring += box(x - 4, x + 4, oy0, gy0 + 2.4, z0, z1) + box(x - 4, x + 4, gy1 - 2.4, oy1, z0, z1)
    # the flex cable folds back here
    ring -= box(-FPC_W / 2 - 10, FPC_W / 2 + 10, 0, 40, z0 - 1, z1 + 1)
    for x, y in SCREWS:
        ring -= zcyl(3.7, x, y, z0 - 1, z1 + 1)
    return ring


def pod_outer():
    pts = [(-40, Z_PLATE), (POD_TOP, Z_PLATE), (POD_TOP, 400), (-40, 400)]
    prof = Plane.YZ * Polygon(*pts, align=None)
    solid = extrude(prof, amount=POD_IN_X + POD_WALL, both=True)
    solid = desk_cut(back_cut(solid, ZW))
    try:
        solid = fillet(solid.edges().filter_by(lambda e: e.center().Z > Z_PLATE + 0.5
                                               and e.center().Y > e.center().Z * T + 1), 2.0)
    except Exception as e:  # noqa: BLE001
        print("pod fillet skipped:", e)
    return solid


def pod_inner(clr=0.0):
    x = POD_IN_X - clr
    solid = box(-x, x, -60, POD_IN_TOP - clr, Z_BACK - 0.01, 400)
    return desk_cut(solid, POD_WALL + clr)


def lid_slab(clr=LID_CLR):
    return back_cut(back_cut(pod_inner(clr), ZW), ZW - LID, keep=Keep.TOP)


TOP_SCREWS_X = (-14, 14)
FLOOR_SCREWS_X = (-14, 14)
FLOOR_TAB_DEPTH = 12.0


def lid():
    slab = lid_slab()
    # top tab: under the pod's top wall, screwed through it from above
    y0, y1 = POD_IN_TOP - TAB, POD_IN_TOP - LID_CLR
    z_in = (ZW - LID - y1 * S) / C
    top = box(-22, 22, y0, y1, z_in - 12, z_in + 10) & pod_inner(LID_CLR)
    top = back_cut(top, ZW)
    # floor tab: lies on the pod floor, screwed through the floor from below
    Y0, Y1 = POD_WALL + LID_CLR, POD_WALL + LID_CLR + TAB
    Zb0, Zb1 = ZW - LID - FLOOR_TAB_DEPTH, ZW - LID + 0.5
    floor = world_box_in_frame(-22, 22, Y0, Y1, Zb0, Zb1) & pod_inner(LID_CLR)
    part = slab + top + floor
    for x in TOP_SCREWS_X:
        part -= Pos(x, POD_IN_TOP - 2.5, z_in - 5) * Rot(90, 0, 0) * Cylinder(1.25, 9)
    for x in FLOOR_SCREWS_X:
        part -= world_cyl_y(1.25, x, (Zb0 + ZW - LID) / 2, Y0 - 1, Y1 - 0.5)
    # vents
    for i in range(5):
        Yw = 60 + i * 7
        part -= world_box_in_frame(-20, 20, Yw, Yw + 3, ZW - LID - 1, ZW + 1)
    return part


def world_box_in_frame(x0, x1, Y0, Y1, Z0, Z1):
    """A box given in desk coordinates (Y up, Z back), as a frame-coordinates solid."""
    return Rot(-TILT, 0, 0) * box(x0, x1, Y0, Y1, Z0, Z1)


def world_cyl_y(r, x, Z, Y0, Y1):
    return Rot(-TILT, 0, 0) * (Pos(x, (Y0 + Y1) / 2, Z) * Rot(90, 0, 0) * Cylinder(r, Y1 - Y0))


def back():
    plate = rrect(W, H, R_CORNER, 0, H / 2, Z_PLATE, PLATE)
    part = plate + pod_outer()
    part -= pod_inner()
    part -= lid_slab(0.0)
    try:
        part = chamfer(part.edges().filter_by(lambda e: abs(e.center().Z - Z_BACK) < 0.01
                                              and (abs(e.center().X) > POD_IN_X + POD_WALL + 1
                                                   or e.center().Y > POD_TOP + 1)), 1.0)
    except Exception as e:  # noqa: BLE001
        print("back chamfer skipped:", e)
    # screws into the bezel, countersunk from behind
    for x, y in SCREWS:
        part -= countersink(x, y, Z_BACK, +1)
    # cable from the panel into the pod, below the Pi
    part -= Pos(0, (WALL_BOT + 2 + PI_Y - 3) / 2, Z_PLATE - 1) * extrude(
        RectangleRounded(36, PI_Y - 3 - WALL_BOT - 2, 3), amount=PLATE + 1.01)
    # Pi standoffs
    for hx, hy in PI_HOLES:
        x, y = PI_X - hy, PI_Y + hx
        part += zcyl(3.0, x, y, Z_BACK - 0.01, PI_Z)
        part -= zcyl(1.1, x, y, PI_Z - 6, PI_Z + 1)
    # micro-USB power plug through the side wall (power edge of the Pi is at +X)
    cx, cy = PI_X, PI_Y + 10.6
    cz = PI_Z + 1.4 + 1.6
    py, pz = POWER_PLUG
    part -= Pos(POD_IN_X + POD_WALL / 2, cy, cz) * Rot(0, 90, 0) * extrude(
        RectangleRounded(pz, py, 2.5), amount=POD_WALL + 2, both=True)
    # vents: cool air in low on the left, warm air out high on both sides
    for side, ys in ((-1, (34, 40, 46)), (-1, (94, 100, 106)), (1, (94, 100, 106))):
        for y in ys:
            part -= Pos(side * (POD_IN_X + POD_WALL / 2), y, PI_Z + 9) * Rot(0, 90, 0) * extrude(
                RectangleRounded(14, 3, 1.4), amount=POD_WALL + 2, both=True)
    # lid screws: through the top wall and through the floor
    z_in = (ZW - LID - (POD_IN_TOP - LID_CLR) * S) / C
    for x in TOP_SCREWS_X:
        part -= Pos(x, POD_TOP, z_in - 5) * Rot(-90, 0, 0) * countersink(0, 0, 0, +1)
    Zb0 = ZW - LID - FLOOR_TAB_DEPTH
    for x in FLOOR_SCREWS_X:
        part -= Rot(-TILT, 0, 0) * (Pos(x, 0, (Zb0 + ZW - LID) / 2) * Rot(90, 0, 0)
                                    * countersink(0, 0, 0, +1))
    return desk_cut(part)


def fit_test():
    """Glass pocket only: 0.6 mm floor ring, 2 mm walls. The glass should drop in."""
    x, y0, y1 = GLASS_W / 2 + CLR, GLASS_Y0 - CLR, GLASS_Y0 + GLASS_H + CLR
    outer = box(-x - 2, x + 2, y0 - 2, y1 + 2, 0, 0.6 + POCKET)
    return outer - box(-x, x, y0, y1, 0.6, 5) - box(-x + 3, x - 3, y0 + 3, y1 - 3, -1, 5)


# --- mock-ups for the collision check and the renders ----------------------------------------------
def mock_glass():
    return box(-GLASS_W / 2, GLASS_W / 2, GLASS_Y0, GLASS_Y0 + GLASS_H, FRONT, FRONT + GLASS_T)


def mock_fpc():
    """Flex cable folded back behind the glass, with an adapter/extension connector at its end."""
    x0, x1 = -FPC_W / 2, FPC_W / 2
    bend = box(x0, x1, GLASS_Y0 - 3, GLASS_Y0, FRONT + 0.5, FRONT + GLASS_T + 2.5)
    run = box(x0, x1, GLASS_Y0 - 3, GLASS_Y0 + FPC_LEN - 4, FRONT + GLASS_T + 2.0,
              FRONT + GLASS_T + 2.5)
    adapter = box(-15, 15, GLASS_Y0 + FPC_LEN - 6, GLASS_Y0 + FPC_LEN + 12, FRONT + GLASS_T + 2.5,
                  FRONT + GLASS_T + 7.0)
    return bend + run + adapter


def mock_pi():
    parts = {k: pi_box(*v) for k, v in PI_PARTS.items()}
    for hx, hy in PI_HOLES:  # the standoffs touch the underside here, as they should
        parts["underside"] -= zcyl(3.1, PI_X - hy, PI_Y + hx, PI_Z - 5, PI_Z + 1)
    return parts


def mock_plug():
    py, pz = POWER_PLUG
    cy, cz = PI_Y + 10.6, PI_Z + 1.4 + 1.6
    return box(PI_X + 1.0, PI_X + 35, cy - 5, cy + 5, cz - 3.5, cz + 3.5)


def check(parts):
    ok = True
    mocks = {"glass": mock_glass(), "fpc": mock_fpc(), "plug": mock_plug(), **mock_pi()}
    for pn, p in parts.items():
        for mn, m in mocks.items():
            v = (p & m).volume
            if v > 0.05:
                print(f"COLLISION {pn} x {mn}: {v:.2f} mm3")
                ok = False
    names = list(parts)
    for i, a in enumerate(names):
        for b in names[i + 1:]:
            v = (parts[a] & parts[b]).volume
            if v > 0.05:
                print(f"COLLISION {a} x {b}: {v:.2f} mm3")
                ok = False
    # Everything must stay above the desk, and the bezel and the pod must stand on it.
    for pn, p in parts.items():
        lowest = min(v.Y for v in (Rot(TILT, 0, 0) * p).vertices())
        if lowest < -0.01:
            print(f"BELOW DESK {pn}: {lowest:.2f}")
            ok = False
    return ok


def drop_degenerate(path):
    """Remove zero-area triangles the mesher sometimes leaves where a fillet meets a cut."""
    import struct
    data = path.read_bytes()
    n = struct.unpack("<I", data[80:84])[0]
    keep = []
    for i in range(n):
        rec = data[84 + 50 * i: 134 + 50 * i]
        v = struct.unpack("<9f", rec[12:48])
        a, b, c = v[0:3], v[3:6], v[6:9]
        ab = [b[k] - a[k] for k in range(3)]
        ac = [c[k] - a[k] for k in range(3)]
        cr = (ab[1] * ac[2] - ab[2] * ac[1], ab[2] * ac[0] - ab[0] * ac[2], ab[0] * ac[1] - ab[1] * ac[0])
        if sum(x * x for x in cr) > 1e-10:
            keep.append(rec)
    path.write_bytes(data[:80] + struct.pack("<I", len(keep)) + b"".join(keep))


def main():
    parts = {"bezel": bezel(), "backer": backer(), "back": back(), "lid": lid()}
    print(f"tilt {TILT} deg, frame {W:.1f} x {H:.1f} mm, pod back at {ZW} mm "
          f"(footprint depth {ZW:.0f} mm), pod top {POD_TOP:.1f} mm")
    for n, p in parts.items():
        bb = p.bounding_box()
        print(f"{n:7s} {p.volume / 1000:6.1f} cm3  {bb.size.X:6.1f} x {bb.size.Y:6.1f} x {bb.size.Z:5.1f}")
    ok = check(parts)
    # Where the centre of mass sits over the footprint (PLA at ~50% effective fill, panel 45 g,
    # Pi with HAT 60 g). The footprint runs from the bezel's front edge (Z = 0) to the pod's back.
    mass = [(parts[k], 0.6) for k in parts] + [(mock_glass(), 2.5 * 0.9), (mock_pi()["board"], 2.0)]
    m = sum(s.volume * d for s, d in mass)
    zc = sum((Rot(TILT, 0, 0) * s).center().Z * s.volume * d for s, d in mass) / m
    print(f"weight ~{m / 1000:.0f} g, centre of mass {zc:.0f} mm behind the front edge "
          f"(footprint 0..{ZW:.0f} mm)")
    if "--check" in sys.argv:
        return 0 if ok else 1
    (OUT / "stl").mkdir(exist_ok=True)
    # print orientations: bezel face down; backer and back as modelled (front face down);
    # lid outer face down.
    out = {
        "bezel": parts["bezel"],
        "backer": parts["backer"],
        "back": parts["back"],
        "lid": Rot(180, 0, 0) * Rot(TILT, 0, 0) * parts["lid"],
        "fit_test": fit_test(),
    }
    for n, p in out.items():
        bb = p.bounding_box()
        p = Pos(-bb.center().X, -bb.center().Y, -bb.min.Z) * p
        export_stl(p, str(OUT / "stl" / f"{n}.stl"), tolerance=0.02, angular_tolerance=0.2)
        drop_degenerate(OUT / "stl" / f"{n}.stl")
    asm = [Rot(TILT, 0, 0) * parts[k] for k in ("bezel", "backer", "back", "lid")]
    export_step(Compound(asm), str(OUT / "case.step"))
    print("ok" if ok else "PROBLEMS FOUND")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
