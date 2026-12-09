#!/usr/bin/env python3
"""Turn a Mednafen recording into an oracle capture directory.

NES usage: mednafen_capture.py <outdir> <frames> [--rom ROM.nes] [--region PAL|NTSC]

Reads <outdir>/frames.raw (ffmpeg's raw rgb24 output: 256x224 NTSC or 256x240
PAL, three bytes per pixel) and writes:

  frame.raw.rgbseq  the first <frames> frames, 256x224x3 each
  trace.txt         "frame <n> <fnv1a>" per frame, hashing the RGB bytes
  info.txt          region, frame range, source

The capture is kept in RGB rather than palette indices on purpose.  Mednafen
has no scripting interface and hides palette RAM, so the ten blacks and two
whites of its NES palette are indistinguishable in the output; converting to
indices would invent a choice.  mesen_compare.py --reference-format rgb maps
the engines' indices through --engine-palette and compares colours, which is
exact for every colour Mednafen can actually distinguish.

SNES usage: mednafen_capture.py <outdir> <frames> --system snes \
    --geometry 512x448 [--region PAL|NTSC]

Mednafen's SNES module records at its own lcm dimensions, which are exactly
twice the displayed picture: 512x448 NTSC and 512x478 PAL.  qtrecord expands
the 256x224/256x239 DisplayRect by duplicating every pixel horizontally in
DecodeLine and every line vertically in WriteFrame.  The converter asks the
shell for the recorded geometry, divides it by two, verifies that every 2x2
block really is uniform, and writes the native picture; info.txt records both
geometries and the verification result.  A hires mode has real 512-wide
detail, so the 2x2 test fails there and that is reported rather than hidden.
"""

import os
import sys

WIDTH = 256
HEIGHT = 224          # NTSC; PAL records 240 rows, see --geometry
PIXELS = WIDTH * HEIGHT
STRIDE = PIXELS * 3

FNV_OFFSET = 0xCBF29CE484222325
FNV_PRIME = 0x100000001B3
MASK64 = (1 << 64) - 1


def fnv1a(data):
    value = FNV_OFFSET
    for byte in data:
        value = ((value ^ byte) * FNV_PRIME) & MASK64
    return value


def detect_region(data):
    """iNES/NES 2.0 timing bits, the same rule rerun_index.py uses."""
    if len(data) < 16 or data[:4] != b'NES\x1a':
        return 'NTSC'
    if data[7] & 0x08:  # NES 2.0
        return 'PAL' if (data[12] & 0x03) == 1 else 'NTSC'
    return 'PAL' if data[9] & 0x01 else 'NTSC'


# SNES header candidates: (file offset, low nibble of the map-mode byte).
# The country byte is at +0x19, which is CPU $00:FFD9 for LoROM/HiROM and
# $40:FFD9 for the extended maps.
SNES_HEADERS = (
    (0x0000_7FC0, 0x20),   # LoROM
    (0x0000_FFC0, 0x21),   # HiROM
    (0x0040_7FC0, 0x22),   # ExLoROM
    (0x0040_FFC0, 0x25),   # ExHiROM
)
SNES_HEADER_SIZE = 0x40
SNES_MIN_HEADER_SCORE = 5
# Same set as unko-snes' region_for_country: Europe and its national variants,
# China, Australia and Russia are 50 Hz; Korea, Brazil (PAL-M is 60 Hz) and the
# Americas are 60 Hz.
SNES_PAL_COUNTRIES = frozenset(
    (2, 3, 4, 5, 6, 7, 8, 9, 0x0B, 0x0C, 0x0E, 0x0F, 0x10)
)


def strip_copier_header(data):
    """Drop the 512-byte SMC/SWC copier header, the same rule run.py uses."""
    if len(data) >= 512 and len(data) % 1024 == 512:
        return data[512:]
    return data


def _snes_header_score(header, map_mode_low):
    checksum = header[0x1E] | (header[0x1F] << 8)
    complement = header[0x1C] | (header[0x1D] << 8)
    reset = header[0x3C] | (header[0x3D] << 8)
    map_mode = header[0x15]
    score = 0
    if checksum ^ complement == 0xFFFF:
        score += 8
    if reset >= 0x8000:
        score += 2
    if map_mode & 0x0F == map_mode_low:
        score += 4
    if map_mode & 0xE0 == 0x20:
        score += 1
    title = header[:21]
    end = title.find(b'\0')
    end = len(title) if end < 0 else end
    if end > 0 and all(0x20 <= byte != 0x7F for byte in title[:end]):
        score += 1
    return score


def detect_snes_region(data):
    """PAL/NTSC from the cartridge header country byte.

    Mirrors the LoROM/HiROM/ExLoROM/ExHiROM header scoring in
    crates/unko-snes/src/rom.rs; a header that fails validation falls back to
    whichever standard header holds a known country code.
    """
    data = strip_copier_header(data)
    best = None
    for offset, map_mode_low in SNES_HEADERS:
        if offset + SNES_HEADER_SIZE > len(data):
            continue
        header = data[offset:offset + SNES_HEADER_SIZE]
        score = _snes_header_score(header, map_mode_low)
        if best is None or score > best[0]:
            best = (score, offset)
    if best is not None and best[0] >= SNES_MIN_HEADER_SCORE:
        country = data[best[1] + 0x19]
    else:
        # Fall back to a known country byte at either standard header, so a
        # homebrew or badly checksummed image still gets the right timing.
        candidates = [data[0x7FD9]] if len(data) > 0x7FD9 else []
        if len(data) > 0xFFD9:
            candidates.append(data[0xFFD9])
        country = next((code for code in candidates if code <= 0x10),
                       0xFF if best is None else data[best[1] + 0x19])
    return 'PAL' if country in SNES_PAL_COUNTRIES else 'NTSC'


def decimate_snes_frame(frame, width, height):
    """Recover the 256x224/256x239 picture from a 2x-doubled recording.

    Returns (native_bytes, mismatched_blocks).  A non-zero count means the
    recording was not a pixel-doubled 256-wide picture (a real 512-wide hires
    mode), and the top-left pixel of each block was kept.
    """
    if width % 2 or height % 2:
        raise ValueError('recording geometry %dx%d is not 2x a whole picture'
                         % (width, height))
    out_width, out_height = width // 2, height // 2
    row_bytes = width * 3
    native = bytearray(out_width * out_height * 3)
    mismatched = 0
    for y in range(out_height):
        top = frame[(2 * y) * row_bytes:(2 * y + 1) * row_bytes]
        bottom = frame[(2 * y + 1) * row_bytes:(2 * y + 2) * row_bytes]
        left_top = b''.join(top[i:i + 3] for i in range(0, row_bytes, 6))
        right_top = b''.join(top[i:i + 3] for i in range(3, row_bytes, 6))
        left_bottom = b''.join(bottom[i:i + 3] for i in range(0, row_bytes, 6))
        right_bottom = b''.join(bottom[i:i + 3] for i in range(3, row_bytes, 6))
        if not (left_top == right_top == left_bottom == right_bottom):
            for x in range(out_width):
                a = left_top[3 * x:3 * x + 3]
                if not (a == right_top[3 * x:3 * x + 3] ==
                        left_bottom[3 * x:3 * x + 3] ==
                        right_bottom[3 * x:3 * x + 3]):
                    mismatched += 1
        start = y * out_width * 3
        native[start:start + out_width * 3] = left_top
    return bytes(native), mismatched


def convert_snes(raw_path, wanted, outdir, region='', geometry=(512, 448)):
    width, height = geometry
    if width <= 0 or height <= 0 or width % 2 or height % 2:
        raise ValueError('recording geometry %dx%d is not 2x a whole picture'
                         % (width, height))
    stride = width * height * 3
    native_width, native_height = width // 2, height // 2
    with open(raw_path, 'rb') as handle:
        raw = handle.read()
    available = len(raw) // stride
    if available < wanted:
        raise ValueError('%s holds %d frames, %d requested'
                         % (raw_path, available, wanted))
    mismatched = 0
    with open(os.path.join(outdir, 'frame.raw.rgbseq'), 'wb') as frames, \
            open(os.path.join(outdir, 'trace.txt'), 'w', encoding='ascii') as trace:
        trace.write('# unko trace v1\n')
        trace.write('core mednafen\n')
        trace.write('frames %d\n' % wanted)
        for number in range(wanted):
            recorded = raw[number * stride:(number + 1) * stride]
            native, count = decimate_snes_frame(recorded, width, height)
            mismatched += count
            frames.write(native)
            trace.write('frame %d %016x\n' % (number, fnv1a(native)))
    with open(os.path.join(outdir, 'info.txt'), 'w', encoding='ascii') as handle:
        if region:
            handle.write('region=%s\n' % region)
        handle.write('source=mednafen\n')
        handle.write('system=snes\n')
        handle.write('geometry=%dx%d\n' % (native_width, native_height))
        handle.write('recorded_geometry=%dx%d\n' % (width, height))
        handle.write('doubling=%s\n'
                     % ('exact' if mismatched == 0
                        else 'nonuniform:%d' % mismatched))
        # The SNES picture is the whole rendered frame; unlike the NES module
        # there is no 240-line canvas with overscan rows removed.
        handle.write('screen_top=0\n')
        handle.write('frames=%d\n' % wanted)
        handle.write('first_frame=0\n')
        handle.write('last_frame=%d\n' % (wanted - 1))
    return wanted, mismatched


def convert(raw_path, wanted, outdir, region='', height=HEIGHT):
    stride = WIDTH * height * 3
    with open(raw_path, 'rb') as handle:
        raw = handle.read()
    available = len(raw) // stride
    if available < wanted:
        raise ValueError('%s holds %d frames, %d requested'
                         % (raw_path, available, wanted))
    raw = raw[:wanted * stride]

    with open(os.path.join(outdir, 'frame.raw.rgbseq'), 'wb') as handle:
        handle.write(raw)
    with open(os.path.join(outdir, 'trace.txt'), 'w', encoding='ascii') as handle:
        handle.write('# unko trace v1\n')
        handle.write('core mednafen\n')
        handle.write('frames %d\n' % wanted)
        for number in range(wanted):
            chunk = raw[number * stride:(number + 1) * stride]
            handle.write('frame %d %016x\n' % (number, fnv1a(chunk)))
    with open(os.path.join(outdir, 'info.txt'), 'w', encoding='ascii') as handle:
        if region:
            handle.write('region=%s\n' % region)
        handle.write('source=mednafen\n')
        handle.write('geometry=%dx%d\n' % (WIDTH, height))
        # Mednafen crops the NES overscan: NTSC 224 rows are screen rows 8..231,
        # PAL 240 rows are the full screen 0..239.
        top = 8 if height == 224 else 0
        handle.write('screen_top=%d\n' % top)
        handle.write('frames=%d\n' % wanted)
        handle.write('first_frame=0\n')
        handle.write('last_frame=%d\n' % (wanted - 1))
    return wanted


def main(argv):
    system = 'nes'
    if '--system' in argv:
        index = argv.index('--system')
        if index + 1 >= len(argv):
            print('mednafen: --system needs nes or snes', file=sys.stderr)
            return 2
        system = argv[index + 1]
        if system not in ('nes', 'snes'):
            print('mednafen: --system must be nes or snes', file=sys.stderr)
            return 2
        argv = argv[:index] + argv[index + 2:]
    if '--snes-region' in argv:
        index = argv.index('--snes-region')
        if index + 1 >= len(argv):
            print('mednafen: --snes-region needs a ROM path', file=sys.stderr)
            return 2
        try:
            with open(argv[index + 1], 'rb') as handle:
                print(detect_snes_region(handle.read()))
        except OSError as error:
            print('mednafen: %s' % error, file=sys.stderr)
            return 1
        return 0

    region = ''
    explicit_region = ''
    height = HEIGHT
    geometry = None
    if '--region' in argv:
        index = argv.index('--region')
        if index + 1 >= len(argv):
            print('mednafen: --region needs PAL or NTSC', file=sys.stderr)
            return 2
        explicit_region = argv[index + 1]
        if explicit_region not in ('PAL', 'NTSC', 'DENDY'):
            print('mednafen: --region must be PAL, NTSC or DENDY', file=sys.stderr)
            return 2
        argv = argv[:index] + argv[index + 2:]
    if '--geometry' in argv:
        index = argv.index('--geometry')
        if index + 1 >= len(argv):
            print('mednafen: --geometry needs WxH', file=sys.stderr)
            return 2
        width, _, value = argv[index + 1].partition('x')
        try:
            width = int(width)
            value = int(value)
        except ValueError:
            width = value = 0
        if width <= 0 or value <= 0:
            print('mednafen: unexpected geometry %s' % argv[index + 1], file=sys.stderr)
            return 2
        if system == 'nes':
            if width != WIDTH:
                print('mednafen: unexpected geometry %s' % argv[index + 1],
                      file=sys.stderr)
                return 2
            height = value
        else:
            geometry = (width, value)
        argv = argv[:index] + argv[index + 2:]
    if '--rom' in argv:
        if system != 'nes':
            print('mednafen: --rom is for the NES path; use --region for SNES',
                  file=sys.stderr)
            return 2
        index = argv.index('--rom')
        if index + 1 >= len(argv):
            print('mednafen: --rom needs a path', file=sys.stderr)
            return 2
        with open(argv[index + 1], 'rb') as handle:
            region = detect_region(handle.read())
        argv = argv[:index] + argv[index + 2:]
    if explicit_region:
        region = explicit_region
    if system == 'snes' and geometry is None:
        print('mednafen: --system snes needs --geometry WxH', file=sys.stderr)
        return 2
    if len(argv) != 3:
        print('usage: mednafen_capture.py <outdir> <frames> [--rom ROM.nes]',
              file=sys.stderr)
        return 2
    outdir = argv[1]
    try:
        wanted = int(argv[2])
    except ValueError:
        print('mednafen: <frames> must be an integer', file=sys.stderr)
        return 2
    if wanted <= 0:
        print('mednafen: <frames> must be positive', file=sys.stderr)
        return 2

    try:
        if system == 'snes':
            convert_snes(os.path.join(outdir, 'frames.raw'), wanted, outdir,
                         region, geometry)
        else:
            convert(os.path.join(outdir, 'frames.raw'), wanted, outdir, region,
                    height)
    except (OSError, ValueError) as error:
        print('mednafen: %s' % error, file=sys.stderr)
        return 1
    if system == 'snes':
        print('mednafen: %d frames, %dx%d (recorded %dx%d)'
              % (wanted, geometry[0] // 2, geometry[1] // 2,
                 geometry[0], geometry[1]))
    else:
        print('mednafen: %d frames, %dx%d' % (wanted, WIDTH, height))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
