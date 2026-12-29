#!/bin/bash
# Made the files here, all of the same made-up picture (`wanted` in ../kinds.rs), with libjpeg-turbo, ImageMagick, netpbm and exiftool.
set -eu
cd "$(dirname "$0")"
p=$(mktemp --suffix=.ppm)
trap 'rm -f "$p"' EXIT
python3 -I - "$p" <<'P'
import sys
w, h = 91, 61
def pixel(x, y):
    return (240, 240, 40) if 8 <= x < 32 and 8 <= y < 24 else (x * 255 // (w - 1), y * 255 // (h - 1), 100)
with open(sys.argv[1], "wb") as f:
    f.write(b"P6\n%d %d\n255\n" % (w, h) + bytes(c for y in range(h) for x in range(w) for c in pixel(x, y)))
P
cjpeg -quality 95 -sample 1x1 "$p" > plain.jpg
cjpeg -quality 95 -sample 2x2 -restart 2B "$p" > restarts.jpg
cjpeg -quality 95 -sample 2x1 -progressive "$p" > progressive.jpg
printf '0;1;2;' > scans.txt
cjpeg -quality 95 -sample 1x1 -scans scans.txt "$p" > scans.jpg
rm scans.txt
magick "$p" -colorspace CMYK -quality 95 cmyk.jpg
for turn in 2 3 4 5 6 7 8; do
    cp plain.jpg turned$turn.jpg
    exiftool -q -overwrite_original -n -Orientation=$turn turned$turn.jpg
done
magick "$p" -define png:color-type=2 -strip plain.png
magick "$p" -define png:color-type=2 -define png:bit-depth=16 -depth 16 -interlace PNG -strip passes.png
magick "$p" -alpha set -define png:color-type=6 -strip alpha.png
magick "$p" -strip +dither plain.gif
magick "$p" -strip +dither -interlace GIF passes.gif
magick "$p" -define bmp:format=bmp3 plain.bmp
magick "$p" -define bmp:subtype=RGB565 short.bmp
ppmtoilbm -quiet -24force "$p" > deep.iff
ppmtoilbm -quiet -ham6 "$p" > ham.iff
pnmquant -quiet 32 "$p" | ppmtoilbm -quiet > planes.iff
