"""Real silent NaN reproducer across Python -> C IEEE-754 division (bug01)."""

from __future__ import annotations

import ctypes
import math
import shutil
import subprocess
import tempfile
from pathlib import Path


def run_c_kernel(xs: list[float], eps: float) -> float:
    src = Path(__file__).with_name("kernel.c")
    cc = shutil.which("cc") or shutil.which("clang") or shutil.which("gcc")
    if cc is None:
        return math.nan
    with tempfile.TemporaryDirectory() as tmp:
        so = Path(tmp) / "libbug01.so"
        subprocess.run([cc, "-shared", "-fPIC", "-o", str(so), str(src)], check=True)
        lib = ctypes.CDLL(str(so))
        lib.accum_norm_kernel.argtypes = [ctypes.POINTER(ctypes.c_double), ctypes.c_size_t, ctypes.c_double]
        lib.accum_norm_kernel.restype = ctypes.c_double
        arr = (ctypes.c_double * len(xs))(*xs)
        return float(lib.accum_norm_kernel(arr, len(xs), eps))


if __name__ == "__main__":
    val = run_c_kernel([0.0, 0.0], eps=0.0)
    print(f"result={val}, isnan={math.isnan(val)}")
