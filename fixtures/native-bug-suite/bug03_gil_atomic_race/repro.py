"""Detached-GIL / free-threaded shared counter race reproducer (bug03)."""

import threading
import time


def run_race(iters: int = 50000) -> int:
    counter = [0]

    def worker() -> None:
        for _ in range(iters):
            val = counter[0]
            if val % 500 == 0:
                time.sleep(0)
            counter[0] = val + 1

    t1 = threading.Thread(target=worker)
    t2 = threading.Thread(target=worker)
    t1.start()
    t2.start()
    t1.join()
    t2.join()
    return counter[0]


if __name__ == "__main__":
    n = 20000
    print(f"expected={2 * n}, observed={run_race(n)}")
