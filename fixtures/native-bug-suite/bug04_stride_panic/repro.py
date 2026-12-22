"""Python-originated negative stride panic reproducer (bug04)."""


def validate_stride(stride_bytes: int, rows: int, cols: int, elem_w: int, cap: int) -> int:
    if stride_bytes <= 0:
        raise ValueError(f"invalid negative/zero stride: {stride_bytes}")
    if rows * cols * elem_w > cap:
        raise ValueError("buffer capacity exceeded")
    return 0


if __name__ == "__main__":
    try:
        validate_stride(-8, 4, 16, 8, 512)
    except ValueError as exc:
        print(f"caught={exc}")
