/* The primes that a number is made of: factor 360, or numbers through a pipe: seq 10 | factor

   SPDX-License-Identifier: MIT-0
   Copyright 2026 tangowerk */
#include <errno.h>
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>

static int factor(const char *word) {
    char *end;
    errno = 0;
    uint64_t n = strtoull(word, &end, 10);
    if (errno || *end || end == word || *word == '-') {
        fprintf(stderr, "factor: %s: not a number that I can take\n", word);
        return 1;
    }
    printf("%" PRIu64 ":", n);
    for (uint64_t p = 2; p <= n / p; p += 1 + (p > 2))
        for (; n % p == 0; n /= p) printf(" %" PRIu64, p);
    if (n > 1) printf(" %" PRIu64, n);
    putchar('\n');
    return 0;
}

int main(int argc, char **argv) {
    int wrong = 0;
    char word[64];
    for (int i = 1; i < argc; i++) wrong |= factor(argv[i]);
    if (argc < 2)
        while (scanf("%63s", word) == 1) wrong |= factor(word);
    return wrong;
}
