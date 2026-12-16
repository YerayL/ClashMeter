"""Build the Windows application and notification-area icon (standard library)."""

from math import ceil, hypot
from pathlib import Path
from struct import pack
import zlib


# A swept arrow with a diagonal cut at the tail. Coordinates are on a
# 16-unit grid. The third number trims each corner for a quadratic fillet.
ARROW = [
    (5.54, -0.36, 1.48),
    (-0.55, 7.20, 1.82),
    (2.88, 6.06, 0.44),
    (1.23, 14.70, 1.40),
    (5.18, 11.45, 0.56),
    (6.28, 6.06, 0.44),
    (9.70, 7.20, 1.65),
]


def outline(size):
    points = ARROW.copy()
    if size < 64:
        # Align the arrow tip with a pixel centre. The tilted shaft and the
        # space between the arrows keep their original positions.
        x, y, radius = points[0]
        tip = 5.44 * size / 16
        shift = (int(tip) + .5 - tip) * 16 / size
        points[0] = (x + shift, y - .10 * 16 / size, radius)
    for i, (x, y, radius) in enumerate(points):
        def trim(point):
            dx, dy = point[0] - x, point[1] - y
            scale = radius / hypot(dx, dy)
            return x + dx * scale, y + dy * scale

        ax, ay = trim(points[i - 1])
        bx, by = trim(points[(i + 1) % len(points)])
        for step in range(17):
            t = step / 16
            u = 1 - t
            yield (u*u*ax + 2*t*u*x + t*t*bx, u*u*ay + 2*t*u*y + t*t*by)


def coverage(size):
    # Integrate the silhouette and the angled fold separately. Rendering
    # every resolution directly keeps the two arrows distinct even at 16 px.
    samples = 16 if size < 64 else 6
    scale = 16 / (size * samples)
    path = list(outline(size))
    edges = list(zip(path, path[1:] + path[:1]))
    body = [0] * (size * size)
    shade = body.copy()
    for row in range(size * samples):
        y = (row + .5) * scale
        cuts = sorted(
            x0 + (x1-x0) * (y-y0) / (y1-y0)
            for (x0, y0), (x1, y1) in edges if (y0 <= y) != (y1 <= y)
        )
        fold = (5.47 - .193*y) / scale
        for left, right in zip(cuts[::2], cuts[1::2]):
            for col in range(ceil(left/scale - .5), ceil(right/scale - .5)):
                index = (row // samples) * size + col // samples
                body[index] += 1
                shade[index] += col + .5 > fold
    return body, shade, samples**2


def blend(a, b, t):
    t = min(1, max(0, t))
    return tuple(x + (y-x)*t for x, y in zip(a, b))


def pixels(size):
    body, shade, count = coverage(size)
    for y in range(size):
        line = bytearray()
        for x in range(size):
            # A half-turn creates the downlink. Keep the light source fixed.
            index = y*size + x
            reverse = -1 - index
            area = body[index] + body[reverse]
            if not area:
                line.extend(b'\0\0\0\0')
                continue
            depth = (shade[index] + body[reverse] - shade[reverse]) / area
            z = (.10*x + .90*y + .5) * 16 / size
            amber = blend((255, 202, 29), (255, 109, 0), z/5)
            bright = blend(amber, (231, 52, 7), (z-5)/8.5)
            dark = blend((255, 128, 0), (183, 44, 9), z/12)
            alpha = area / count
            if size < 64:
                # Narrow the antialiased edge at native taskbar sizes. A
                # small coverage bias keeps tips and diagonal cuts visible.
                strength = min(1, 30 / size)
                alpha = min(1, max(0, (alpha - .46) * (1 + .60*strength) + .46 + .04*strength))
                depth = min(1, max(0, (depth - .5) * (1 + .45*strength) + .5))
                bright = blend(bright, (255, 139, 4), .10 * strength)
                dark = blend(dark, (159, 30, 4), .17 * strength)
            if not alpha:
                line.extend(b'\0\0\0\0')
                continue
            line.extend(round(c) for c in blend(bright, dark, .13 + .43*depth))
            line.append(round(255 * alpha))
        yield bytes(line)


def png(size, rows):
    def chunk(tag, data):
        return pack('>I', len(data)) + tag + data + pack('>I', zlib.crc32(tag + data))
    return (b'\x89PNG\r\n\x1a\n' +
            chunk(b'IHDR', pack('>IIBBBBB', size, size, 8, 6, 0, 0, 0)) +
            chunk(b'IDAT', zlib.compress(b''.join(b'\0'+row for row in rows), 9)) +
            chunk(b'IEND', b''))


def image(size):
    rows = list(pixels(size))
    # Keep the original 64px DIB intact. Store the extra high-DPI sizes as
    # compressed PNG resources to keep the executable compact.
    if size > 48 and size != 64:
        return png(size, rows)
    # Store smaller sizes as 32-bit DIBs for the Windows shell.
    header = pack('<IiiHHIIiiII', 40, size, 2*size, 1, 32, 0, 4*size*size, 0, 0, 0, 0)
    bgra, mask = bytearray(), bytearray()
    for row in reversed(rows):
        bits = bytearray((size+31)//32*4)
        for x in range(size):
            r,g,b,a = row[x*4:x*4+4]
            bgra.extend((b,g,r,a))
            if not a:
                bits[x//8] |= 128 >> (x%8)
        mask.extend(bits)
    return header + bgra + mask


def build(path):
    # Common Windows 16/24/32 px icons at 100%, 125%, 150%, 175%, 200%,
    # 225%, 250%, and 300% scaling. Avoid shell downsampling at these sizes.
    sizes = (16, 20, 24, 28, 30, 32, 36, 40, 42, 48, 54, 56, 60, 64, 72, 80, 96, 128, 256)
    directory = bytearray(pack('<HHH', 0, 1, len(sizes)))
    start = 6 + 16*len(sizes)
    body = bytearray()
    for size in sizes:
        data = image(size)
        directory.extend(pack('<BBBBHHII', size % 256, size % 256, 0, 0,
                              1, 32, len(data), start+len(body)))
        body.extend(data)
    path.write_bytes(directory + body)


if __name__ == '__main__':
    root = Path(__file__).resolve().parents[1]
    build(root / 'icon.ico')
    (root / 'assets').mkdir(exist_ok=True)
    preview = root / 'assets' / 'icon.png'
    data = image(128)
    if not preview.exists() or preview.read_bytes() != data:
        preview.write_bytes(data)
