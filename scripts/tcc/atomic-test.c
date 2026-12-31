/* Built on this PC by the new tcc: what atomic.c is for, with several threads. (`small++` would not do: TinyCC makes that as if it were no atomic.) */
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>

static atomic_int number;
static atomic_llong large;
static atomic_flag flag = ATOMIC_FLAG_INIT;
static _Atomic unsigned char small;
static _Atomic unsigned short middle;
static long plain;

static void *add(void *unused) {
    for (int i = 0; i < 20000; i++) {
        atomic_fetch_add(&number, 1);
        atomic_fetch_sub_explicit(&large, 3, memory_order_relaxed);
        atomic_fetch_add(&small, 1);
        atomic_fetch_add(&middle, 3);
        while (atomic_flag_test_and_set(&flag));
        plain++;
        atomic_flag_clear(&flag);
    }
    return 0;
}

int main(void) {
    pthread_t all[4];
    for (int i = 0; i < 4; i++) pthread_create(&all[i], 0, add, 0);
    for (int i = 0; i < 4; i++) pthread_join(all[i], 0);
    int old = 80000;
    _Bool good = atomic_compare_exchange_strong(&number, &old, 7), bad = atomic_compare_exchange_strong(&number, &old, 8);
    atomic_thread_fence(memory_order_seq_cst);
    printf("%d %d %d %lld %d %d %ld %d\n", good, bad, old, atomic_load(&large), small, middle, plain, atomic_exchange(&number, 1));
    return 0;
}
