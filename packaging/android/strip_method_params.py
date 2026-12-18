#!/usr/bin/env python3
# PLATFORM GLUE (packaging/android/build.sh): drops the `MethodParameters` attribute from the methods of the given .class files, in
# place. javac 21 and later write it for every anonymous class's constructor (its mandated / synthetic parameters, with no names),
# and the d8 of build-tools 34 (R8 8.2.2) fails on those nameless entries (a NullPointerException on SDL's HIDDeviceManager$1). The
# attribute is reflection's parameter metadata only (java.lang.reflect.Parameter); nothing in SDL's classes or ours reads it.
import struct
import sys

# constant pool entry sizes after the tag (Utf8 is variable; Long / Double take two slots)
FIXED = {3: 4, 4: 4, 5: 8, 6: 8, 7: 2, 8: 2, 9: 4, 10: 4, 11: 4, 12: 4, 15: 3, 16: 2, 17: 4, 18: 4, 19: 2, 20: 2}


def strip(data: bytes) -> bytes:
    if data[:4] != b"\xca\xfe\xba\xbe":
        raise ValueError("not a class file")
    pos = 8
    (count,) = struct.unpack_from(">H", data, pos)
    pos += 2
    utf8 = {}
    i = 1
    while i < count:
        tag = data[pos]
        pos += 1
        if tag == 1:
            (n,) = struct.unpack_from(">H", data, pos)
            utf8[i] = data[pos + 2 : pos + 2 + n]
            pos += 2 + n
        else:
            pos += FIXED[tag]
        i += 2 if tag in (5, 6) else 1
    pos += 6  # access, this, super
    (n,) = struct.unpack_from(">H", data, pos)
    pos += 2 + 2 * n
    out = bytearray(data[:pos])

    def members(pos: int, drop: bool) -> int:
        (n,) = struct.unpack_from(">H", data, pos)
        out.extend(data[pos : pos + 2])
        pos += 2
        for _ in range(n):
            out.extend(data[pos : pos + 6])  # access, name, descriptor
            pos += 6
            pos = attributes(pos, drop)
        return pos

    def attributes(pos: int, drop: bool) -> int:
        (n,) = struct.unpack_from(">H", data, pos)
        pos += 2
        kept = []
        for _ in range(n):
            name, length = struct.unpack_from(">HI", data, pos)
            blob = data[pos : pos + 6 + length]
            pos += 6 + length
            if not (drop and utf8.get(name) == b"MethodParameters"):
                kept.append(blob)
        out.extend(struct.pack(">H", len(kept)))
        for b in kept:
            out.extend(b)
        return pos

    pos = members(pos, False)  # fields
    pos = members(pos, True)  # methods
    pos = attributes(pos, False)  # the class's own
    if pos != len(data):
        raise ValueError("trailing bytes")
    return bytes(out)


for path in sys.argv[1:]:
    with open(path, "rb") as f:
        data = f.read()
    new = strip(data)
    if new != data:
        with open(path, "wb") as f:
            f.write(new)
