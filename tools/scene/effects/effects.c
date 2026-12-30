// Draws one picture of a coast at evening with a choice of effects, for replay.py to record what Mesa makes of it for the graphics chip of the Pi:
//   effects ASSETS OUT.ppm [NAME=VALUE...]     (without the shim: with the PC's own graphics chip, to look at)
// All values are in `options`. The view has a fixed opening: 2 / 1 from the middle to the upper edge, 4:3.
#define _GNU_SOURCE
#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <GLES3/gl32.h>
#include <GLES2/gl2ext.h>
#include <dlfcn.h>
#include <fcntl.h>
#include <gbm.h>
#include <math.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(x) do { if (!(x)) { fprintf(stderr, "failed: %s, line %d (egl %x, gl %x)\n", #x, __LINE__, eglGetError(), glGetError()); exit(1); } } while (0)
enum { SIDE = 2048, CELL = 8, SHADOW = 1024 };

static struct option { const char *name; int value; } options[] = {
    {"w", 720}, {"h", 576}, {"ms", 4},
    {"hdr", 1},      // a target with half floats, then a last pass with the curve of film
    {"land", 1}, {"boxes", 1500}, {"ship", 1}, {"water", 1}, {"sky", 1}, {"lamps", 4000}, {"puffs", 0},
    {"materials", 3},// of the land: 0 none, 1 one with its normals, 2 four, 3 rock from three sides
    {"ggx", 1}, {"shadow", 4}, {"haze", 2}, {"layers", 2}, {"steps", 0}, {"bloom", 1}, {"open", 0}, {"blur", 0},
    {"aniso", 1}, {"detail", 11}, // of the land's mesh: 22 has about twice as many triangles
    {"near", 700},   // so far the land has all its materials, behind that one texture with colour and light; 0: everywhere
    {"view", 0}, {"night", 0}, // night: so many stars, too
    {"quick", 0},    // less where nobody sees it: map of the ship's shadow, bloom, shadow on the sea, light on buildings
    {"early", 0}, // early: only the depth first
};
static int o(const char *name) {
    for (size_t i = 0; i < sizeof options / sizeof *options; i++) if (!strcmp(options[i].name, name)) return options[i].value;
    fprintf(stderr, "no option %s\n", name);
    exit(2);
}

typedef struct { float x, y, z; } V;
static V v(float x, float y, float z) { return (V){x, y, z}; }
static V sub(V a, V b) { return v(a.x - b.x, a.y - b.y, a.z - b.z); }
static V add(V a, V b, float k) { return v(a.x + b.x * k, a.y + b.y * k, a.z + b.z * k); }
static float dot(V a, V b) { return a.x * b.x + a.y * b.y + a.z * b.z; }
static V cross(V a, V b) { return v(a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x); }
static V unit(V a) { return add(v(0, 0, 0), a, 1 / sqrtf(dot(a, a))); }
typedef struct { float m[16]; } M;
static M times(M a, M b) {
    M r = {0};
    for (int i = 0; i < 4; i++) for (int j = 0; j < 4; j++) for (int k = 0; k < 4; k++) r.m[j * 4 + i] += a.m[k * 4 + i] * b.m[j * 4 + k];
    return r;
}
// Rows: right, up, back.
static M seen(V x, V y, V z, V eye) { return (M){{x.x, y.x, z.x, 0, x.y, y.y, z.y, 0, x.z, y.z, z.z, 0, -dot(x, eye), -dot(y, eye), -dot(z, eye), 1}}; }

static char *text(const char *path) {
    FILE *f = fopen(path, "r");
    if (!f) { perror(path); exit(1); }
    char *t = calloc(1, 65536);
    CHECK(fread(t, 1, 65535, f) < 65535);
    fclose(f);
    return t;
}
static const char *dir, *assets;
static char *own(const char *name) { char p[4096]; snprintf(p, sizeof p, "%s/%s", dir, name); return text(p); }
static void *asset(const char *name, size_t *size) {
    char p[4096];
    snprintf(p, sizeof p, "%s/%s", assets, name);
    FILE *f = fopen(p, "rb");
    if (!f) { perror(p); exit(1); }
    fseek(f, 0, SEEK_END);
    size_t n = ftell(f);
    rewind(f);
    void *d = malloc(n);
    CHECK(fread(d, 1, n, f) == n);
    fclose(f);
    if (size) *size = n;
    return d;
}

static char defines[2000];
static GLuint made(const char *vert, const char *frag, int lit, const char *more) {
    GLuint p = glCreateProgram();
    char *common = own("common.glsl"), *body = strchr(common, '\n') + 1;
    for (int k = 0; k < 2; k++) {
        const char *parts[] = {"#version 310 es\n", defines, more, body, k && lit ? own("lit.glsl") : "", own(k ? frag : vert)};
        GLuint s = glCreateShader(k ? GL_FRAGMENT_SHADER : GL_VERTEX_SHADER);
        glShaderSource(s, 6, parts, 0);
        glCompileShader(s);
        GLint ok;
        glGetShaderiv(s, GL_COMPILE_STATUS, &ok);
        if (!ok) { char log[4000]; glGetShaderInfoLog(s, sizeof log, 0, log); fprintf(stderr, "%s: %s\n", k ? frag : vert, log); exit(1); }
        glAttachShader(p, s);
    }
    glLinkProgram(p);
    GLint ok;
    glGetProgramiv(p, GL_LINK_STATUS, &ok);
    if (!ok) { char log[4000]; glGetProgramInfoLog(p, sizeof log, 0, log); fprintf(stderr, "%s: %s\n", frag, log); exit(1); }
    glUseProgram(p);
    GLuint world = glGetUniformBlockIndex(p, "World");
    if (world != GL_INVALID_INDEX) glUniformBlockBinding(p, world, 0);
    // Each sampler has a place of its own, the same in all programs.
    static const char *names[] = {"near_shadow", "far_shadow", "table", "around", "facing", "grass", "rock", "sand", "snow", "grass_n", "rock_n", "base", "bump", "stuff", "shine", "noise", "waves", "mirrored", "scene", "soft", "bloom", "streak", "open", "baked"};
    for (int i = 0; i < 24; i++) glUniform1i(glGetUniformLocation(p, names[i]), i);
    return p;
}
enum { NEAR, FAR_, TABLE, AROUND, FACING, GRASS, ROCK, SAND, SNOW, GRASS_N, ROCK_N, BASE_, BUMP, STUFF, SHINE, NOISE, WAVES, MIRRORED, SCENE, SOFT, BLOOM, STREAK, OPEN, BAKED, SPARE };
static void on(int unit, GLenum kind, GLuint t) { glActiveTexture(GL_TEXTURE0 + unit), glBindTexture(kind, t); }

static GLuint compressed(int unit, const char *name) {
    char file[100];
    snprintf(file, sizeof file, "%s.tex", name);
    uint32_t *d = asset(file, 0), side = d[0], levels = d[2];
    GLenum format = d[1] == 5 ? 0x93B2 : d[1] == 6 ? 0x93B4 : 0x93B7;
    if (d[3]) format += 0x20;
    GLuint t;
    glGenTextures(1, &t);
    on(unit, GL_TEXTURE_2D, t);
    glTexStorage2D(GL_TEXTURE_2D, levels, format, side, side);
    char *at = (char *)(d + 4);
    for (uint32_t i = 0; i < levels; i++) {
        uint32_t len;
        memcpy(&len, at, 4);
        glCompressedTexSubImage2D(GL_TEXTURE_2D, i, 0, 0, side >> i, side >> i, format, len, at + 4);
        at += 4 + len;
    }
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR_MIPMAP_LINEAR);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
    if (o("aniso") > 1) glTexParameterf(GL_TEXTURE_2D, GL_TEXTURE_MAX_ANISOTROPY_EXT, o("aniso"));
    free(d);
    CHECK(!glGetError());
    return t;
}
// With levels made here: Mesa would let the chip make them.
static void plain(int unit, const char *name, int side, int n) {
    unsigned char *d = asset(name, 0);
    GLuint t;
    glGenTextures(1, &t);
    on(unit, GL_TEXTURE_2D, t);
    glPixelStorei(GL_UNPACK_ALIGNMENT, 1);
    glTexStorage2D(GL_TEXTURE_2D, 10, n == 1 ? GL_R8 : GL_RG8, side, side);
    for (int level = 0; side; level++, side /= 2) {
        glTexSubImage2D(GL_TEXTURE_2D, level, 0, 0, side, side, n == 1 ? GL_RED : GL_RG, GL_UNSIGNED_BYTE, d);
        for (int y = 0; y < side / 2; y++) for (int x = 0; x < side / 2; x++) for (int k = 0; k < n; k++)
            d[(y * (side / 2) + x) * n + k] = (d[(2 * y * side + 2 * x) * n + k] + d[(2 * y * side + 2 * x + 1) * n + k] + d[((2 * y + 1) * side + 2 * x) * n + k] + d[((2 * y + 1) * side + 2 * x + 1) * n + k] + 2) / 4;
    }
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR_MIPMAP_LINEAR);
    if (unit == WAVES && o("aniso") > 1) glTexParameterf(GL_TEXTURE_2D, GL_TEXTURE_MAX_ANISOTROPY_EXT, o("aniso"));
    free(d);
}

struct target { GLuint buffer, texture; int w, h; };
static GLuint picture(int w, int h, GLenum format, int linear) {
    GLuint t;
    glGenTextures(1, &t);
    on(SPARE, GL_TEXTURE_2D, t);
    glTexStorage2D(GL_TEXTURE_2D, 1, format, w, h);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, linear ? GL_LINEAR : GL_NEAREST);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, linear ? GL_LINEAR : GL_NEAREST);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
    return t;
}
static PFNGLFRAMEBUFFERTEXTURE2DMULTISAMPLEEXTPROC multisampled;
static PFNGLRENDERBUFFERSTORAGEMULTISAMPLEEXTPROC store_multisampled;
static struct target target(int w, int h, GLuint texture, int depth, int samples) {
    struct target t = {0, texture, w, h};
    glGenFramebuffers(1, &t.buffer);
    glBindFramebuffer(GL_FRAMEBUFFER, t.buffer);
    if (samples > 1) multisampled(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, texture, 0, samples);
    else glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, texture, 0);
    if (depth) {
        GLuint d;
        glGenRenderbuffers(1, &d);
        glBindRenderbuffer(GL_RENDERBUFFER, d);
        if (samples > 1) store_multisampled(GL_RENDERBUFFER, samples, GL_DEPTH_COMPONENT24, w, h);
        else glRenderbufferStorage(GL_RENDERBUFFER, GL_DEPTH_COMPONENT24, w, h);
        glFramebufferRenderbuffer(GL_FRAMEBUFFER, GL_DEPTH_ATTACHMENT, GL_RENDERBUFFER, d);
    }
    CHECK(glCheckFramebufferStatus(GL_FRAMEBUFFER) == GL_FRAMEBUFFER_COMPLETE);
    return t;
}
static void begin(struct target t, int depth, const char *name) {
    glBindFramebuffer(GL_FRAMEBUFFER, t.buffer);
    glViewport(0, 0, t.w, t.h);
    glDepthMask(1);
    glClear((t.texture ? GL_COLOR_BUFFER_BIT : 0) | (depth ? GL_DEPTH_BUFFER_BIT : 0));
    (depth ? glEnable : glDisable)(GL_DEPTH_TEST);
    printf("pass %s %dx%d\n", name, t.w, t.h);
}
static void end(int depth) { if (depth) glInvalidateFramebuffer(GL_FRAMEBUFFER, 1, (GLenum[]){GL_DEPTH_ATTACHMENT}); glFlush(); }

// The land: squares of 32 x 32 cells, larger ones further away, with an edge that hangs down over the gaps between two sizes.
static float *height;
static float ground(int x, int z) { x = x < 0 ? 0 : x > SIDE - 1 ? SIDE - 1 : x, z = z < 0 ? 0 : z > SIDE - 1 ? SIDE - 1 : z; return height[z * SIDE + x]; }
struct chunk { int x, z, step; float far; };
static struct chunk chunks[4096];
static int chunk_count;
static V eye, ahead, right, up;
static int nearer(const void *a, const void *b) { float d = ((struct chunk *)a)->far - ((struct chunk *)b)->far; return (d > 0) - (d < 0); }
static void split(int x, int z, int step) {
    int size = 32 * step;
    float low = 1e9, high = -1e9;
    for (int j = 0; j <= 8; j++) for (int i = 0; i <= 8; i++) { float h = ground(x + i * size / 8, z + j * size / 8); low = fminf(low, h), high = fmaxf(high, h); }
    if (high < -6) return;
    V mid = v((x + size / 2 - SIDE / 2) * CELL, (low + high) / 2, (z + size / 2 - SIDE / 2) * CELL), d = sub(mid, eye);
    float r = size * CELL * .75f + (high - low), far = sqrtf(dot(d, d)), deep = dot(d, ahead);
    if (deep < -r || fabsf(dot(d, right)) > deep * .667f + r * 1.25f || fabsf(dot(d, up)) > deep * .5f + r * 1.2f) return;
    if (step > 1 && far < size * CELL * .1f * o("detail")) {
        for (int k = 0; k < 4; k++) split(x + (k & 1) * size / 2, z + (k >> 1) * size / 2, step / 2);
        return;
    }
    CHECK(chunk_count < 4096);
    chunks[chunk_count++] = (struct chunk){x, z, step, far};
}

static GLuint array(void) { GLuint a; glGenVertexArrays(1, &a); glBindVertexArray(a); return a; }
static void buffer(GLenum kind, const void *d, size_t n) { GLuint b; glGenBuffers(1, &b); glBindBuffer(kind, b); glBufferData(kind, n, d, GL_STATIC_DRAW); }
static float chance(void) { return rand() / (float)RAND_MAX; }

struct world { M view, shade[2], before; float eye[4], sun[4], size[4]; };
static void uniform4(GLuint p, const char *name, float a, float b, float c, float d) { glUseProgram(p); glUniform4f(glGetUniformLocation(p, name), a, b, c, d); }
static void matrix(GLuint p, const char *name, M m) { glUseProgram(p); glUniformMatrix4fv(glGetUniformLocation(p, name), 1, 0, m.m); }

int main(int argc, char **argv) {
    CHECK(argc >= 3);
    assets = argv[1];
    char *slash = strrchr(argv[0], '/'), here[4096];
    snprintf(here, sizeof here, "%s", getenv("SHADERS") ? getenv("SHADERS") : slash ? (*slash = 0, argv[0]) : ".");
    dir = here;
    for (int i = 3; i < argc; i++) {
        char *is = strchr(argv[i], '=');
        CHECK(is);
        *is = 0;
        o(argv[i]);
        for (size_t k = 0; k < sizeof options / sizeof *options; k++) if (!strcmp(options[k].name, argv[i])) options[k].value = atoi(is + 1);
    }
    int W = o("w"), H = o("h"), ms = o("ms"), hdr = o("hdr");
    int fd = open("/dev/dri/renderD128", O_RDWR);
    CHECK(fd >= 0);
    struct gbm_device *gbm = gbm_create_device(fd);
    EGLDisplay d = eglGetPlatformDisplay(EGL_PLATFORM_GBM_KHR, gbm, 0);
    CHECK(eglInitialize(d, 0, 0));
    eglBindAPI(EGL_OPENGL_ES_API);
    EGLContext c = eglCreateContext(d, EGL_NO_CONFIG_KHR, 0, (EGLint[]){EGL_CONTEXT_MAJOR_VERSION, 3, EGL_CONTEXT_MINOR_VERSION, 1, EGL_NONE});
    CHECK(c && eglMakeCurrent(d, 0, 0, c));
    multisampled = (void *)eglGetProcAddress("glFramebufferTexture2DMultisampleEXT");
    store_multisampled = (void *)eglGetProcAddress("glRenderbufferStorageMultisampleEXT");
    PFNGLEGLIMAGETARGETTEXTURE2DOESPROC as_texture = (void *)eglGetProcAddress("glEGLImageTargetTexture2DOES");

    // What stays the same comes first: then it has the same addresses in every recording.
    static const struct { int unit; const char *name; } maps[] = {{BAKED, "baked"}, {FACING, "facing"}, {GRASS, "grass"}, {ROCK, "rock"}, {SAND, "sand"}, {SNOW, "snow"}, {GRASS_N, "grass_n"}, {ROCK_N, "rock_n"}, {BASE_, "ship_c"}, {BUMP, "ship_n"}, {STUFF, "ship_s"}, {SHINE, "ship_g"}};
    for (size_t i = 0; i < sizeof maps / sizeof *maps; i++) { compressed(maps[i].unit, maps[i].name); if (i < 2) glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE), glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE); }
    plain(NOISE, "noise.raw", 512, 1);
    plain(WAVES, "waves.raw", 512, 2);
    GLuint t;
    glGenTextures(1, &t);
    on(AROUND, GL_TEXTURE_CUBE_MAP, t);
    glTexStorage2D(GL_TEXTURE_CUBE_MAP, 6, GL_RGBA16F, 64, 64);
    char *half = asset("around.raw", 0), *at = half;
    for (int l = 0; l < 6; l++) for (int f = 0; f < 6; f++) { int n = 64 >> l; glTexSubImage2D(GL_TEXTURE_CUBE_MAP_POSITIVE_X + f, l, 0, 0, n, n, GL_RGBA, GL_HALF_FLOAT, at); at += n * n * 8; }
    glTexParameteri(GL_TEXTURE_CUBE_MAP, GL_TEXTURE_MIN_FILTER, GL_LINEAR_MIPMAP_LINEAR);
    GLuint table = picture(128, 64, GL_RGBA16F, 1);
    on(TABLE, GL_TEXTURE_2D, table);
    glTexSubImage2D(GL_TEXTURE_2D, 0, 0, 0, 128, 64, GL_RGBA, GL_HALF_FLOAT, asset("table.raw", 0));
    size_t size;
    uint32_t *mesh = asset("ship.mesh", &size), ship_indices = mesh[1];
    GLuint ship = array();
    buffer(GL_ARRAY_BUFFER, mesh + 2, mesh[0] * 24);
    buffer(GL_ELEMENT_ARRAY_BUFFER, (char *)(mesh + 2) + mesh[0] * 24, ship_indices * 4);
    glVertexAttribPointer(0, 3, GL_FLOAT, 0, 24, 0);
    glVertexAttribPointer(1, 4, GL_INT_2_10_10_10_REV, 1, 24, (void *)12);
    glVertexAttribPointer(2, 4, GL_INT_2_10_10_10_REV, 1, 24, (void *)16);
    glVertexAttribPointer(3, 2, GL_UNSIGNED_SHORT, 1, 24, (void *)20);
    for (int i = 0; i < 4; i++) glEnableVertexAttribArray(i);
    glFinish();
    CHECK(!glGetError());

    uint32_t (*next)(void) = dlsym(RTLD_DEFAULT, "shim_next"), (*address)(uint32_t) = dlsym(RTLD_DEFAULT, "shim_address");
    if (next) printf("fixed %u\n", next());

    // The view.
    V sun;
    char *s = asset("sun.txt", 0);
    CHECK(sscanf(s, "%f %f %f", &sun.x, &sun.y, &sun.z) == 3);
    static const float views[][9] = { // eye, what it looks at, the ship
        {1500, 70, 5600, 200, 330, 0, 1460, 84, 5530},
        {2600, 330, 4300, -900, 260, 0, 2535, 335, 4240},
        {1500, 1300, 6200, 300, 900, 0, 1475, 1305, 6100},
        {2900, 190, 1500, 300, 330, -2600, 2852, 184, 1432}, // low over the land
    };
    const float *w = views[o("view")];
    eye = v(w[0], w[1], w[2]);
    V ship_at = v(w[6], w[7], w[8]);
    ahead = unit(sub(v(w[3], w[4], w[5]), eye)), right = unit(cross(ahead, v(0, 1, 0))), up = cross(right, ahead);
    V back = add(v(0, 0, 0), ahead, -1);
    float near = 3, far = 60000;
    M opening = {{1.5f, 0, 0, 0, 0, 2, 0, 0, 0, 0, -(far + near) / (far - near), -1, 0, 0, -2 * far * near / (far - near), 0}};
    struct world world = {.eye = {eye.x, eye.y, eye.z, 12}, .sun = {sun.x, sun.y, sun.z, .75f}, .size = {W, H, 1.f / W, 1.f / H}};
    world.view = times(opening, seen(right, up, back, eye));
    world.before = times(opening, seen(right, up, back, add(eye, ahead, -9)));
    M rays = {{right.x / 1.5f, right.y / 1.5f, right.z / 1.5f, 0, up.x / 2, up.y / 2, up.z / 2, 0, 0, 0, 0, 0, ahead.x, ahead.y, ahead.z, 1}};
    rays.m[12] = 0, rays.m[13] = 0, rays.m[14] = 0, rays.m[8] = ahead.x, rays.m[9] = ahead.y, rays.m[10] = ahead.z;
    // The ship flies ahead, a little turned.
    V nose = unit(add(add(ahead, right, -.55f), v(0, 1, 0), .05f)), wing = unit(add(cross(nose, v(0, 1, 0)), v(0, 1, 0), .28f)), top = cross(wing, nose), tail = add(v(0, 0, 0), nose, -1);
    M put = {{wing.x, wing.y, wing.z, 0, top.x, top.y, top.z, 0, tail.x, tail.y, tail.z, 0, ship_at.x, ship_at.y, ship_at.z, 1}};
    V sx = unit(cross(v(0, 1, 0), sun)), sy = cross(sun, sx);
    M onto[2];
    for (int k = 0; k < 2; k++) {
        float r = k ? 1150 : 24, deep = k ? 3000 : 2500;
        V mid = k ? v(700, 40, 2500) : ship_at;
        M box = {{1 / r, 0, 0, 0, 0, 1 / r, 0, 0, 0, 0, -1 / deep, 0, 0, 0, 0, 1}};
        onto[k] = times(box, seen(sx, sy, sun, mid));
        M unit_ = {{.5f, 0, 0, 0, 0, .5f, 0, 0, 0, 0, .5f, 0, .5f, .5f, .5f - (k ? .0006f : .00003f), 1}};
        world.shade[k] = times(unit_, onto[k]);
    }
    GLuint block;
    glGenBuffers(1, &block);
    glBindBufferBase(GL_UNIFORM_BUFFER, 0, block);
    glBufferData(GL_UNIFORM_BUFFER, sizeof world, &world, GL_STATIC_DRAW);

    // The land.
    height = asset("land.raw", 0);
    for (int z = 0; z < SIDE; z += 256) for (int x = 0; x < SIDE; x += 256) split(x, z, 8);
    qsort(chunks, chunk_count, sizeof *chunks, nearer);
    enum { E = 35, EACH = 34 * 34 * 6 }; // one row more on each side hangs down
    int16_t (*points)[4] = malloc(chunk_count * E * E * 8 + 8);
    uint16_t *cells = malloc(EACH * 2);
    for (int k = 0, n = 0; k < chunk_count; k++) for (int j = 0; j < E; j++) for (int i = 0; i < E; i++, n++) {
        struct chunk q = chunks[k];
        int a = i == 0 ? 0 : i == E - 1 ? 32 : i - 1, b = j == 0 ? 0 : j == E - 1 ? 32 : j - 1, x = q.x + a * q.step, z = q.z + b * q.step;
        float h = ground(x, z) - (a != i - 1 || b != j - 1 ? q.step * 6 : 0);
        points[n][0] = (x - SIDE / 2) * CELL, points[n][1] = lrintf(h * 8), points[n][2] = (z - SIDE / 2) * CELL, points[n][3] = 1;
    }
    int n = 0;
    for (int j = 0; j < 34; j++) for (int i = 0; i < 34; i++) { int a = j * E + i; uint16_t q[] = {a, a + E, a + 1, a + 1, a + E, a + E + 1}; memcpy(cells + n, q, 12); n += 6; }
    GLuint land = array();
    buffer(GL_ARRAY_BUFFER, points, chunk_count * E * E * 8 + 8);
    buffer(GL_ELEMENT_ARRAY_BUFFER, cells, EACH * 2);
    glVertexAttribPointer(0, 4, GL_SHORT, 0, 8, 0);
    glEnableVertexAttribArray(0);

    // The city: blocks along streets, higher in the middle, and their lamps.
    float (*where)[4] = malloc(20000 * 16), cube[30][3], (*lamps)[4] = malloc(16000 * 16);
    unsigned char (*paint)[4] = malloc(16000 * 4);
    int boxes = 0, count = 0;
    srand(5);
    for (int j = -14; j <= 14; j++) for (int i = -21; i <= 21; i++) for (int k = 0; k < 4 && boxes < o("boxes"); k++) {
        float x = 700 + i * 44 + (k & 1) * 17 - 8, z = 2500 + j * 44 + (k >> 1) * 17 - 8, far = hypotf(i / 21.f, j / 14.f);
        if (far > 1 || chance() < .22f) continue;
        float tall = 7 + 26 * chance() + 170 * powf(fmaxf(0, 1 - far * 1.5f), 2) * chance() * chance() * 2.2f;
        where[boxes][0] = x, where[boxes][1] = z, where[boxes][2] = 5 + 3.2f * chance(), where[boxes++][3] = tall;
    }
    // Near ones first: they hide the others.
    for (int i = 1; i < boxes; i++) for (int k = i; k > 0; k--) {
        float *a = where[k - 1], *b = where[k], t[4];
        if (hypotf(a[0] - eye.x, a[1] - eye.z) <= hypotf(b[0] - eye.x, b[1] - eye.z)) break;
        memcpy(t, a, 16), memcpy(a, b, 16), memcpy(b, t, 16);
    }
    for (int side = 0; side < 5; side++) for (int k = 0; k < 6; k++) {
        static const int q[6][2] = {{-1, 0}, {1, 0}, {-1, 1}, {-1, 1}, {1, 0}, {1, 1}};
        float a = q[k][0], b = q[k][1];
        float p[5][3] = {{a, b, 1}, {1, b, -a}, {-a, b, -1}, {-1, b, a}, {a, 1, 1 - 2 * b}};
        memcpy(cube[side * 6 + k], p[side], 12);
    }
    while (count < o("lamps")) {
        float x, z, h = 0, far = 1;
        if (count % 3) x = 700 + (chance() * 2 - 1) * 950, z = 2500 + (rand() % 29 - 14) * 44 + 17, far = hypotf((x - 700) / 950, (z - 2500) / 640);
        else z = 2500 + (chance() * 2 - 1) * 640, x = 700 + (rand() % 43 - 21) * 44 + 17, far = hypotf((x - 700) / 950, (z - 2500) / 640);
        if (far > 1) continue;
        h = ground(lrintf(x / CELL) + SIDE / 2, lrintf(z / CELL) + SIDE / 2) + 7;
        int kind = rand() % 12;
        float l[4] = {x, h, z, 1.3f};
        memcpy(lamps[count], l, 16);
        unsigned char q[3][4] = {{255, 150, 60, 0}, {200, 220, 255, 0}, {255, 60, 30, 0}};
        memcpy(paint[count++], q[kind < 9 ? 0 : kind < 11 ? 1 : 2], 4);
    }
    // Stars are lamps far away.
    for (int i = 0; i < o("night"); i++) {
        V p = unit(v(chance() * 2 - 1, chance(), chance() * 2 - 1));
        float far = 50000, l[4] = {eye.x + p.x * far, eye.y + p.y * far, eye.z + p.z * far, 18 + 60 * powf(chance(), 6)};
        memcpy(lamps[count], l, 16);
        unsigned char q[4] = {200 + rand() % 56, 210 + rand() % 30, 200 + rand() % 56, 0};
        memcpy(paint[count++], q, 4);
    }
    GLuint city = array();
    buffer(GL_ARRAY_BUFFER, cube, sizeof cube);
    glVertexAttribPointer(0, 3, GL_FLOAT, 0, 0, 0);
    buffer(GL_ARRAY_BUFFER, where, boxes * 16 + 16);
    glVertexAttribPointer(1, 4, GL_FLOAT, 0, 0, 0);
    glVertexAttribDivisor(1, 1);
    glEnableVertexAttribArray(0), glEnableVertexAttribArray(1);
    static const float corner[4][2] = {{-1, -1}, {1, -1}, {-1, 1}, {1, 1}};
    GLuint lights = array();
    buffer(GL_ARRAY_BUFFER, corner, sizeof corner);
    glVertexAttribPointer(0, 2, GL_FLOAT, 0, 0, 0);
    buffer(GL_ARRAY_BUFFER, lamps, count * 16 + 16);
    glVertexAttribPointer(1, 4, GL_FLOAT, 0, 0, 0);
    buffer(GL_ARRAY_BUFFER, paint, count * 4 + 4);
    glVertexAttribPointer(2, 4, GL_UNSIGNED_BYTE, 1, 0, 0);
    for (int i = 0; i < 3; i++) glEnableVertexAttribArray(i), glVertexAttribDivisor(i, i > 0);
    // The trail of the engines: glowing first, then grey.
    int puffs = o("puffs");
    float (*cloud)[4] = malloc(puffs * 16 + 16);
    unsigned char (*tint)[4] = malloc(puffs * 4 + 4);
    for (int i = 0; i < puffs; i++) {
        float f = (puffs - i) / (float)puffs, wide = .5f + f * 5;
        V p = add(ship_at, tail, 14 + f * 60);
        p = add(add(p, wing, (i & 1 ? 1.9f : -1.9f) + (chance() - .5f) * wide), top, (chance() - .5f) * wide);
        float q[4] = {p.x, p.y, p.z, .8f + f * 4.5f};
        memcpy(cloud[i], q, 16);
        unsigned char k[4] = {120 + 100 * (1 - f), 105 + 60 * (1 - f), 100, 6 + 34 * (1 - f)};
        memcpy(tint[i], k, 4);
    }
    GLuint smoke = array();
    buffer(GL_ARRAY_BUFFER, corner, sizeof corner);
    glVertexAttribPointer(0, 2, GL_FLOAT, 0, 0, 0);
    buffer(GL_ARRAY_BUFFER, cloud, puffs * 16 + 16);
    glVertexAttribPointer(1, 4, GL_FLOAT, 0, 0, 0);
    buffer(GL_ARRAY_BUFFER, tint, puffs * 4 + 4);
    glVertexAttribPointer(2, 4, GL_UNSIGNED_BYTE, 1, 0, 0);
    for (int i = 0; i < 3; i++) glEnableVertexAttribArray(i), glVertexAttribDivisor(i, i > 0);
    static const float sheet[4][2] = {{-1, -1}, {1, -1}, {-1, 1}, {1, 1}};
    GLuint sea = array();
    buffer(GL_ARRAY_BUFFER, sheet, sizeof sheet);
    glVertexAttribPointer(0, 2, GL_FLOAT, 0, 0, 0);
    glEnableVertexAttribArray(0);
    GLuint none = array();

    // The programs.
    char *to = defines;
    if (o("materials")) to += sprintf(to, "#define MATERIALS %d\n", o("materials"));
    if (o("shadow")) to += sprintf(to, "#define SHADOW %d\n", o("shadow"));
    if (!o("ggx")) to += sprintf(to, "#define PLAIN_LIGHT\n");
    if (o("layers")) to += sprintf(to, "#define LAYERS %d\n", o("layers"));
    if (!hdr) to += sprintf(to, "#define LDR\n");
    if (o("bloom")) to += sprintf(to, "#define BLOOM\n");
    if (o("open")) to += sprintf(to, "#define OPEN\n");
    if (o("blur")) to += sprintf(to, "#define BLUR\n");
    if (o("puffs") || o("steps")) to += sprintf(to, "#define SOFT\n");
    if (o("night")) to += sprintf(to, "#define NIGHT\n");
    to += sprintf(to, "#define HAZE %d\n#define STEPS %d\n", o("haze"), o("steps") ? o("steps") : 1);
    GLuint p_land = made("land.vert", "land.frag", 1, ""), p_ship = made("ship.vert", "ship.frag", 1, ""), p_box = made("box.vert", "box.frag", 1, o("quick") ? "#define PLAIN_LIGHT\n#undef SHADOW\n#define SHADOW 1\n" : ""), p_depth = made("depth.vert", "depth.frag", 0, "");
    GLuint p_water = made("water.vert", "water.frag", 1, o("quick") ? "#undef SHADOW\n#define SHADOW 1\n" : ""), p_far = made("land.vert", "far.frag", 1, ""), p_sky = made("full.vert", "sky.frag", 0, "#define FAR 1.\n"), p_lamp = made("lamp.vert", "lamp.frag", 0, "");
    GLuint all[] = {p_land, p_ship, p_box, p_water, p_sky, p_far};
    for (int i = 0; i < 6; i++) uniform4(all[i], "mirror", 1, 1, 1, 1);
    matrix(p_ship, "put", put);
    matrix(p_sky, "rays", rays);

    // The screen's page: lines one after the other, blue first.
    struct gbm_bo *bo = gbm_bo_create(gbm, W, H, GBM_FORMAT_XRGB8888, GBM_BO_USE_LINEAR | GBM_BO_USE_RENDERING);
    CHECK(bo);
    if (address) printf("page %u\n", address(gbm_bo_get_handle(bo).u32));
    GLuint page_;
    glGenTextures(1, &page_);
    on(SPARE, GL_TEXTURE_2D, page_);
    as_texture(GL_TEXTURE_2D, eglCreateImage(d, 0, EGL_NATIVE_PIXMAP_KHR, bo, 0));
    struct target page = target(W, H, page_, !hdr, hdr ? 1 : ms);
    struct target main_ = hdr ? target(W, H, picture(W, H, GL_RGBA16F, 1), 1, ms) : page;
    glFinish();
    printf("land %d squares, %d triangles; %d buildings; ship %d triangles\n", chunk_count, chunk_count * EACH / 3, boxes, ship_indices / 3);

    glDisable(GL_DITHER);
    glEnable(GL_CULL_FACE);
    glDepthFunc(GL_LEQUAL);
    glClearColor(0, 0, 0, 0);
    if (o("shadow")) for (int k = 0; k < 2; k++) {
        int side = !k && o("quick") ? SHADOW / 2 : SHADOW;
        struct target q = {0, 0, side, side};
        GLuint depth = picture(side, side, GL_DEPTH_COMPONENT16, 1);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_COMPARE_MODE, GL_COMPARE_REF_TO_TEXTURE);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_COMPARE_FUNC, GL_LEQUAL);
        glGenFramebuffers(1, &q.buffer);
        glBindFramebuffer(GL_FRAMEBUFFER, q.buffer);
        glFramebufferTexture2D(GL_FRAMEBUFFER, GL_DEPTH_ATTACHMENT, GL_TEXTURE_2D, depth, 0);
        glDrawBuffers(1, (GLenum[]){GL_NONE});
        CHECK(glCheckFramebufferStatus(GL_FRAMEBUFFER) == GL_FRAMEBUFFER_COMPLETE);
        begin(q, 1, k ? "shadow-city" : "shadow-ship");
        glEnable(GL_POLYGON_OFFSET_FILL);
        glPolygonOffset(1.5f, 2);
        matrix(p_depth, "onto", onto[k]);
        if (!k) {
            matrix(p_depth, "put", put);
            uniform4(p_depth, "mirror", 1, 1, 1, 0);
            glBindVertexArray(ship);
            glDrawElements(GL_TRIANGLES, ship_indices, GL_UNSIGNED_INT, 0);
        } else {
            // Each building as a matrix would be one draw each: a program of its own does it.
            GLuint p = made("boxes.vert", "depth.frag", 0, "");
            matrix(p, "onto", onto[k]);
            glBindVertexArray(city);
            glDrawArraysInstanced(GL_TRIANGLES, 0, 30, boxes);
        }
        glDisable(GL_POLYGON_OFFSET_FILL);
        glFlush();
        on(NEAR + k, GL_TEXTURE_2D, depth);
    }
    #define LAND(p, from, to) do { glUseProgram(p); glBindVertexArray(land); for (int k = from; k < to; k++) { glDrawElementsBaseVertex(GL_TRIANGLES, EACH, GL_UNSIGNED_SHORT, 0, k * E * E); } } while (0)
    if (o("water")) {
        // The world upside down, at half the size and without the ship.
        struct target m = target(W / 2, H / 2, picture(W / 2, H / 2, hdr ? GL_R11F_G11F_B10F : GL_RGBA8, 1), 1, 1);
        begin(m, 1, "mirror");
        for (int i = 0; i < 6; i++) uniform4(all[i], "mirror", 1, -1, 1, 1);
        glFrontFace(GL_CW);
        if (o("land")) LAND(o("near") ? p_far : p_land, 0, chunk_count);
        if (boxes) { glUseProgram(p_box); glBindVertexArray(city); glDrawArraysInstanced(GL_TRIANGLES, 0, 30, boxes); }
        glFrontFace(GL_CCW);
        if (o("sky")) { glUseProgram(p_sky); glBindVertexArray(none); glDrawArrays(GL_TRIANGLES, 0, 3); }
        for (int i = 0; i < 6; i++) uniform4(all[i], "mirror", 1, 1, 1, 1);
        end(1);
        on(MIRRORED, GL_TEXTURE_2D, m.texture);
    }
    begin(main_, 1, "main");
    if (o("early") && o("land")) {
        glColorMask(0, 0, 0, 0);
        matrix(p_depth, "onto", world.view);
        matrix(p_depth, "put", (M){{1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1}});
        uniform4(p_depth, "mirror", 1, .125f, 1, 0);
        LAND(p_depth, 0, chunk_count);
        glColorMask(1, 1, 1, 1);
    }
    if (o("ship")) { glUseProgram(p_ship); glBindVertexArray(ship); glDrawElements(GL_TRIANGLES, ship_indices, GL_UNSIGNED_INT, 0); }
    if (boxes) { glUseProgram(p_box); glBindVertexArray(city); glDrawArraysInstanced(GL_TRIANGLES, 0, 30, boxes); }
    int close = 0;
    while (close < chunk_count && (!o("near") || chunks[close].far - chunks[close].step * 32 * CELL * .7f < o("near"))) close++;
    if (o("land")) { LAND(p_land, 0, close); LAND(p_far, close, chunk_count); }
    printf("close %d\n", close);
    glDisable(GL_CULL_FACE);
    if (o("water")) { glUseProgram(p_water); glBindVertexArray(sea); glDrawArrays(GL_TRIANGLE_STRIP, 0, 4); }
    if (o("sky")) { glUseProgram(p_sky); glBindVertexArray(none); glDrawArrays(GL_TRIANGLES, 0, 3); }
    if (count) {
        glEnable(GL_BLEND);
        glBlendFunc(GL_ONE, GL_ONE);
        glColorMask(1, 1, 1, 0);
        glDepthMask(0);
        glUseProgram(p_lamp), glBindVertexArray(lights), glDrawArraysInstanced(GL_TRIANGLE_STRIP, 0, 4, count);
        glDisable(GL_BLEND);
        glColorMask(1, 1, 1, 1);
    }
    end(1);
    if (hdr) {
        on(SCENE, GL_TEXTURE_2D, main_.texture);
        glDisable(GL_DEPTH_TEST);
        if (o("open")) {
            struct target q = target(W / 2, H / 2, picture(W / 2, H / 2, GL_R8, 1), 0, 1);
            GLuint p = made("full.vert", "open.frag", 0, "#define FAR 0.\n");
            begin(q, 0, "open");
            glBindVertexArray(none), glUseProgram(p), glDrawArrays(GL_TRIANGLES, 0, 3), end(0);
            on(OPEN, GL_TEXTURE_2D, q.texture);
        }
        if (o("puffs") || o("steps")) {
            struct target q = target(W / 2, H / 2, picture(W / 2, H / 2, GL_RGBA16F, 1), 0, 1);
            begin(q, 0, "soft");
            if (o("steps")) { GLuint p = made("full.vert", "volume.frag", 0, "#define FAR 0.\n"); matrix(p, "rays", rays); glBindVertexArray(none), glDrawArrays(GL_TRIANGLES, 0, 3); }
            if (puffs) {
                glEnable(GL_BLEND);
                glBlendFunc(GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
                glUseProgram(made("puff.vert", "puff.frag", 0, "")), glBindVertexArray(smoke), glDrawArraysInstanced(GL_TRIANGLE_STRIP, 0, 4, puffs);
                glDisable(GL_BLEND);
            }
            end(0);
            on(SOFT, GL_TEXTURE_2D, q.texture);
        }
        if (o("bloom")) {
            enum { STEPS_ = 5 };
            int less = o("quick"); // begins at a quarter of the size
            struct target q[STEPS_];
            GLuint down = made("full.vert", "down.frag", 0, "#define FAR 0.\n"), up_ = made("full.vert", "up.frag", 0, "#define FAR 0.\n"), streak = made("full.vert", "streak.frag", 0, "#define FAR 0.\n");
            for (int i = 0; i < STEPS_; i++) q[i] = target(W >> (i + 1 + less), H >> (i + 1 + less), picture(W >> (i + 1 + less), H >> (i + 1 + less), GL_R11F_G11F_B10F, 1), 0, 1);
            glBindVertexArray(none);
            for (int i = 0; i < STEPS_; i++) {
                begin(q[i], 0, "down");
                on(SCENE, GL_TEXTURE_2D, i ? q[i - 1].texture : main_.texture);
                uniform4(down, "mirror", 1.f / (i ? q[i - 1].w : W), 1.f / (i ? q[i - 1].h : H), i ? 0 : 1.1f, 0);
                glDrawArrays(GL_TRIANGLES, 0, 3), end(0);
            }
            struct target line = target(W >> 2, H >> 2, picture(W >> 2, H >> 2, GL_R11F_G11F_B10F, 1), 0, 1);
            begin(line, 0, "streak");
            on(SCENE, GL_TEXTURE_2D, q[2 - less].texture);
            uniform4(streak, "mirror", 1.f / q[2 - less].w, 0, 0, 0);
            glDrawArrays(GL_TRIANGLES, 0, 3), end(0);
            on(STREAK, GL_TEXTURE_2D, line.texture);
            for (int i = STEPS_ - 1; i > 0; i--) {
                glBindFramebuffer(GL_FRAMEBUFFER, q[i - 1].buffer);
                glViewport(0, 0, q[i - 1].w, q[i - 1].h);
                printf("pass up %dx%d\n", q[i - 1].w, q[i - 1].h);
                glEnable(GL_BLEND), glBlendFunc(GL_ONE, GL_ONE);
                on(SCENE, GL_TEXTURE_2D, q[i].texture);
                uniform4(up_, "mirror", 1.f / q[i].w, 1.f / q[i].h, 0, 0);
                glDrawArrays(GL_TRIANGLES, 0, 3), end(0);
                glDisable(GL_BLEND);
            }
            on(BLOOM, GL_TEXTURE_2D, q[0].texture);
            on(SCENE, GL_TEXTURE_2D, main_.texture);
        }
        GLuint last = made("full.vert", "last.frag", 0, "#define FAR 0.\n");
        matrix(last, "rays", rays);
        begin(page, 0, "last");
        glBindVertexArray(none), glDrawArrays(GL_TRIANGLES, 0, 3), end(0);
    }
    glFinish();
    CHECK(!glGetError());
    if (strcmp(argv[2], "-")) {
        unsigned char *px = malloc(W * H * 4);
        glBindFramebuffer(GL_FRAMEBUFFER, page.buffer);
        glPixelStorei(GL_PACK_ALIGNMENT, 1);
        glReadPixels(0, 0, W, H, GL_RGBA, GL_UNSIGNED_BYTE, px);
        FILE *f = fopen(argv[2], "wb");
        fprintf(f, "P6 %d %d 255\n", W, H);
        for (int y = H - 1; y >= 0; y--) for (int x = 0; x < W; x++) fwrite(px + (y * W + x) * 4, 1, 3, f);
        CHECK(!fclose(f));
    }
    return 0;
}
