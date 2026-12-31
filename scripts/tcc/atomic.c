/* SPDX-License-Identifier: MIT-0
 * What TinyCC calls for <stdatomic.h>, in libtcc1.a, which every program built with it links. TinyCC has a file for that from GCC's libatomic, whose
 * licence is another one. Built with clang (zig cc), whose own words for the same have these names already, so each gets its name by a label.
 * Always in the strictest order: that is right for each that is asked for. */

typedef unsigned char u1;
typedef unsigned short u2;
typedef unsigned int u4;
typedef unsigned long long u8;

#define NAMED(name) __asm__(name)

#define SIZE(n) \
    u##n load_##n(const volatile void *at, int order) NAMED("__atomic_load_" #n); \
    u##n load_##n(const volatile void *at, int order) { return __atomic_load_n((const volatile u##n *)at, __ATOMIC_SEQ_CST); } \
    void store_##n(volatile void *at, u##n new, int order) NAMED("__atomic_store_" #n); \
    void store_##n(volatile void *at, u##n new, int order) { __atomic_store_n((volatile u##n *)at, new, __ATOMIC_SEQ_CST); } \
    _Bool change_##n(volatile void *at, void *old, u##n new, _Bool weak, int good, int bad) NAMED("__atomic_compare_exchange_" #n); \
    _Bool change_##n(volatile void *at, void *old, u##n new, _Bool weak, int good, int bad) { \
        return __atomic_compare_exchange_n((volatile u##n *)at, (u##n *)old, new, 0, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST); \
    } \
    _Bool set_##n(volatile void *at, int order) NAMED("__atomic_test_and_set_" #n); \
    _Bool set_##n(volatile void *at, int order) { return __atomic_exchange_n((volatile u##n *)at, 1, __ATOMIC_SEQ_CST) != 0; }

SIZE(1)
SIZE(2)
SIZE(4)
SIZE(8)

void thread_fence(int order) NAMED("atomic_thread_fence");
void thread_fence(int order) { __atomic_thread_fence(__ATOMIC_SEQ_CST); }
void signal_fence(int order) NAMED("atomic_signal_fence");
void signal_fence(int order) { __atomic_signal_fence(__ATOMIC_SEQ_CST); }

_Bool flag_set(volatile void *at) NAMED("atomic_flag_test_and_set");
_Bool flag_set(volatile void *at) { return set_1(at, 0); }
_Bool flag_set_in(volatile void *at, int order) NAMED("atomic_flag_test_and_set_explicit");
_Bool flag_set_in(volatile void *at, int order) { return set_1(at, 0); }
void flag_clear(volatile void *at) NAMED("atomic_flag_clear");
void flag_clear(volatile void *at) { store_1(at, 0, 0); }
void flag_clear_in(volatile void *at, int order) NAMED("atomic_flag_clear_explicit");
void flag_clear_in(volatile void *at, int order) { store_1(at, 0, 0); }
