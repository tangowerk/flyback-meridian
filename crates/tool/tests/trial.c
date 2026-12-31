/* What programs do, and what they shouldn't: for scripts/qemu-test.py and scripts/app_test.py. */
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <poll.h>
#include <setjmp.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

static jmp_buf back;
static void on(int s) { longjmp(back, s); }

static int deep(int n) {
    volatile char some[4096];
    some[n % 4096] = 1;
    return deep(n + 1) + some[0];
}

int main(int argc, char **argv) {
    const char *does = argc > 1 ? argv[1] : "", *with = argc > 2 ? argv[2] : "";
    char line[4096];
#define IS(what) (!strcmp(does, what))
    if (IS("words")) {
        for (int i = 2; i < argc; i++) printf("<%s>", argv[i]);
        printf(" in %s, home %s, tty %d%d%d\n", getcwd(line, sizeof line), getenv("HOME"), isatty(0), isatty(1), isatty(2));
    } else if (IS("exit")) {
        exit(atoi(with));
    } else if (IS("both")) {
        puts("out");
        fflush(stdout);
        fputs("wrong\n", stderr);
        puts("out again");
    } else if (IS("math")) {
        printf("%.10f %.10f %s\n", sqrt(2), pow(2, 0.1), strerror(ENOENT));
    } else if (IS("list")) {
        DIR *d = opendir(with);
        struct dirent *e;
        if (!d) return perror(with), 1;
        while ((e = readdir(d)))
            if (*e->d_name != '.') puts(e->d_name);
        closedir(d);
    } else if (IS("write")) {
        FILE *f = fopen(with, "w");
        long n = argc > 3 ? atol(argv[3]) : 1;
        struct stat s;
        if (!f) return perror(with), 1;
        for (long i = 0; i < n; i++) fprintf(f, "line %ld\n", i);
        if (fclose(f) || stat(with, &s)) return perror(with), 1;
        printf("%ld bytes\n", (long)s.st_size);
    } else if (IS("change")) {
        FILE *f = fopen(with, "r+");
        if (!f || fseek(f, 5, SEEK_SET) || fputs("NINE", f) < 0 || fclose(f)) return perror(with), 1;
        f = fopen(with, "a");
        if (!f || fputs("the end\n", f) < 0 || fclose(f)) return perror(with), 1;
    } else if (IS("sum")) {
        FILE *f = fopen(with, "r");
        unsigned sum = 0;
        int c;
        if (!f) return perror(with), 1;
        while ((c = getc(f)) != EOF) sum = sum * 31 + (unsigned)c;
        printf("%08x\n", sum);
    } else if (IS("remove")) {
        if (remove(with)) return perror(with), 1;
    } else if (IS("eat")) {
        size_t n = 0;
        for (volatile char *p; (p = malloc(1 << 20)); n++)
            for (int i = 0; i < 1 << 20; i += 4096) p[i] = 1;
        printf("%zu MB\n", n);
    } else if (IS("work")) {
        clock_t from = clock();
        volatile double x = 0;
        for (long i = 1; i <= atol(with) * 1000000; i++) x += 1.0 / (double)i;
        printf("%f\n", x);
        fprintf(stderr, "%ld us\n", (long)(clock() - from) * 1000000 / CLOCKS_PER_SEC);
    } else if (IS("sleep")) {
        sleep((unsigned)atoi(with));
    } else if (IS("raise")) {
        signal(SIGABRT, on);
        if (!setjmp(back)) raise(SIGABRT);
        puts("came back");
    } else if (IS("abort")) {
        abort();
    } else if (IS("null")) {
        volatile int *volatile nowhere = NULL;
        *nowhere = 1;
    } else if (IS("kernel")) {
        printf("%d\n", *(volatile int *)0x80000);
    } else if (IS("code")) {
        __asm__(".inst 0");
    } else if (IS("system")) {
        __asm__("mrs x0, sctlr_el1" ::: "x0");
    } else if (IS("deep")) {
        return deep(0);
    } else if (IS("call")) {
        /* call HOST PORT WORD: says it and shows what comes, while it also listens to its input. */
        snprintf(line, sizeof line, "/dev/tcp/%s/%s", with, argv[3]);
        int n = open(line, O_RDWR);
        if (n < 0) return perror(line), 1;
        dprintf(n, "%s\n", argv[4]);
        struct pollfd both[2] = {{.fd = n, .events = POLLIN}, {.fd = 0, .events = POLLIN}};
        ssize_t got = 1;
        while (got > 0 && poll(both, 2, 10000) > 0) {
            if (both[1].revents) {
                if ((got = read(0, line, sizeof line)) > 0) write(n, line, (size_t)got);
                else both[1].fd = -1, got = 1;
            }
            if (both[0].revents && (got = read(n, line, sizeof line)) > 0) write(1, line, (size_t)got);
        }
        close(n);
    } else if (IS("spin")) {
        for (;;) __asm__("");
    } else if (IS("upper")) {
        while (fgets(line, sizeof line, stdin)) {
            for (char *c = line; *c; c++) *c -= *c >= 'a' && *c <= 'z' ? 32 : 0;
            fputs(line, stdout);
        }
    } else {
        fprintf(stderr, "trial: what?\n");
        return 2;
    }
    return 0;
}
