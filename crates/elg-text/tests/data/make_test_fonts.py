#!/usr/bin/env python3
"""Makes the small fonts that the fallback tests draw with: squares for a few characters, and a font
with COLR/CPAL colour layers. They are made by this script and have no licence of their own to keep.

    python3 make_test_fonts.py            # writes Primary.ttf, Fallback.ttf and Colour.ttf here
"""

import os
import struct
import zlib

UPEM = 1000

# The side of the square of a glyph, 300 units unless it is here.
SIZES = {"layer2": 150}


def table(tag, data):
    return tag, data + b"\0" * (-len(data) % 4)


def square(size):
    """A simple glyph: a square of `size` units from x = 100, on the baseline."""
    points = [(100, 0), (100 + size, 0), (100 + size, size), (100, size)]
    out = struct.pack(">hhhhh", 1, 100, 0, 100 + size, size)
    out += struct.pack(">H", 3) + struct.pack(">H", 0)
    out += bytes([1] * 4)
    previous = (0, 0)
    xs, ys = b"", b""
    for x, y in points:
        xs += struct.pack(">h", x - previous[0])
        ys += struct.pack(">h", y - previous[1])
        previous = (x, y)
    out += xs + ys
    return out + b"\0" * (-len(out) % 4)


def variable_tables(glyph_count, extra_tuples=0):
    """fvar and gvar for a weight axis, 100 to 900 with 400 as the default, that grows glyph 1 (the
    square of 300 units) by 200 units at 900 and shrinks it by 100 at 100. `extra_tuples` more tuple
    variation tables, of no change, are in the data of glyph 1: with more than 32 tuples a glyph needs
    the heap to be read, as the glyphs of San Francisco do."""
    def fixed(value):
        return struct.pack(">i", value * 65536)

    axis = b"wght" + fixed(100) + fixed(400) + fixed(900) + struct.pack(">HH", 0, 256)
    fvar = struct.pack(">HHHHHHHH", 1, 0, 16, 2, 1, 20, 0, 8) + axis

    def deltas(values):
        # Words, for all eight points: the four corners and the four phantom points.
        return bytes([0x40 | 7]) + b"".join(struct.pack(">h", v) for v in values + [0] * 4)

    def tuple_data(dx, dy):
        return b"\x00" + deltas(dx) + deltas(dy)

    grow = tuple_data([0, 200, 200, 0], [0, 0, 200, 200])
    shrink = tuple_data([0, -100, -100, 0], [0, 0, -100, -100])
    headers = struct.pack(">HHH", len(grow), 0xA000, 0x4000)
    headers += struct.pack(">HHH", len(shrink), 0xA000, 0xC000)
    nothing = tuple_data([0, 0, 0, 0], [0, 0, 0, 0])
    for _ in range(extra_tuples):
        headers += struct.pack(">HHH", len(nothing), 0xA000, 0x4000)
    variation = struct.pack(">HH", 2 + extra_tuples, 4 + len(headers)) + headers + grow + shrink
    variation += nothing * extra_tuples
    variation += b"\0" * (len(variation) % 2)

    # Short offsets, in units of two bytes: only glyph 1 has data.
    offsets = [0, 0] + [len(variation) // 2] * (glyph_count - 1)
    array = 20 + 2 * (glyph_count + 1)
    gvar = struct.pack(">HHHHIHHI", 1, 0, 1, 0, array, glyph_count, 0, array)
    gvar += b"".join(struct.pack(">H", o) for o in offsets) + variation

    return [table(b"fvar", fvar), table(b"gvar", gvar)]


# COLR version 1: paints are tuples, a glyph that is filled with a paint is ("glyph", id, paint). The
# paints that have no children: ("solid", palette index, alpha), ("linear", stops, (x0, y0, x1, y1,
# x2, y2)), ("radial", stops, (x0, y0, r0, x1, y1, r1)) and ("sweep", stops); `stops` are
# (offset, palette index, alpha). Palette index 0xFFFF is the colour of the text. Around them:
# ("translate", dx, dy, paint) and ("layers", first layer index, count).
def f2dot14(value):
    return struct.pack(">h", int(round(value * 16384)))


def color_line(stops):
    out = struct.pack(">BH", 0, len(stops))
    for offset, index, alpha in stops:
        out += f2dot14(offset) + struct.pack(">H", index) + f2dot14(alpha)
    return out


def offset24(value):
    return struct.pack(">I", value)[1:]


def paint_table(paint):
    kind = paint[0]
    if kind == "solid":
        return struct.pack(">BH", 2, paint[1]) + f2dot14(paint[2])
    if kind == "layers":
        return struct.pack(">BBI", 1, paint[2], paint[1])
    if kind in ("linear", "radial", "sweep"):
        line = color_line(paint[1])
        if kind == "linear":
            head = struct.pack(">B", 4) + offset24(16) + struct.pack(">6h", *paint[2])
        elif kind == "radial":
            x0, y0, r0, x1, y1, r1 = paint[2]
            head = struct.pack(">B", 6) + offset24(16) + struct.pack(">hhHhhH", x0, y0, r0, x1, y1, r1)
        else:
            head = struct.pack(">B", 8) + offset24(12) + struct.pack(">hh", 150, 150) + f2dot14(0) + f2dot14(0.5)
        return head + line
    if kind == "glyph":
        child = paint_table(paint[2])
        return struct.pack(">B", 10) + offset24(6) + struct.pack(">H", paint[1]) + child
    if kind == "translate":
        child = paint_table(paint[3])
        return struct.pack(">B", 14) + offset24(8) + struct.pack(">hh", paint[1], paint[2]) + child
    raise ValueError(kind)


def colr_v1(bases, layers, palette):
    """The COLR and CPAL tables: `bases` is {glyph: paint}, `layers` a list of paints."""
    base_tables, base_offsets, at = [], [], 4 + 6 * len(bases)
    for glyph, paint in sorted(bases.items()):
        data = paint_table(paint)
        base_offsets.append((glyph, at))
        base_tables.append(data)
        at += len(data)
    base_list = struct.pack(">I", len(bases))
    for glyph, offset in base_offsets:
        base_list += struct.pack(">HI", glyph, offset)
    base_list += b"".join(base_tables)

    layer_tables, layer_offsets, at = [], [], 4 + 4 * len(layers)
    for paint in layers:
        data = paint_table(paint)
        layer_offsets.append(at)
        layer_tables.append(data)
        at += len(data)
    layer_list = struct.pack(">I", len(layers)) + b"".join(struct.pack(">I", o) for o in layer_offsets)
    layer_list += b"".join(layer_tables)

    header_size = 34
    colr = struct.pack(">HHIIHIIIII", 1, 0, 0, 0, 0, header_size, header_size + len(base_list), 0, 0, 0)
    colr += base_list + layer_list
    records = b"".join(struct.pack(">BBBB", b, g, r, a) for r, g, b, a in palette)
    cpal = struct.pack(">HHHHIH", 0, len(palette), 1, len(palette), 14, 0) + records
    return [table(b"COLR", colr), table(b"CPAL", cpal)]


def png(width, height, pixel):
    """A PNG of `width` by `height` pixels; `pixel(x, y)` is (r, g, b, a)."""
    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    rows = b"".join(b"\0" + b"".join(bytes(pixel(x, y)) for x in range(width)) for y in range(height))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def sbix_table(glyph_count, pictures, ppem):
    """`pictures` is {glyph: (origin x, origin y, png bytes)}, in one strike of `ppem`."""
    records, offsets, at = b"", [], 4 + 4 * (glyph_count + 1)
    for glyph in range(glyph_count):
        offsets.append(at)
        if glyph in pictures:
            x, y, data = pictures[glyph]
            record = struct.pack(">hh4s", x, y, b"png ") + data
            records += record
            at += len(record)
    offsets.append(at)
    strike = struct.pack(">HH", ppem, 72) + b"".join(struct.pack(">I", o) for o in offsets) + records
    return table(b"sbix", struct.pack(">HHII", 1, 1, 1, 12) + strike)


def build(glyph_names, cmap, colour=None, notdef_size=500, variable=False, colr1=None, sbix=None):
    """`glyph_names` after .notdef; `cmap` maps code points to indices in that list (1-based);
    `colour` maps a glyph index to its layers [(glyph index, (r, g, b, a))]."""
    count = len(glyph_names) + 1
    outlines = [square(notdef_size)]
    advances = [600]
    for name in glyph_names:
        if name == "empty":
            outlines.append(b"")
            advances.append(0)
        elif name.startswith("pic"):
            # A glyph that is only a picture: no outline, and room to draw it in.
            outlines.append(b"")
            advances.append(1000)
        else:
            outlines.append(square(SIZES.get(name, 300)))
            advances.append(600)

    glyf, loca = b"", b""
    for outline in outlines:
        loca += struct.pack(">I", len(glyf))
        glyf += outline
    loca += struct.pack(">I", len(glyf))

    head = struct.pack(">IIIIHHqqhhhhHHhhh", 0x00010000, 0x00010000, 0, 0x5F0F3CF5, 0, UPEM,
                       0, 0, 0, 0, 800, 800, 0, 8, 2, 1, 0)
    hhea = struct.pack(">IhhhHhhhhhhhhhhhH", 0x00010000, 800, -200, 0, 800, 0, 0, 800, 1, 0, 0,
                       0, 0, 0, 0, 0, count)
    maxp = struct.pack(">IHHHHHHHHHHHHHH", 0x00010000, count, 4, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0)
    hmtx = b"".join(struct.pack(">Hh", a, 0) for a in advances)

    groups = sorted(cmap.items())
    cmap_data = struct.pack(">HH", 0, 1) + struct.pack(">HHI", 3, 10, 12)
    sub = struct.pack(">HHIII", 12, 0, 16 + 12 * len(groups), 0, len(groups))
    for code, glyph in groups:
        sub += struct.pack(">III", code, code, glyph)
    cmap_data += sub

    tables = [
        table(b"cmap", cmap_data),
        table(b"glyf", glyf),
        table(b"head", head),
        table(b"hhea", hhea),
        table(b"hmtx", hmtx),
        table(b"loca", loca),
        table(b"maxp", maxp),
    ]

    if variable:
        tables.extend(variable_tables(count, 0 if variable is True else variable))

    if colr1:
        tables.extend(colr_v1(*colr1))

    if sbix:
        tables.append(sbix_table(count, *sbix))

    if colour:
        palette, layers, bases = [], b"", b""
        layer_count = 0
        for base, base_layers in sorted(colour.items()):
            bases += struct.pack(">HHH", base, layer_count, len(base_layers))
            for glyph, rgba in base_layers:
                if rgba is None:
                    # The colour of the text.
                    layers += struct.pack(">HH", glyph, 0xFFFF)
                    layer_count += 1
                    continue
                if rgba not in palette:
                    palette.append(rgba)
                layers += struct.pack(">HH", glyph, palette.index(rgba))
                layer_count += 1
        header = struct.pack(">HHIIH", 0, len(colour), 14, 14 + len(bases), layer_count)
        tables.append(table(b"COLR", header + bases + layers))
        records = b"".join(struct.pack(">BBBB", b, g, r, a) for r, g, b, a in palette)
        cpal = struct.pack(">HHHHIH", 0, len(palette), 1, len(palette), 14, 0)
        tables.append(table(b"CPAL", cpal + records))

    tables.sort()
    directory = struct.pack(">IHHHH", 0x00010000, len(tables), 0, 0, 0)
    offset = 12 + 16 * len(tables)
    body = b""
    for tag, data in tables:
        directory += tag + struct.pack(">III", 0, offset + len(body), len(data))
        body += data
    return directory + body


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    fonts = {
        # Latin letters and a plain heart.
        "Primary.ttf": build(["a", "b", "space", "heart"],
                             {0x61: 1, 0x62: 2, 0x20: 3, 0x2764: 4}),
        # What the primary has not: c, d, a CJK character and a plain face.
        "Fallback.ttf": build(["c", "d", "cjk", "face"],
                              {0x63: 1, 0x64: 2, 0x4E2D: 3, 0x1F600: 4}),
        # Colour: the face in two layers, the heart in two (one in the colour of the text), and a selector with no glyph.
        "Colour.ttf": build(
            ["layer1", "layer2", "face", "heart", "empty"],
            {0x1F600: 3, 0x2764: 4, 0xFE0F: 5},
            colour={3: [(1, (255, 200, 0, 255)), (2, (0, 0, 0, 255))],
                    4: [(1, (255, 0, 0, 255)), (2, None)]},
        ),
        # COLR version 1, one glyph for each kind of paint; 1 and 2 are squares of 300 and 150 units.
        "Colour1.ttf": build(
            ["layer1", "layer2"] + [f"base{i}" for i in range(1, 9)],
            {0x1F600 + i: 2 + i for i in range(1, 9)},
            colr1=(
                {
                    # An alpha on a colour of the palette; and on the colour of the text.
                    3: ("glyph", 1, ("solid", 0, 0.5)),
                    4: ("glyph", 1, ("solid", 0xFFFF, 0.5)),
                    # Moved: a path.
                    5: ("translate", 100, 100, ("glyph", 1, ("solid", 1, 1.0))),
                    # Gradients, and the sweep that is drawn as the mean of its stops.
                    6: ("glyph", 1, ("linear", [(0.0, 1, 1.0), (1.0, 2, 1.0)], (100, 0, 400, 0, 100, 300))),
                    7: ("glyph", 1, ("radial", [(0.0, 0, 1.0), (1.0, 3, 1.0)], (200, 150, 0, 250, 150, 200))),
                    8: ("glyph", 1, ("sweep", [(0.0, 1, 1.0), (1.0, 2, 1.0)])),
                    # Layers of the list: the yellow square and the small black one in front.
                    9: ("layers", 0, 2),
                    10: ("glyph", 1, ("linear", [(0.0, 0, 1.0), (1.0, 0xFFFF, 1.0)], (100, 0, 400, 0, 100, 300))),
                },
                [("glyph", 1, ("solid", 0, 1.0)), ("glyph", 2, ("solid", 3, 1.0))],
                # yellow, red, blue, black
                [(255, 200, 0, 255), (255, 0, 0, 255), (0, 0, 255, 255), (0, 0, 0, 255)],
            ),
        ),
        # Pictures: glyph 1 is 16 by 8 pixels, red on the left and blue on the right, at 16 pixels to
        # the em, with its lower left corner 2 pixels right of the pen and 1 above the baseline.
        "Bitmap.ttf": build(
            ["pic"],
            {0x1F600: 1},
            sbix=({1: (2, 1, png(16, 8, lambda x, y: (255, 0, 0, 255) if x < 8 else (0, 0, 255, 255)))}, 16),
        ),
        # Three hundred glyphs of pictures, for what is kept of them.
        "Bitmaps.ttf": build(
            [f"pic{i}" for i in range(300)],
            {0xE000 + i: 1 + i for i in range(300)},
            sbix=({1 + i: (0, 0, png(4, 4, lambda x, y: (i % 256, 0, 0, 255))) for i in range(300)}, 16),
        ),
        # The square of `a` grows with the weight: 300 units at 400, 500 at 900, 200 at 100.
        "Variable.ttf": build(["a", "b"], {0x61: 1, 0x62: 2}, variable=True),
        # The same with 40 tuple variation tables for `a`, which `ttf-parser` reads only with its
        # `gvar-alloc` feature, since it keeps up to 32 tuples on the stack.
        "VariableManyTuples.ttf": build(["a", "b"], {0x61: 1, 0x62: 2}, variable=38),
    }
    for name, data in fonts.items():
        with open(os.path.join(here, name), "wb") as out:
            out.write(data)


if __name__ == "__main__":
    main()
