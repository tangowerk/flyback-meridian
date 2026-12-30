// Rain on a height field: drops run downhill, take ground along where they are quick and leave it where they are slow.
//   erode FILE SIDE DROPS CELL     (floats in metres, in place)
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

static float *h;
static int n;
static unsigned long long seed = 88172645463325252ull;
static float chance(void) {
    seed ^= seed << 13, seed ^= seed >> 7, seed ^= seed << 17;
    return (seed >> 40) / 16777216.f;
}

static float at(float x, float y, float *gx, float *gy) {
    int i = x, j = y;
    float u = x - i, v = y - j, a = h[j * n + i], b = h[j * n + i + 1], c = h[(j + 1) * n + i], d = h[(j + 1) * n + i + 1];
    *gx = (b - a) * (1 - v) + (d - c) * v;
    *gy = (c - a) * (1 - u) + (d - b) * u;
    return a * (1 - u) * (1 - v) + b * u * (1 - v) + c * (1 - u) * v + d * u * v;
}

static void add(float x, float y, float much) {
    int i = x, j = y;
    float u = x - i, v = y - j;
    h[j * n + i] += much * (1 - u) * (1 - v), h[j * n + i + 1] += much * u * (1 - v);
    h[(j + 1) * n + i] += much * (1 - u) * v, h[(j + 1) * n + i + 1] += much * u * v;
}

// Taken from a wider round spot, or it digs trenches of one cell.
static void take(float x, float y, float much) {
    enum { R = 3 };
    float sum = 0, w[(2 * R + 1) * (2 * R + 1)];
    int i = x, j = y, k = 0;
    if (i < R || j < R || i >= n - R - 1 || j >= n - R - 1) return;
    for (int b = -R; b <= R; b++) for (int a = -R; a <= R; a++) sum += w[k++] = fmaxf(0, R - hypotf(i + a - x, j + b - y));
    k = 0;
    for (int b = -R; b <= R; b++) for (int a = -R; a <= R; a++) h[(j + b) * n + i + a] -= much * w[k++] / sum;
}

int main(int argc, char **argv) {
    if (argc != 5) return 2;
    n = atoi(argv[2]);
    long drops = atol(argv[3]);
    float cell = atof(argv[4]);
    h = malloc(sizeof(float) * n * n);
    FILE *f = fopen(argv[1], "r+b");
    if (!f || fread(h, 4, n * n, f) != (size_t)n * n) return 1;
    for (long i = 0; i < n * n; i++) h[i] /= cell;
    for (long k = 0; k < drops; k++) {
        float x = chance() * (n - 2), y = chance() * (n - 2), dx = 0, dy = 0, speed = 1, water = 1, load = 0;
        for (int step = 0; step < 90; step++) {
            float gx, gy, was = at(x, y, &gx, &gy);
            if (was < 0) break;
            dx = dx * .1f - gx * .9f, dy = dy * .1f - gy * .9f;
            float l = hypotf(dx, dy);
            if (l < 1e-6f) break;
            dx /= l, dy /= l;
            float x2 = x + dx, y2 = y + dy;
            if (x2 < 0 || y2 < 0 || x2 >= n - 1 || y2 >= n - 1) break;
            float down = at(x2, y2, &gx, &gy) - was, carries = fmaxf(-down, .01f) * speed * water * 4;
            if (load > carries || down > 0) {
                float leave = down > 0 ? fminf(down, load) : (load - carries) * .3f;
                load -= leave, add(x, y, leave);
            } else {
                float more = fminf((carries - load) * .3f, -down);
                load += more, take(x, y, more);
            }
            speed = sqrtf(fmaxf(0, speed * speed - down * 4));
            water *= .985f;
            x = x2, y = y2;
        }
    }
    for (long i = 0; i < n * n; i++) h[i] *= cell;
    rewind(f);
    fwrite(h, 4, n * n, f);
    return fclose(f);
}
