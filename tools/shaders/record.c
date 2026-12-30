// Draws one picture with an effect:
//   record WIDTH HEIGHT PICTURE EFFECT.frag OUT NUMBERS...
// PICTURE: a texture's pixels as 32 bit words, 768x576. OUT: gets the drawn pixels, or "-" for a target as on the Pi.
// NUMBERS: the ten values of the uniforms frame, amount and more. The other shaders are read from the effect's directory.
#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <GLES3/gl31.h>
// After the other one, which it needs.
#include <GLES2/gl2ext.h>
#include <fcntl.h>
#include <gbm.h>
#include <libgen.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

enum { W = 768, H = 576 };
#define CHECK(x) do { if (!(x)) { fprintf(stderr, "failed: %s (egl %x, gl %x)\n", #x, eglGetError(), glGetError()); exit(1); } } while (0)

static char *load(const char *dir, const char *name) {
    char path[4096];
    snprintf(path, sizeof path, "%s%s%s", dir, *dir ? "/" : "", name);
    FILE *f = fopen(path, "r");
    if (!f) { perror(path); exit(1); }
    char *text = calloc(1, 65536);
    CHECK(fread(text, 1, 65535, f) < 65535);
    fclose(f);
    return text;
}

static void attach(GLuint program, GLenum kind, const char *first, const char *second) {
    GLuint s = glCreateShader(kind);
    glShaderSource(s, 2, (const char *[]){first, second}, 0);
    glCompileShader(s);
    GLint ok;
    glGetShaderiv(s, GL_COMPILE_STATUS, &ok);
    if (!ok) {
        char log[4000];
        glGetShaderInfoLog(s, sizeof log, 0, log);
        fprintf(stderr, "%s\n", log);
        exit(1);
    }
    glAttachShader(program, s);
}

int main(int argc, char **argv) {
    if (argc != 16) { fprintf(stderr, "see the first lines of record.c\n"); return 2; }
    int w = atoi(argv[1]), h = atoi(argv[2]), as_on_pi = !strcmp(argv[5], "-");
    float v[10];
    for (int i = 0; i < 10; i++) v[i] = strtof(argv[6 + i], 0);

    int fd = open("/dev/dri/renderD128", O_RDWR);
    CHECK(fd >= 0);
    struct gbm_device *gbm = gbm_create_device(fd);
    CHECK(gbm);
    EGLDisplay d = eglGetPlatformDisplay(EGL_PLATFORM_GBM_KHR, gbm, 0);
    CHECK(eglInitialize(d, 0, 0));
    eglBindAPI(EGL_OPENGL_ES_API);
    EGLContext c = eglCreateContext(d, EGL_NO_CONFIG_KHR, 0, (EGLint[]){EGL_CONTEXT_MAJOR_VERSION, 3, EGL_CONTEXT_MINOR_VERSION, 1, EGL_NONE});
    CHECK(c && eglMakeCurrent(d, 0, 0, c));

    // Line by line, as a screen reads it.
    struct gbm_bo *bo = gbm_bo_create(gbm, w, h, GBM_FORMAT_XRGB8888, (as_on_pi ? GBM_BO_USE_LINEAR : 0) | GBM_BO_USE_RENDERING);
    CHECK(bo);
    EGLImage image = eglCreateImage(d, 0, EGL_NATIVE_PIXMAP_KHR, bo, 0);
    CHECK(image);
    PFNGLEGLIMAGETARGETRENDERBUFFERSTORAGEOESPROC storage = (void *)eglGetProcAddress("glEGLImageTargetRenderbufferStorageOES");
    GLuint target, buffer, texture, p = glCreateProgram();
    glGenRenderbuffers(1, &target);
    glBindRenderbuffer(GL_RENDERBUFFER, target);
    storage(GL_RENDERBUFFER, image);
    glGenFramebuffers(1, &buffer);
    glBindFramebuffer(GL_FRAMEBUFFER, buffer);
    glFramebufferRenderbuffer(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_RENDERBUFFER, target);
    CHECK(glCheckFramebufferStatus(GL_FRAMEBUFFER) == GL_FRAMEBUFFER_COMPLETE);

    char *path = strdup(argv[4]), *dir = dirname(strdup(argv[4]));
    attach(p, GL_VERTEX_SHADER, load(dir, "full.vert"), "");
    attach(p, GL_FRAGMENT_SHADER, load(dir, "common.glsl"), load("", path));
    glLinkProgram(p);
    GLint ok;
    glGetProgramiv(p, GL_LINK_STATUS, &ok);
    CHECK(ok);
    glUseProgram(p);
    glUniform4fv(glGetUniformLocation(p, "frame"), 1, v);
    glUniform4fv(glGetUniformLocation(p, "amount"), 1, v + 4);
    glUniform2fv(glGetUniformLocation(p, "more"), 1, v + 8);

    static uint32_t pixels[W * H];
    FILE *f = fopen(argv[3], "rb");
    CHECK(f && fread(pixels, 4, W * H, f) == W * H);
    fclose(f);
    glGenTextures(1, &texture);
    glBindTexture(GL_TEXTURE_2D, texture);
    glTexStorage2D(GL_TEXTURE_2D, 1, GL_RGBA8, W, H);
    glTexSubImage2D(GL_TEXTURE_2D, 0, 0, 0, W, H, GL_RGBA, GL_UNSIGNED_BYTE, pixels);
    // The pixels are those of the framebuffer, blue first and nothing in the last byte: the texture unit puts them right.
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_SWIZZLE_R, GL_BLUE);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_SWIZZLE_B, GL_RED);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_SWIZZLE_A, GL_ONE);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);

    glViewport(0, 0, w, h);
    glDisable(GL_DITHER);
    glInvalidateFramebuffer(GL_FRAMEBUFFER, 1, (GLenum[]){GL_COLOR_ATTACHMENT0});
    glDrawArrays(GL_TRIANGLES, 0, 3);
    glFinish();
    CHECK(!glGetError());
    if (!as_on_pi) {
        uint8_t *out = malloc(w * h * 4);
        glReadPixels(0, 0, w, h, GL_RGBA, GL_UNSIGNED_BYTE, out);
        f = fopen(argv[5], "wb");
        CHECK(f && fwrite(out, 4, w * h, f) == (size_t)(w * h));
        fclose(f);
    }
    return 0;
}
