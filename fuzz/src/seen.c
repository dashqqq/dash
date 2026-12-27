// What the compiler calls at every branch of the code that is tested. It is written in C so
// that it is not itself watched.
#include <stdint.h>

#define PLACES 65536
#define VALUES 1024

uint8_t dash_seen[PLACES];
uint64_t dash_values[VALUES];
uint32_t dash_values_at;

// The names that the compiler expects around its own list.
#pragma section(".SCOV$GA", read, write)
#pragma section(".SCOV$GZ", read, write)
__declspec(allocate(".SCOV$GA")) uint64_t __start___sancov_guards = 0;
__declspec(allocate(".SCOV$GZ")) uint32_t __stop___sancov_guards = 0;

void __sanitizer_cov_trace_pc_guard_init(uint32_t *start, uint32_t *stop) {
    (void)start;
    (void)stop;
}

void __sanitizer_cov_trace_pc_guard(uint32_t *guard) {
    uint8_t *place = &dash_seen[((uintptr_t)guard >> 2) % PLACES];
    if (*place != 255) ++*place;
}

// Numbers that the code compares with are worth trying.
static void value(uint64_t one, uint64_t two) {
    if (one != two && one > 255) dash_values[dash_values_at++ % VALUES] = one;
    if (one != two && two > 255) dash_values[dash_values_at++ % VALUES] = two;
}

void __sanitizer_cov_trace_cmp1(uint8_t a, uint8_t b) { (void)a; (void)b; }
void __sanitizer_cov_trace_cmp2(uint16_t a, uint16_t b) { value(a, b); }
void __sanitizer_cov_trace_cmp4(uint32_t a, uint32_t b) { value(a, b); }
void __sanitizer_cov_trace_cmp8(uint64_t a, uint64_t b) { value(a, b); }
void __sanitizer_cov_trace_const_cmp1(uint8_t a, uint8_t b) { (void)a; (void)b; }
void __sanitizer_cov_trace_const_cmp2(uint16_t a, uint16_t b) { value(a, b); }
void __sanitizer_cov_trace_const_cmp4(uint32_t a, uint32_t b) { value(a, b); }
void __sanitizer_cov_trace_const_cmp8(uint64_t a, uint64_t b) { value(a, b); }
void __sanitizer_cov_trace_switch(uint64_t given, uint64_t *cases) {
    for (uint64_t i = 0; i < cases[0] && i < 64; i++) value(cases[2 + i], given);
}
