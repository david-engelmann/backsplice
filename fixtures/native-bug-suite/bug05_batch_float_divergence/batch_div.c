float reduce_batch_fp32(float a, float b, float c, int batched) {
    if (batched) {
        /* Sequential lane order (B=37): (a + b) + c -> loses b when |a| >> |b|. */
        float t = a + b;
        return t + c;
    }
    /* Pairwise order (B=1): (a + c) + b -> preserves b. */
    float t = a + c;
    return t + b;
}
