#include <stdint.h>
#include <stdlib.h>

struct ArrowSlice {
    uint64_t *data;
    int released;
};

void arrow_array_release_capsule(struct ArrowSlice *s) {
    free(s->data);
    s->data = NULL;
    s->released = 1;
}

uint64_t *slab_reuse_poison(void) {
    uint64_t *reused = malloc(sizeof(uint64_t));
    if (reused != NULL) {
        *reused = 0xDEADBEEFDEADBEEFULL;
    }
    return reused;
}
