// Uploads one texture and draws a triangle that reads it, for film/pack.py to take from the recording how the chip wants it to lie in memory:
//   pack NAME FILE     NAME as in textures.h; FILE.tex as tools/scene/README.md has it, or FILE.raw: levels behind each other, without a head
// Prints the width of the largest level.
#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <GLES3/gl32.h>
#include <GLES2/gl2ext.h>
#include <fcntl.h>
#include <gbm.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "textures.h"

#define CHECK(x) do { if (!(x)) { fprintf(stderr, "failed: %s (egl %x, gl %x)\n", #x, eglGetError(), glGetError()); exit(1); } } while (0)

static GLuint shader(GLenum kind, const char *text) {
    GLuint s = glCreateShader(kind);
    glShaderSource(s, 1, &text, 0), glCompileShader(s);
    GLint ok;
    glGetShaderiv(s, GL_COMPILE_STATUS, &ok);
    CHECK(ok);
    return s;
}

int main(int argc, char **argv) {
    CHECK(argc == 3);
    const struct texture *t = 0;
    for (int i = 0; i < TEXTURES; i++) if (!strcmp(textures[i].name, argv[1])) t = &textures[i];
    CHECK(t);
    FILE *f = fopen(argv[2], "rb");
    if (!f) { perror(argv[2]); return 1; }
    fseek(f, 0, SEEK_END);
    long size = ftell(f), at = 0;
    rewind(f);
    unsigned char *data = malloc(size);
    CHECK(fread(data, 1, size, f) == (size_t)size);
    fclose(f);

    int fd = open("/dev/dri/renderD128", O_RDWR);
    struct gbm_device *gbm = gbm_create_device(fd);
    CHECK(gbm);
    EGLDisplay d = eglGetPlatformDisplay(EGL_PLATFORM_GBM_KHR, gbm, 0);
    CHECK(eglInitialize(d, 0, 0));
    eglBindAPI(EGL_OPENGL_ES_API);
    EGLContext c = eglCreateContext(d, EGL_NO_CONFIG_KHR, 0, (EGLint[]){EGL_CONTEXT_MAJOR_VERSION, 3, EGL_CONTEXT_MINOR_VERSION, 1, EGL_NONE});
    CHECK(c && eglMakeCurrent(d, 0, 0, c));
    GLuint id;
    glGenTextures(1, &id), glBindTexture(t->kind, id);
    glPixelStorei(GL_UNPACK_ALIGNMENT, 1);
    int cube = t->kind == GL_TEXTURE_CUBE_MAP, side, high;
    const char *end = strrchr(argv[2], '.');
    if (!strcmp(end, ".tex")) {
        unsigned head[4];
        memcpy(head, data, 16), at = 16;
        side = high = head[0];
        CHECK(side <= 4096 && head[2] <= 13 && t->format == (GLenum)ASTC(head[1], head[3]));
        glTexStorage2D(t->kind, head[2], t->format, side, side);
        for (unsigned l = 0; l < head[2]; l++) {
            unsigned len;
            CHECK(at + 4 <= size);
            memcpy(&len, data + at, 4), at += 4;
            CHECK(at + (long)len <= size);
            int s = side >> l ? side >> l : 1;
            glCompressedTexSubImage2D(t->kind, l, 0, 0, s, s, t->format, len, data + at);
            at += len;
        }
    } else {
        int bytes = t->format == GL_R8 ? 1 : t->format == GL_RG8 ? 2 : 8, levels = 1;
        GLenum order = bytes == 1 ? GL_RED : bytes == 2 ? GL_RG : GL_RGBA, type = bytes == 8 ? GL_HALF_FLOAT : GL_UNSIGNED_BYTE;
        if (cube) for (side = high = 64, levels = 0; side >> levels >= 2; levels++) {}
        else if (!t->levels) side = 128, high = 64;
        else for (side = 1; (long)side * side * bytes < size; side *= 2) {}
        if (!cube && t->levels) { high = side; while (side >> levels) levels++; }
        glTexStorage2D(t->kind, levels, t->format, side, high);
        // Of a cube all levels are in the file, of others only the first.
        for (int l = 0; l < (cube ? levels : 1); l++) for (int face = 0; face < (cube ? 6 : 1); face++) {
            long len = (long)(side >> l) * (high >> l) * bytes;
            CHECK(at + len <= size);
            glTexSubImage2D(cube ? GL_TEXTURE_CUBE_MAP_POSITIVE_X + face : t->kind, l, 0, 0, side >> l, high >> l, order, type, data + at);
            at += len;
        }
        // Smaller ones made here: Mesa would draw them, with jobs that nobody runs. The means of four, and around the edges, because it repeats.
        for (int l = 1; !cube && l < levels; l++) {
            int s = side >> l;
            for (int y = 0; y < s; y++) for (int x = 0; x < s; x++) for (int b = 0; b < bytes; b++) {
                int sum = 2;
                for (int i = 0; i < 4; i++) sum += data[((y * 2 + i / 2) * s * 2 + x * 2 + i % 2) * bytes + b];
                data[(y * s + x) * bytes + b] = sum / 4;
            }
            glTexSubImage2D(t->kind, l, 0, 0, s, s, order, type, data);
        }
    }
    CHECK(!glGetError() && at == size);
    settings(t);

    GLuint buffer, colour, p = glCreateProgram();
    glGenFramebuffers(1, &buffer), glBindFramebuffer(GL_FRAMEBUFFER, buffer);
    glActiveTexture(GL_TEXTURE1);
    glGenTextures(1, &colour), glBindTexture(GL_TEXTURE_2D, colour);
    glTexStorage2D(GL_TEXTURE_2D, 1, GL_RGBA8, 64, 64);
    glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, colour, 0);
    glAttachShader(p, shader(GL_VERTEX_SHADER, "#version 310 es\nout vec2 uv;\nvoid main() { uv = vec2(gl_VertexID & 1, gl_VertexID >> 1) * 2.; gl_Position = vec4(uv * 2. - 1., 0., 1.); }"));
    glAttachShader(p, shader(GL_FRAGMENT_SHADER, cube ? "#version 310 es\nprecision highp float;\nuniform samplerCube t;\nin vec2 uv;\nout vec4 c;\nvoid main() { c = texture(t, vec3(uv, 1.)); }"
        : "#version 310 es\nprecision highp float;\nuniform sampler2D t;\nin vec2 uv;\nout vec4 c;\nvoid main() { c = texture(t, uv); }"));
    glLinkProgram(p), glUseProgram(p);
    glViewport(0, 0, 64, 64);
    glDrawArrays(GL_TRIANGLES, 0, 3);
    glFinish();
    CHECK(!glGetError());
    printf("%d %d\n", side, high);
    return 0;
}
