"""Real FP32 batch-order non-associativity reproducer (bug05)."""

import struct


def f32(x: float) -> float:
    return struct.unpack("<f", struct.pack("<f", x))[0]


def reduce_batch(a: float, b: float, c: float, batch_size: int) -> float:
    a, b, c = f32(a), f32(b), f32(c)
    if batch_size == 1:
        return f32(f32(a + c) + b)
    return f32(f32(a + b) + c)


if __name__ == "__main__":
    p = reduce_batch(1.0e8, 1.0, -1.0e8, batch_size=1)
    f = reduce_batch(1.0e8, 1.0, -1.0e8, batch_size=37)
    print(f"B=1 -> {p}, B=37 -> {f}, diverged={p != f}")
