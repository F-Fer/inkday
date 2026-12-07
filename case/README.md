# Desk case

A 3D-printable case for the Waveshare 7.5" e-Paper V1 raw panel (640×384) and a Raspberry Pi 3B
with the Waveshare Universal e-Paper Driver HAT. The frame leans back 15°. Behind it a wedge-shaped
pod holds the Pi and doubles as the stand. The power cable leaves from the side of the pod.

![Case, front and back](preview.png)

About 189 × 130 mm from the front and 68 mm deep on the desk. It weighs about 160 g with the
electronics inside.

## Parts

All parts print without supports, in the orientation of the STL files in [`stl/`](stl/).

| File | What it is | Notes |
| --- | --- | --- |
| `fit_test.stl` | a thin ring the size of the glass pocket | print first (about 15 min): the panel should drop in without force |
| `bezel.stl` | front frame with the window | face down; a textured sheet gives a nice front |
| `backer.stl` | ring that holds the glass from behind | |
| `back.stl` | back plate with the pod for the Pi | about 54 mm tall |
| `lid.stl` | closes the pod | |

Suggested settings are PLA or PETG, 0.2 mm layers, 3 walls and 15–20 % infill. A dark filament
for the bezel makes the paper look brighter.

Hardware, all screws self-tapping into the printed holes:

- 6× M3×8 countersunk: back plate to bezel
- 4× M3×8 countersunk: lid, two from above and two from below
- 4× M2.5×6: Pi to its standoffs

## Assembly

![Exploded view](exploded.png)

1. Lay the bezel face down. Put the panel in face down, with its flex cable at the bottom (the
   wider part of the frame). Fold the flex cable gently back over the glass, without creasing it,
   and connect the extension cable to it.
2. Put the backer ring on top. Its gap goes over the flex cable.
3. Screw the Pi, with the HAT on it, onto the standoffs inside the pod. The microSD end goes down
   and the power socket faces the hole in the side wall.
4. Pass the extension cable through the slot below the Pi and plug it into the HAT.
5. Screw the back onto the bezel. Tighten gently: the glass is only held, never clamped.
6. Slide the lid in from behind and screw it on.
7. Plug the power supply in through the side.

![Section through the middle](section.png)

Good to know:

- The microSD card and the HAT's switches can only be reached with the lid off and the Pi
  unscrewed.
- If the panel rattles, add a strip of thin foam tape to the backer ring.

## Changing the design

[`case.py`](case.py) generates the case with [build123d](https://github.com/gumyr/build123d):

```sh
pip install build123d
python3 case.py          # writes stl/*.stl and case.step
python3 case.py --check  # only checks for collisions
```

All dimensions are parameters at the top of the file, for example the tilt, the frame width and
the clearances. The script also models the panel, the flex cable, the Pi and the power plug, and
refuses to finish if any of them collides with the case or ends up below the desk.
[`case.step`](case.step) is the assembly for other CAD programs.
