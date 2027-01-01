/* A program for Flyback's shell, and for every other computer with a C compiler. Change whatever you like: it belongs to you (MIT-0).

     hello            says hello
     hello Kim Jo     to everybody by name
     ls | hello -     numbers the lines that come through the pipe  */
#include <stdio.h>
#include <string.h>

int main(int argc, char **argv) {
    if (argc > 1 && !strcmp(argv[1], "-")) {
        char line[1000];
        for (int n = 1; fgets(line, sizeof line, stdin); n++) printf("%4d  %s", n, line);
        return 0;
    }
    if (argc < 2) puts("Hello, world!");
    for (int i = 1; i < argc; i++) printf("Hello, %s!\n", argv[i]);
    return 0;
}
