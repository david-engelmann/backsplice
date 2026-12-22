#include <stdint.h>

/* Intentional data race demonstration (compile with -O0 only in isolated tests). */
void worker_non_atomic_inc(volatile uint64_t *counter, int iters) {
    for (int i = 0; i < iters; ++i) {
        uint64_t cur = *counter;
        *counter = cur + 1;
    }
}
