// Draws a little with one program of crates/scene/film, for film/make.py to record what Mesa makes of it:
//   draw VERT FRAG TARGET VERTEX/STRIDE INSTANCE/STRIDE FIRST STEP
// VERT and FRAG are whole texts. TARGET: hdr (half floats, 4 samples, depth), leaves (the same, alpha says how many samples), half (half floats), small (11 11 10 bit floats, depth), page (bytes), map (only depth).
// Attributes, a letter each: 2 3 4 floats, n three times ten bits from -1 to 1, w two u16 from 0 to 1, s four i16, S four i16 from -1 to 1, b four u8, u four u8 from 0 to 1; a dot skips 4 bytes.
// Every float in every uniform gets a number of its own: FIRST + i * STEP. Prints "number NAME FIRST_INDEX COUNT" and "texture NAME UNIT"; the texture of unit u is 16 * (u + 1) wide.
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

enum { W = 720, H = 576 };
#define CHECK(x) do { if (!(x)) { fprintf(stderr, "failed: %s (egl %x, gl %x)\n", #x, eglGetError(), glGetError()); exit(1); } } while (0)

static void attach(GLuint program, GLenum kind, const char *path) {
    FILE *f = fopen(path, "r");
    if (!f) { perror(path); exit(1); }
    char *text = calloc(1, 65536);
    CHECK(fread(text, 1, 65535, f) < 65535);
    fclose(f);
    GLuint s = glCreateShader(kind);
    glShaderSource(s, 1, (const char *[]){text}, 0);
    glCompileShader(s);
    GLint ok;
    glGetShaderiv(s, GL_COMPILE_STATUS, &ok);
    if (!ok) { char log[4000]; glGetShaderInfoLog(s, sizeof log, 0, log); fprintf(stderr, "%s: %s\n", path, log); exit(1); }
    glAttachShader(program, s);
}

int main(int argc, char **argv) {
    CHECK(argc == 8);
    const char *kind = argv[3];
    float first = strtof(argv[6], 0), step = strtof(argv[7], 0);
    int fd = open("/dev/dri/renderD128", O_RDWR);
    struct gbm_device *gbm = gbm_create_device(fd);
    CHECK(gbm);
    EGLDisplay d = eglGetPlatformDisplay(EGL_PLATFORM_GBM_KHR, gbm, 0);
    CHECK(eglInitialize(d, 0, 0));
    eglBindAPI(EGL_OPENGL_ES_API);
    EGLContext c = eglCreateContext(d, EGL_NO_CONFIG_KHR, 0, (EGLint[]){EGL_CONTEXT_MAJOR_VERSION, 3, EGL_CONTEXT_MINOR_VERSION, 1, EGL_NONE});
    CHECK(c && eglMakeCurrent(d, 0, 0, c));
    PFNGLFRAMEBUFFERTEXTURE2DMULTISAMPLEEXTPROC multisampled = (void *)eglGetProcAddress("glFramebufferTexture2DMultisampleEXT");
    PFNGLRENDERBUFFERSTORAGEMULTISAMPLEEXTPROC store_multisampled = (void *)eglGetProcAddress("glRenderbufferStorageMultisampleEXT");
    int leaves = !strcmp(kind, "leaves"), samples = leaves || !strcmp(kind, "hdr") ? 4 : 0, map = !strcmp(kind, "map"), deep = samples || map || !strcmp(kind, "small");
    GLuint buffer, colour, depth;
    glGenFramebuffers(1, &buffer), glBindFramebuffer(GL_FRAMEBUFFER, buffer);
    glActiveTexture(GL_TEXTURE0 + 40);
    glGenTextures(1, &colour), glBindTexture(GL_TEXTURE_2D, colour);
    if (map) {
        glTexStorage2D(GL_TEXTURE_2D, 1, GL_DEPTH_COMPONENT16, W, H);
        glFramebufferTexture2D(GL_FRAMEBUFFER, GL_DEPTH_ATTACHMENT, GL_TEXTURE_2D, colour, 0);
        glDrawBuffers(1, (GLenum[]){GL_NONE});
    } else {
        if (!strcmp(kind, "page")) {
            // As the pages of the screen: lines one after the other, blue first.
            struct gbm_bo *bo = gbm_bo_create(gbm, W, H, GBM_FORMAT_XRGB8888, GBM_BO_USE_LINEAR | GBM_BO_USE_RENDERING);
            CHECK(bo);
            ((PFNGLEGLIMAGETARGETTEXTURE2DOESPROC)eglGetProcAddress("glEGLImageTargetTexture2DOES"))(GL_TEXTURE_2D, eglCreateImage(d, 0, EGL_NATIVE_PIXMAP_KHR, bo, 0));
        } else glTexStorage2D(GL_TEXTURE_2D, 1, !strcmp(kind, "small") ? GL_R11F_G11F_B10F : GL_RGBA16F, W, H);
        if (samples) multisampled(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, colour, 0, samples);
        else glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, colour, 0);
        if (deep) {
            glGenRenderbuffers(1, &depth), glBindRenderbuffer(GL_RENDERBUFFER, depth);
            if (samples) store_multisampled(GL_RENDERBUFFER, samples, GL_DEPTH_COMPONENT32F, W, H);
            else glRenderbufferStorage(GL_RENDERBUFFER, GL_DEPTH_COMPONENT32F, W, H);
            glFramebufferRenderbuffer(GL_FRAMEBUFFER, GL_DEPTH_ATTACHMENT, GL_RENDERBUFFER, depth);
        }
    }
    CHECK(glCheckFramebufferStatus(GL_FRAMEBUFFER) == GL_FRAMEBUFFER_COMPLETE);

    GLuint p = glCreateProgram();
    attach(p, GL_VERTEX_SHADER, argv[1]), attach(p, GL_FRAGMENT_SHADER, argv[2]);
    glLinkProgram(p);
    GLint ok, count;
    glGetProgramiv(p, GL_LINK_STATUS, &ok);
    if (!ok) { char log[4000]; glGetProgramInfoLog(p, sizeof log, 0, log); fprintf(stderr, "%s\n", log); return 1; }
    glUseProgram(p);
    glGetProgramiv(p, GL_ACTIVE_UNIFORMS, &count);
    for (int i = 0, n = 0; i < count; i++) {
        char name[100];
        GLint size, at;
        GLenum type;
        glGetActiveUniform(p, i, sizeof name, 0, &size, &type, name);
        at = glGetUniformLocation(p, name);
        CHECK(size == 1);
        float v[16];
        for (int k = 0; k < 16; k++) v[k] = first + (n + k) * step;
        if (type == GL_FLOAT_VEC4 || type == GL_FLOAT_MAT4) {
            if (type == GL_FLOAT_VEC4) glUniform4fv(at, 1, v); else glUniformMatrix4fv(at, 1, 0, v);
            int each = type == GL_FLOAT_VEC4 ? 4 : 16;
            printf("number %s %d %d\n", name, n, each);
            n += each;
        } else {
            const struct texture *t = 0;
            int unit = 0;
            for (; unit < TEXTURES; unit++) if (!strcmp(textures[unit].name, name)) { t = &textures[unit]; break; }
            CHECK(t);
            glUniform1i(at, unit);
            glActiveTexture(GL_TEXTURE0 + unit);
            GLuint id;
            glGenTextures(1, &id), glBindTexture(t->kind, id);
            glTexStorage2D(t->kind, t->levels ? 4 : 1, t->format, 16 * (unit + 1), 16 * (unit + 1));
            settings(t);
            printf("texture %s %d\n", name, unit);
        }
    }
    int at = 0;
    for (int part = 0; part < 2; part++) {
        char *letters = argv[4 + part], *slash = strchr(letters, '/');
        CHECK(slash);
        int stride = atoi(slash + 1), offset = 0;
        if (!stride) continue;
        GLuint b;
        glGenBuffers(1, &b), glBindBuffer(GL_ARRAY_BUFFER, b);
        glBufferData(GL_ARRAY_BUFFER, stride * 6, calloc(6, stride), GL_STATIC_DRAW);
        for (; letters < slash; letters++) {
            // Bytes that no program reads take no place in the shader either.
            if (*letters == '.') { offset += 4; continue; }
            offset += attribute(at, *letters, stride, offset);
            glVertexAttribDivisor(at++, part);
            // One that the program doesn't use would have no record.
        }
        CHECK(offset <= stride);
    }
    CHECK(!glGetError());
    glViewport(0, 0, W, H);
    glDisable(GL_DITHER);
    glDepthRangef(.25, 1.);
    if (deep) glEnable(GL_DEPTH_TEST);
    if (leaves) glEnable(GL_SAMPLE_ALPHA_TO_COVERAGE);
    glDepthFunc(GL_GEQUAL);
    glClearDepthf(0);
    glClear((map ? 0 : GL_COLOR_BUFFER_BIT) | (deep ? GL_DEPTH_BUFFER_BIT : 0));
    if (atoi(strchr(argv[5], '/') + 1)) glDrawArraysInstanced(GL_TRIANGLES, 0, 6, 2);
    else glDrawArrays(GL_TRIANGLES, 0, 6);
    if (deep && !map) glInvalidateFramebuffer(GL_FRAMEBUFFER, 1, (GLenum[]){GL_DEPTH_ATTACHMENT});
    glFinish();
    CHECK(!glGetError());
    return 0;
}
