"""Verifies an Ed25519 signature (RFC 8032, section 5.1), which Python's own library cannot do. Sparkle
and the browser host check the feeds with such a key."""

from __future__ import annotations

import hashlib

PRIME = 2**255 - 19
ORDER = 2**252 + 27742317777372353535851937790883648493
CURVE = -121665 * pow(121666, -1, PRIME) % PRIME

Point = tuple[int, int]


def add(a: Point, b: Point) -> Point:
    (x1, y1), (x2, y2) = a, b
    mixed = CURVE * x1 * x2 * y1 * y2 % PRIME
    return (
        (x1 * y2 + x2 * y1) * pow(1 + mixed, -1, PRIME) % PRIME,
        (y1 * y2 + x1 * x2) * pow(1 - mixed, -1, PRIME) % PRIME,
    )


def times(count: int, point: Point) -> Point:
    total = (0, 1)
    while count:
        if count & 1:
            total = add(total, point)
        point, count = add(point, point), count >> 1
    return total


def unpack(data: bytes) -> Point | None:
    packed = int.from_bytes(data, "little")
    odd, y = packed >> 255, packed & (2**255 - 1)
    square = (y * y - 1) * pow(CURVE * y * y + 1, -1, PRIME) % PRIME
    x = pow(square, (PRIME + 3) // 8, PRIME)
    if (x * x - square) % PRIME:
        x = x * pow(2, (PRIME - 1) // 4, PRIME) % PRIME
    if (x * x - square) % PRIME:
        return None
    return (x if x & 1 == odd else PRIME - x), y


def pack(point: Point) -> bytes:
    x, y = point
    return (y | (x & 1) << 255).to_bytes(32, "little")


BASE = unpack((4 * pow(5, -1, PRIME) % PRIME).to_bytes(32, "little"))


def hashed(*parts: bytes) -> int:
    digest = hashlib.sha512()
    for part in parts:
        digest.update(part)
    return int.from_bytes(digest.digest(), "little") % ORDER


def verify(key: bytes, message: bytes, signature: bytes) -> bool:
    signer = unpack(key) if len(key) == 32 and len(signature) == 64 else None
    start, end = signature[:32], int.from_bytes(signature[32:], "little")
    if signer is None or end >= ORDER:
        return False
    opposite = (PRIME - signer[0], signer[1])
    return pack(add(times(end, BASE), times(hashed(start, key, message), opposite))) == start
