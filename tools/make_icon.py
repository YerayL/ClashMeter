"""Build the Windows application and notification-area icon (standard library)."""

from math import hypot
from pathlib import Path
from struct import pack
import zlib


def pixels(size):
    # Draw two rounded arrows on a 16-unit grid. Sample each physical icon
    # individually so thin stems remain legible at notification-area sizes.
    samples = 8 if size <= 48 else 3
    scale = 16 / size / samples
    stroke = 1 if size <= 20 else .94
    count = samples ** 2
    for y in range(size):
        line = bytearray()
        for x in range(size):
            cover = ink = 0
            for sy in range(samples):
                v = (samples*y + sy + .5)*scale
                dy = max(abs(v - 8) - 4, 0)
                for sx in range(samples):
                    u = (samples*x + sx + .5)*scale
                    dx = max(abs(u - 8) - 4, 0)
                    if dx*dx + dy*dy > 16:
                        continue
                    cover += 1
                    # Mirror the left arrow through the centre to draw its pair.
                    a, b = (u, v) if u < 8 else (16-u, 16-v)
                    a = abs(a - 5)
                    b -= 3.6
                    if a <= stroke and 0 <= b <= 8.5 or hypot(a, b - 8.5) <= stroke:
                        ink += 1
                    else:
                        t = min(2.4, max(0, (a + b) / 2))
                        if hypot(a - t, b - t) <= stroke:
                            ink += 1
            grad = (.35 * (x+.5) + .65 * (y+.5)) / size
            rgb = (0, 146 - 65*grad, 132 - 50*grad)
            line.extend(round(c + (255-c)*ink/max(1, cover)) for c in rgb)
            line.append(round(255*cover/count))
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
    if size >= 128:
        return png(size, rows)
    # Store smaller sizes as 32-bit DIBs for Tk and the Windows shell.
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
    sizes = (16, 20, 24, 28, 32, 40, 48, 64, 128, 256)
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
    build(Path(__file__).resolve().parents[1] / 'icon.ico')
