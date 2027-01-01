/* Whom a name in the internet belongs to: domain example.org, or domain -h whois.nic.ch example.ch to ask this server.

   An example of a program that calls other computers. The file /dev/tcp/HOST/PORT is one of Flyback (and of bash), other systems want a socket.

   SPDX-License-Identifier: MIT-0
   Copyright 2026 tangowerk */
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <strings.h>
#include <unistd.h>

/* Asks this server and shows the answer. The name of the one that knows more, if it says so, comes back in `next`. */
static int ask(const char *server, const char *name, char next[256]) {
    char text[1024];
    snprintf(text, sizeof text, "/dev/tcp/%s/43", server);
    int line = open(text, O_RDWR);
    if (line < 0) return perror(server), 1;
    dprintf(line, "%s\r\n", name);

    FILE *in = fdopen(line, "r");
    printf("[%s]\n", server);
    while (fgets(text, sizeof text, in)) {
        text[strcspn(text, "\r\n")] = 0;
        puts(text);
        if (!strncasecmp(text, "refer:", 6)) sscanf(text + 6, "%255s", next);
    }
    fclose(in);
    return 0;
}

int main(int argc, char **argv) {
    char next[256] = "";
    if (argc == 4 && !strcmp(argv[1], "-h")) return ask(argv[2], argv[3], next);
    if (argc != 2) return fputs("Use: domain [-h server] name\n", stderr), 2;
    /* This one knows who has the end of the name. */
    if (ask("whois.iana.org", argv[1], next)) return 1;
    return *next ? putchar('\n'), ask(next, argv[1], next) : 0;
}
