#!/usr/bin/env python3
"""Virtual USB DualSense for end-to-end tests of the Linux daemon.

Creates a /dev/uhid device that carries the real DualSense USB report
descriptor and answers the kernel's probe feature reports, so the stock
`hid-playstation` driver binds to it and exposes the same gamepad, touchpad
and motion-sensor evdev nodes (plus hidraw and LEDs) as real hardware.

Needs write access to /dev/uhid (root by default):

    sudo tools/linux-e2e/uhid_dualsense.py --fixtures DIR --control FIFO

`DIR` holds `dualsense-usb.rdesc` and `feature-05.bin`, `feature-09.bin`,
`feature-20.bin` captured from a real controller (`capture_fixtures.py`).
The pairing report's MAC is replaced so the kernel does not reject the
virtual pad as a duplicate of a connected real one.

Control lines (one per line on the FIFO; state persists between lines):
    press <button> | release <button>
        buttons: cross circle square triangle l1 r1 l2 r2 share options
                 l3 r3 ps touchpad mute
    dpad <up|down|left|right|upleft|upright|downleft|downright|none>
    stick <l|r> <x 0-255> <y 0-255>
    trigger <l|r> <0-255>
    touch <slot 0|1> <x 0-1919> <y 0-1079> | untouch <slot>
    gyro <pitch> <yaw> <roll>      (raw signed 16-bit sensor units)
    sleep <ms>
    quit
Every state-changing line sends exactly one input report. `--stream-hz N`
additionally repeats the current report N times per second, like real
hardware does at idle.
"""

import argparse
import os
import select
import struct
import sys
import time

UHID_DESTROY = 1
UHID_OUTPUT = 6
UHID_GET_REPORT = 9
UHID_GET_REPORT_REPLY = 10
UHID_CREATE2 = 11
UHID_INPUT2 = 12
UHID_SET_REPORT = 13
UHID_SET_REPORT_REPLY = 14

EVENT_SIZE = 4 + 4372  # u32 type + largest union member (uhid_create2_req)
BUS_USB = 0x03
VID, PID = 0x054C, 0x0CE6
FAKE_MAC = bytes([0x02, 0x0E, 0x0A, 0x0E, 0x2E, 0x0D])  # locally administered

BUTTON_BITS = {
    # (byte index within buttons[0..3], mask)
    "square": (0, 0x10), "cross": (0, 0x20), "circle": (0, 0x40), "triangle": (0, 0x80),
    "l1": (1, 0x01), "r1": (1, 0x02), "l2": (1, 0x04), "r2": (1, 0x08),
    "share": (1, 0x10), "options": (1, 0x20), "l3": (1, 0x40), "r3": (1, 0x80),
    "ps": (2, 0x01), "touchpad": (2, 0x02), "mute": (2, 0x04),
}
HAT = {"up": 0, "upright": 1, "right": 2, "downright": 3, "down": 4,
       "downleft": 5, "left": 6, "upleft": 7, "none": 8}


def event(kind, payload=b""):
    buf = struct.pack("<I", kind) + payload
    return buf + bytes(EVENT_SIZE - len(buf))


class Pad:
    def __init__(self):
        self.lx = self.ly = self.rx = self.ry = 128
        self.l2 = self.r2 = 0
        self.buttons = [HAT["none"], 0, 0, 0]
        self.touch = [None, None]
        self.gyro = (0, 0, 0)
        self.seq = 0

    def report(self):
        r = bytearray(64)
        r[0] = 0x01
        r[1:7] = bytes([self.lx, self.ly, self.rx, self.ry, self.l2, self.r2])
        self.seq = (self.seq + 1) & 0xFF
        r[7] = self.seq
        r[8:12] = bytes(self.buttons)
        r[16:22] = struct.pack("<hhh", *self.gyro)
        r[22:28] = struct.pack("<hhh", 0, 8192, 0)  # ~1 g on Y, at rest
        for slot, point in enumerate(self.touch):
            base = 33 + slot * 4
            if point is None:
                r[base] = 0x80 | slot
                continue
            x, y = point
            r[base] = slot & 0x7F
            r[base + 1] = x & 0xFF
            r[base + 2] = ((x >> 8) & 0x0F) | ((y & 0x0F) << 4)
            r[base + 3] = (y >> 4) & 0xFF
        r[53] = 0x08  # battery: discharging, ~85 %
        return bytes(r)

    def apply(self, words):
        cmd, args = words[0], words[1:]
        if cmd in ("press", "release"):
            idx, mask = BUTTON_BITS[args[0]]
            if cmd == "press":
                self.buttons[idx] |= mask
            else:
                self.buttons[idx] &= ~mask
        elif cmd == "dpad":
            self.buttons[0] = (self.buttons[0] & 0xF0) | HAT[args[0]]
        elif cmd == "stick":
            x, y = int(args[1]), int(args[2])
            if args[0] == "l":
                self.lx, self.ly = x, y
            else:
                self.rx, self.ry = x, y
        elif cmd == "trigger":
            if args[0] == "l":
                self.l2 = int(args[1])
            else:
                self.r2 = int(args[1])
        elif cmd == "touch":
            self.touch[int(args[0])] = (int(args[1]), int(args[2]))
        elif cmd == "untouch":
            self.touch[int(args[0])] = None
        elif cmd == "gyro":
            self.gyro = tuple(int(v) for v in args[:3])
        else:
            raise ValueError(f"unknown command: {cmd}")


def load_fixtures(directory):
    with open(os.path.join(directory, "dualsense-usb.rdesc"), "rb") as f:
        rdesc = f.read()
    features = {}
    for rid in (0x05, 0x09, 0x20):
        with open(os.path.join(directory, f"feature-{rid:02x}.bin"), "rb") as f:
            features[rid] = bytearray(f.read())
    features[0x09][1:7] = FAKE_MAC
    return rdesc, {k: bytes(v) for k, v in features.items()}


def create(fd, rdesc):
    name = b"Sony Interactive Entertainment DualSense Wireless Controller"
    payload = struct.pack(
        "<128s64s64sHHIIII",
        name, b"omegag-e2e/uhid0", FAKE_MAC.hex(":").encode(),
        len(rdesc), BUS_USB, VID, PID, 0x0100, 0,
    ) + rdesc
    os.write(fd, event(UHID_CREATE2, payload))


def send_input(fd, report):
    os.write(fd, event(UHID_INPUT2, struct.pack("<H", len(report)) + report))


def handle_kernel_event(fd, features):
    data = os.read(fd, EVENT_SIZE)
    (kind,) = struct.unpack_from("<I", data)
    if kind == UHID_GET_REPORT:
        req_id, rnum, _rtype = struct.unpack_from("<IBB", data, 4)
        body = features.get(rnum)
        err = 0 if body is not None else 5  # EIO for unknown reports
        body = body or b""
        reply = struct.pack("<IHH", req_id, err, len(body)) + body
        os.write(fd, event(UHID_GET_REPORT_REPLY, reply))
    elif kind == UHID_SET_REPORT:
        req_id = struct.unpack_from("<I", data, 4)[0]
        os.write(fd, event(UHID_SET_REPORT_REPLY, struct.pack("<IH", req_id, 0)))
    elif kind == UHID_OUTPUT:
        size = struct.unpack_from("<H", data, 4 + 4096)[0]
        out = data[4:4 + size]
        print(f"output {out[:4].hex()} flags={out[1:3].hex()} "
              f"rumble={out[3:5].hex() if size >= 5 else ''} "
              f"leds={out[44:48].hex() if size >= 48 else ''}", flush=True)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--fixtures", required=True)
    ap.add_argument("--control", required=True, help="FIFO path for control lines")
    ap.add_argument("--stream-hz", type=float, default=0.0)
    opts = ap.parse_args()

    rdesc, features = load_fixtures(opts.fixtures)
    if not os.path.exists(opts.control):
        os.mkfifo(opts.control, 0o666)
    os.chmod(opts.control, 0o666)
    fd = os.open("/dev/uhid", os.O_RDWR)
    create(fd, rdesc)
    pad = Pad()
    ctl = os.open(opts.control, os.O_RDONLY | os.O_NONBLOCK)
    keepalive = os.open(opts.control, os.O_WRONLY)  # keep FIFO open between writers
    print("ready", flush=True)
    pending = b""
    period = 1.0 / opts.stream_hz if opts.stream_hz > 0 else None
    next_stream = time.monotonic() + (period or 0)
    try:
        while True:
            timeout = max(0.0, next_stream - time.monotonic()) if period else None
            ready, _, _ = select.select([fd, ctl], [], [], timeout)
            if fd in ready:
                handle_kernel_event(fd, features)
            if ctl in ready:
                pending += os.read(ctl, 4096)
                while b"\n" in pending:
                    line, pending = pending.split(b"\n", 1)
                    words = line.decode().split()
                    if not words:
                        continue
                    if words[0] == "quit":
                        return
                    if words[0] == "sleep":
                        time.sleep(int(words[1]) / 1000)
                        continue
                    pad.apply(words)
                    send_input(fd, pad.report())
                    print("sent " + " ".join(words), flush=True)
            if period and time.monotonic() >= next_stream:
                send_input(fd, pad.report())
                next_stream += period
    finally:
        os.write(fd, event(UHID_DESTROY))
        os.close(keepalive)
        os.close(ctl)
        os.close(fd)


if __name__ == "__main__":
    sys.exit(main())
