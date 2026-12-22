#include <stdint.h>

int validate_and_copy_slice(int64_t stride_bytes, int64_t rows, int64_t cols, int64_t elem_w, int64_t cap) {
    if (stride_bytes <= 0) {
        return -1; /* Python-originated negative stride rejected. */
    }
    int64_t needed = rows * cols * elem_w;
    if (needed > cap) {
        return -2;
    }
    return 0;
}
