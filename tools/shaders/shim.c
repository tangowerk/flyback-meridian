// Preloaded into record.c: pretends to Mesa to be the graphics chip of a Raspberry Pi 4 (V3D 4.2) and writes every job
// that Mesa submits to a file, with all memory it uses. Addresses are those the job will have on the Pi, where the chip
// runs without its MMU.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>
#include <xf86drm.h>

// Free RAM on every Pi 4; GPU_MEMORY in crates/kernel/src/v3d.rs.
#ifndef BASE
#define BASE 0x20000000u
#endif
// "Offsets" for mmap: this plus the buffer's number << 20.
#define MAGIC 0x7100000000ull
#define MOST 4096

struct buffer {
    uint32_t size, address;
    int fd;
    uint8_t *data;
};
static struct buffer buffers[MOST];
static uint32_t count = 1, next = BASE;
static int jobs;

static struct buffer *get(uint32_t handle) {
    if (!handle || handle >= count) abort();
    return &buffers[handle];
}

static uint32_t create(uint32_t size) {
    if (count == MOST) abort();
    size = (size + 4095) & ~4095u;
    struct buffer *b = &buffers[count];
    b->fd = memfd_create("buffer", 0);
    if (b->fd < 0 || ftruncate(b->fd, size)) abort();
    b->data = mmap(0, size, PROT_READ | PROT_WRITE, MAP_SHARED, b->fd, 0);
    if (b->data == MAP_FAILED) abort();
    b->size = size;
    b->address = next;
    next += size + 4096; // the chip reads a little ahead
    return count++;
}

// For programs that want to know where things will be: the next buffer, and one they have.
uint32_t shim_next(void) { return next; }
uint32_t shim_address(uint32_t handle) { return get(handle)->address; }

void *mmap64(void *at, size_t len, int protection, int flags, int fd, off64_t offset) {
    static void *(*real)(void *, size_t, int, int, int, off64_t);
    if (!real) real = dlsym(RTLD_NEXT, "mmap64");
    if ((uint64_t)offset >= MAGIC && (uint64_t)offset < MAGIC + ((uint64_t)MOST << 20))
        return real(at, len, protection, flags, get((offset - MAGIC) >> 20)->fd, 0);
    return real(at, len, protection, flags, fd, offset);
}

static void put(FILE *f, uint32_t v) { fwrite(&v, 4, 1, f); }

// 10 registers and the number of buffers; for each its address, size, stored bytes and these. The rest is zero.
static void record(const uint32_t *registers, const uint32_t *handles, int n) {
    const char *dir = getenv("RECORD");
    if (!dir) return;
    char name[4096];
    snprintf(name, sizeof name, "%s/job%d.bin", dir, jobs++);
    FILE *f = fopen(name, "wb");
    if (!f) abort();
    for (int i = 0; i < 10; i++) put(f, registers[i]);
    put(f, n);
    for (int i = 0; i < n; i++) {
        struct buffer *b = get(handles[i]);
        uint32_t used = b->size;
        while (used && !b->data[used - 1]) used--;
        used = (used + 3) & ~3u;
        put(f, b->address), put(f, b->size), put(f, used);
        fwrite(b->data, 1, used, f);
    }
    if (fclose(f)) abort();
}

int drmIoctl(int fd, unsigned long request, void *argument) {
    uint32_t *a = argument;
    unsigned number = request & 0xff;
    if (number < 0x40 || number >= 0xa0) return 0; // closing buffers too: no address is used twice
    switch (number - 0x40) {
    case 0: // submit
        record(a, (uint32_t *)(uintptr_t)*(uint64_t *)(a + 10), a[12]);
        return 0;
    case 1: // wait; with FRESH nothing is ready at once, so that no two jobs of a recording share a buffer
        if (getenv("FRESH") && !*(uint64_t *)(a + 2)) { errno = ETIME; return -1; }
        return 0;
    case 2: // create
        a[2] = create(a[0]);
        a[3] = get(a[2])->address;
        return 0;
    case 3: // where to map
        *(uint64_t *)(a + 2) = MAGIC + ((uint64_t)a[0] << 20);
        return 0;
    case 4: { // what the chip says of itself
        static const uint64_t values[] = {0x45, 0x000e1124, 0x100, 0xe00, 0x04443356, 0x81001422, 0x40078121, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0};
        if (a[0] < sizeof values / sizeof *values) {
            *(uint64_t *)(a + 2) = values[a[0]];
            return 0;
        }
        break;
    }
    case 5: // address of a buffer
        a[1] = get(a[0])->address;
        return 0;
    }
    // Copies by other units would be missing in the recording: Mesa hears that they failed.
    errno = EINVAL;
    return -1;
}

drmVersionPtr drmGetVersion(int fd) {
    drmVersionPtr v = calloc(1, sizeof *v);
    v->version_major = 1;
    v->name = strdup("v3d"), v->name_len = 3;
    v->date = strdup("0"), v->desc = strdup("v3d");
    return v;
}
void drmFreeVersion(drmVersionPtr v) { free(v); }
int drmGetCap(int fd, uint64_t what, uint64_t *value) {
    *value = what == DRM_CAP_SYNCOBJ || what == DRM_CAP_PRIME ? 3 : 0;
    return 0;
}
int drmPrimeHandleToFD(int fd, uint32_t handle, uint32_t flags, int *out) { return (*out = dup(get(handle)->fd)) < 0 ? -1 : 0; }
int drmPrimeFDToHandle(int fd, int prime, uint32_t *handle) {
    struct stat want, is;
    fstat(prime, &want);
    for (*handle = 1; *handle < count; ++*handle)
        if (!fstat(get(*handle)->fd, &is) && is.st_ino == want.st_ino) return 0;
    errno = EINVAL;
    return -1;
}
int drmSyncobjCreate(int fd, uint32_t flags, uint32_t *handle) {
    static uint32_t last;
    *handle = ++last;
    return 0;
}
int drmSyncobjDestroy(int fd, uint32_t handle) { return 0; }
int drmSyncobjWait(int fd, uint32_t *handles, unsigned n, int64_t timeout, unsigned flags, uint32_t *first) { return 0; }
int drmSyncobjReset(int fd, const uint32_t *handles, uint32_t n) { return 0; }
int drmSyncobjSignal(int fd, const uint32_t *handles, uint32_t n) { return 0; }
int drmSyncobjExportSyncFile(int fd, uint32_t handle, int *file) { return (*file = open("/dev/null", O_RDONLY)) < 0 ? -1 : 0; }
int drmSyncobjImportSyncFile(int fd, uint32_t handle, int file) { return 0; }
