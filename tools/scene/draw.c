// Draws a few triangles with a pair of shaders, for tools/scene/make.py to record what Mesa makes of them:
//   draw VERT FRAG STRIDE FORMATS FIRST STEP SAMPLES
// FORMATS: a letter per attribute (3, 4: floats; n: four signed bytes from -1 to 1; u: four bytes from 0 to 1).
// Every float in every uniform gets a number of its own: FIRST + i * STEP. Prints "NAME FIRST_INDEX COUNT".
#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <GLES3/gl31.h>
#include <GLES2/gl2ext.h>
#include <fcntl.h>
#include <gbm.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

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
    if (!ok) {
        char log[4000];
        glGetShaderInfoLog(s, sizeof log, 0, log);
        fprintf(stderr, "%s: %s\n", path, log);
        exit(1);
    }
    glAttachShader(program, s);
}

int main(int argc, char **argv) {
    if (argc != 8) { fprintf(stderr, "see the first lines of draw.c\n"); return 2; }
    int stride = atoi(argv[3]), samples = atoi(argv[7]);
    float first = strtof(argv[5], 0), step = strtof(argv[6], 0);
    int fd = open("/dev/dri/renderD128", O_RDWR);
    CHECK(fd >= 0);
    struct gbm_device *gbm = gbm_create_device(fd);
    CHECK(gbm);
    EGLDisplay d = eglGetPlatformDisplay(EGL_PLATFORM_GBM_KHR, gbm, 0);
    CHECK(eglInitialize(d, 0, 0));
    eglBindAPI(EGL_OPENGL_ES_API);
    EGLContext c = eglCreateContext(d, EGL_NO_CONFIG_KHR, 0, (EGLint[]){EGL_CONTEXT_MAJOR_VERSION, 3, EGL_CONTEXT_MINOR_VERSION, 1, EGL_NONE});
    CHECK(c && eglMakeCurrent(d, 0, 0, c));

    // As the pages of the screen: lines one after the other, blue first.
    struct gbm_bo *bo = gbm_bo_create(gbm, W, H, GBM_FORMAT_XRGB8888, GBM_BO_USE_LINEAR | GBM_BO_USE_RENDERING);
    CHECK(bo);
    EGLImage image = eglCreateImage(d, 0, EGL_NATIVE_PIXMAP_KHR, bo, 0);
    CHECK(image);
    PFNGLEGLIMAGETARGETRENDERBUFFERSTORAGEOESPROC storage = (void *)eglGetProcAddress("glEGLImageTargetRenderbufferStorageOES");
    PFNGLEGLIMAGETARGETTEXTURE2DOESPROC as_texture = (void *)eglGetProcAddress("glEGLImageTargetTexture2DOES");
    PFNGLFRAMEBUFFERTEXTURE2DMULTISAMPLEEXTPROC multisampled = (void *)eglGetProcAddress("glFramebufferTexture2DMultisampleEXT");
    PFNGLRENDERBUFFERSTORAGEMULTISAMPLEEXTPROC store_multisampled = (void *)eglGetProcAddress("glRenderbufferStorageMultisampleEXT");
    GLuint target, depth, buffer, texture, program = glCreateProgram(), vertices, indices;
    glGenFramebuffers(1, &buffer);
    glBindFramebuffer(GL_FRAMEBUFFER, buffer);
    if (samples) {
        glGenTextures(1, &texture);
        glBindTexture(GL_TEXTURE_2D, texture);
        as_texture(GL_TEXTURE_2D, image);
        multisampled(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, texture, 0, samples);
    } else {
        glGenRenderbuffers(1, &target);
        glBindRenderbuffer(GL_RENDERBUFFER, target);
        storage(GL_RENDERBUFFER, image);
        glFramebufferRenderbuffer(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_RENDERBUFFER, target);
    }
    glGenRenderbuffers(1, &depth);
    glBindRenderbuffer(GL_RENDERBUFFER, depth);
    if (samples) store_multisampled(GL_RENDERBUFFER, samples, GL_DEPTH_COMPONENT32F, W, H);
    else glRenderbufferStorage(GL_RENDERBUFFER, GL_DEPTH_COMPONENT32F, W, H);
    glFramebufferRenderbuffer(GL_FRAMEBUFFER, GL_DEPTH_ATTACHMENT, GL_RENDERBUFFER, depth);
    CHECK(glCheckFramebufferStatus(GL_FRAMEBUFFER) == GL_FRAMEBUFFER_COMPLETE);

    attach(program, GL_VERTEX_SHADER, argv[1]);
    attach(program, GL_FRAGMENT_SHADER, argv[2]);
    glLinkProgram(program);
    GLint ok, count;
    glGetProgramiv(program, GL_LINK_STATUS, &ok);
    CHECK(ok);
    glUseProgram(program);
    glGetProgramiv(program, GL_ACTIVE_UNIFORMS, &count);
    for (int i = 0, n = 0; i < count; i++) {
        char name[100];
        GLint size;
        GLenum type;
        glGetActiveUniform(program, i, sizeof name, 0, &size, &type, name);
        int each = type == GL_FLOAT ? 1 : type == GL_FLOAT_VEC2 ? 2 : type == GL_FLOAT_VEC3 ? 3 : 4;
        CHECK(size == 1 && (each < 4 || type == GL_FLOAT_VEC4));
        float v[4];
        for (int k = 0; k < 4; k++) v[k] = first + (n + k) * step;
        GLint at = glGetUniformLocation(program, name);
        if (each == 1) glUniform1fv(at, 1, v);
        if (each == 2) glUniform2fv(at, 1, v);
        if (each == 3) glUniform3fv(at, 1, v);
        if (each == 4) glUniform4fv(at, 1, v);
        printf("%s %d %d\n", name, n, each);
        n += each;
    }

    glGenBuffers(1, &vertices);
    glBindBuffer(GL_ARRAY_BUFFER, vertices);
    glBufferData(GL_ARRAY_BUFFER, stride * 6, calloc(6, stride), GL_STATIC_DRAW);
    size_t at = 0;
    for (int i = 0; argv[4][i]; i++) {
        char kind = argv[4][i];
        int floats = kind == '3' ? 3 : kind == '4' ? 4 : 0;
        glVertexAttribPointer(i, floats ? floats : 4, floats ? GL_FLOAT : kind == 'n' ? GL_BYTE : GL_UNSIGNED_BYTE, !floats, stride, (void *)at);
        glEnableVertexAttribArray(i);
        at += floats ? floats * 4 : 4;
    }
    CHECK(at <= (size_t)stride);
    glGenBuffers(1, &indices);
    glBindBuffer(GL_ELEMENT_ARRAY_BUFFER, indices);
    glBufferData(GL_ELEMENT_ARRAY_BUFFER, 24, (uint32_t[]){0, 1, 2, 3, 4, 5}, GL_STATIC_DRAW);

    glViewport(0, 0, W, H);
    glDisable(GL_DITHER);
    glDepthRangef(.25, 1.);
    glEnable(GL_DEPTH_TEST);
    glDepthFunc(GL_GEQUAL);
    glEnable(GL_CULL_FACE);
    glClearColor(0, 0, 0, 0);
    glClearDepthf(0);
    glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
    glDrawElements(GL_TRIANGLES, 6, GL_UNSIGNED_INT, 0);
    glInvalidateFramebuffer(GL_FRAMEBUFFER, 1, (GLenum[]){GL_DEPTH_ATTACHMENT});
    glFinish();
    CHECK(!glGetError());
    return 0;
}
