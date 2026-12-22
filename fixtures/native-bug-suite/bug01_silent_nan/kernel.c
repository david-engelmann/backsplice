#include <math.h>
#include <stddef.h>

double accum_norm_kernel(const double *xs, size_t n, double eps) {
    double acc = 0.0;
    for (size_t i = 0; i < n; ++i) {
        acc += xs[i];
    }
    double denom = acc + eps;
    /* Bug: when Python passes eps = 0.0 and acc = 0.0, denom is 0.0 -> NaN. */
    return acc / denom;
}
