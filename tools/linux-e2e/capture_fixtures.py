#!/usr/bin/env python3
"""Capture the probe fixtures `uhid_dualsense.py` needs from a real pad.

Read-only: copies the HID report descriptor and reads feature reports 0x05
(calibration), 0x09 (pairing info) and 0x20 (firmware info) with
HIDIOCGFEATURE. Nothing is written to the controller.

    tools/linux-e2e/capture_fixtures.py /dev/hidrawN OUTDIR
"""

import fcntl
import os
import sys

FEATURES = ((0x05, 41), (0x09, 20), (0x20, 64))


def hidiocgfeature(length):
    ioc_read_write = 3
    return (ioc_read_write << 30) | (length << 16) | (ord("H") << 8) | 0x07


def main():
    if len(sys.argv) != 3:
        print(__doc__, file=sys.stderr)
        return 64
    hidraw, outdir = sys.argv[1], sys.argv[2]
    os.makedirs(outdir, exist_ok=True)
    sysname = os.path.basename(hidraw)
    with open(f"/sys/class/hidraw/{sysname}/device/report_descriptor", "rb") as src:
        rdesc = src.read()
    with open(os.path.join(outdir, "dualsense-usb.rdesc"), "wb") as dst:
        dst.write(rdesc)
    fd = os.open(hidraw, os.O_RDWR)
    try:
        for rid, size in FEATURES:
            buf = bytearray(size)
            buf[0] = rid
            fcntl.ioctl(fd, hidiocgfeature(size), buf, True)
            with open(os.path.join(outdir, f"feature-{rid:02x}.bin"), "wb") as dst:
                dst.write(bytes(buf))
    finally:
        os.close(fd)
    print(f"fixtures written to {outdir}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
