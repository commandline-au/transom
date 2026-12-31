// allocprof: a minimal heap profiler for one process, loaded with
// LD_PRELOAD or /etc/ld.so.preload. Active only in the process whose
// executable path ends with ALLOCPROF_EXE; elsewhere every call goes
// straight to glibc. Tracks every live allocation by its call stack
// (frame-pointer walk, so everything must be built with frame pointers)
// and writes the stacks holding the most live bytes to
// /tmp/allocprof.txt every ALLOCPROF_EVERY seconds (snapshots appended).
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>

#ifndef ALLOCPROF_EXE
#define ALLOCPROF_EXE "/transom-compositor"
#endif
#define EVERY 120
#define DEPTH 14
#define SKIP 1
#define PTR_BITS 22
#define NPTR (1u << PTR_BITS)
#define SITE_BITS 17
#define NSITE (1u << SITE_BITS)
#define TOP 80

extern void *__libc_malloc(size_t);
extern void *__libc_calloc(size_t, size_t);
extern void *__libc_realloc(void *, size_t);
extern void __libc_free(void *);
extern void *__libc_memalign(size_t, size_t);

struct site {
    uint64_t hash;
    uintptr_t frames[DEPTH];
    int64_t live_bytes;
    int64_t live_count;
    uint64_t allocs;
};
struct ent {
    uintptr_t ptr; // 0 empty, 1 tombstone
    uint32_t size;
    uint32_t site;
};

static int active;
static volatile int lock_word;
static __thread int busy __attribute__((tls_model("initial-exec")));
static struct ent *ptrs;
static struct site *sites;
static uint32_t nsites;
static uint64_t dropped;

static void lock(void) {
    while (__atomic_exchange_n(&lock_word, 1, __ATOMIC_ACQUIRE))
        while (__atomic_load_n(&lock_word, __ATOMIC_RELAXED)) __builtin_ia32_pause();
}
static void unlock(void) { __atomic_store_n(&lock_word, 0, __ATOMIC_RELEASE); }

static inline uint64_t mix(uint64_t x) {
    x ^= x >> 33; x *= 0xff51afd7ed558ccdULL; x ^= x >> 33; x *= 0xc4ceb9fe1a85ec53ULL; x ^= x >> 33;
    return x;
}

// Walks the frame-pointer chain from our caller. Stops at anything that
// doesn't look like a frame on this stack.
static int walk(uintptr_t *out) {
    uintptr_t *fp = (uintptr_t *)__builtin_frame_address(0);
    uintptr_t start = (uintptr_t)fp;
    int n = 0, skipped = 0;
    for (int i = 0; i < DEPTH + SKIP + 1 && n < DEPTH; i++) {
        uintptr_t f = (uintptr_t)fp;
        if (f < start || f - start > (8u << 20) || (f & 7)) break;
        uintptr_t ret = fp[1];
        uintptr_t *next = (uintptr_t *)fp[0];
        if (ret < 4096) break;
        if (skipped < SKIP) skipped++;
        else out[n++] = ret;
        if ((uintptr_t)next <= f) break;
        fp = next;
    }
    return n;
}

static uint32_t site_for(uintptr_t *frames, int n) {
    uint64_t h = 1469598103934665603ULL;
    for (int i = 0; i < n; i++) h = mix(h ^ frames[i]);
    if (!h) h = 1;
    uint32_t i = (uint32_t)h & (NSITE - 1);
    for (uint32_t probe = 0; probe < NSITE; probe++, i = (i + 1) & (NSITE - 1)) {
        struct site *s = &sites[i];
        if (s->hash == h) return i;
        if (s->hash == 0) {
            if (nsites > NSITE * 3 / 4) return UINT32_MAX;
            s->hash = h;
            memset(s->frames, 0, sizeof s->frames);
            memcpy(s->frames, frames, n * sizeof *frames);
            nsites++;
            return i;
        }
    }
    return UINT32_MAX;
}

static void track(void *p, size_t size) {
    if (!p || busy) return;
    busy = 1;
    uintptr_t frames[DEPTH];
    int n = walk(frames);
    lock();
    uint32_t s = site_for(frames, n);
    if (s != UINT32_MAX) {
        uint32_t i = (uint32_t)mix((uintptr_t)p) & (NPTR - 1);
        uint32_t probe;
        for (probe = 0; probe < 64; probe++, i = (i + 1) & (NPTR - 1)) {
            if (ptrs[i].ptr <= 1) {
                ptrs[i].ptr = (uintptr_t)p;
                ptrs[i].size = size > UINT32_MAX ? UINT32_MAX : (uint32_t)size;
                ptrs[i].site = s;
                sites[s].live_bytes += size;
                sites[s].live_count++;
                sites[s].allocs++;
                break;
            }
        }
        if (probe == 64) dropped++;
    } else {
        dropped++;
    }
    unlock();
    busy = 0;
}

static void untrack(void *p) {
    if (!p || busy) return;
    lock();
    uint32_t i = (uint32_t)mix((uintptr_t)p) & (NPTR - 1);
    for (uint32_t probe = 0; probe < 64; probe++, i = (i + 1) & (NPTR - 1)) {
        if (ptrs[i].ptr == (uintptr_t)p) {
            struct site *s = &sites[ptrs[i].site];
            s->live_bytes -= ptrs[i].size;
            s->live_count--;
            ptrs[i].ptr = 1;
            break;
        }
        if (ptrs[i].ptr == 0) break;
    }
    unlock();
}

void *malloc(size_t n) {
    void *p = __libc_malloc(n);
    if (active) track(p, n);
    return p;
}
void *calloc(size_t a, size_t b) {
    void *p = __libc_calloc(a, b);
    if (active) track(p, a * b);
    return p;
}
void *realloc(void *old, size_t n) {
    if (active && old) untrack(old);
    void *p = __libc_realloc(old, n);
    if (active) {
        if (p) track(p, n);
        else if (old && n) track(old, 0); // failed: old kept (size unknown)
    }
    return p;
}
void *reallocarray(void *old, size_t a, size_t b) {
    size_t n;
    if (__builtin_mul_overflow(a, b, &n)) { errno = ENOMEM; return NULL; }
    return realloc(old, n);
}
void free(void *p) {
    if (active && p) untrack(p);
    __libc_free(p);
}
void *memalign(size_t al, size_t n) {
    void *p = __libc_memalign(al, n);
    if (active) track(p, n);
    return p;
}
void *aligned_alloc(size_t al, size_t n) { return memalign(al, n); }
int posix_memalign(void **out, size_t al, size_t n) {
    void *p = __libc_memalign(al, n);
    if (!p) return ENOMEM;
    if (active) track(p, n);
    *out = p;
    return 0;
}
void *valloc(size_t n) { return memalign(sysconf(_SC_PAGESIZE), n); }

static struct site snap[NSITE];

static int by_live(const void *a, const void *b) {
    const struct site *x = a, *y = b;
    return (y->live_bytes > x->live_bytes) - (y->live_bytes < x->live_bytes);
}

static char buf[1 << 16];

static void dump(int number) {
    busy = 1;
    lock();
    uint32_t k = 0;
    for (uint32_t i = 0; i < NSITE; i++)
        if (sites[i].hash && sites[i].live_count) snap[k++] = sites[i];
    uint64_t lost = dropped;
    unlock();
    qsort(snap, k, sizeof *snap, by_live);
    int64_t total = 0;
    for (uint32_t i = 0; i < k; i++) total += snap[i].live_bytes;
    int fd = open("/tmp/allocprof.txt", O_WRONLY | O_CREAT | O_APPEND, 0644);
    if (fd >= 0) {
        struct timespec ts;
        clock_gettime(CLOCK_MONOTONIC, &ts);
        int len = snprintf(buf, sizeof buf, "SNAP %d up=%ld sites=%u live_total=%lld dropped=%llu\n", number, (long)ts.tv_sec, k, (long long)total, (unsigned long long)lost);
        write(fd, buf, len);
        for (uint32_t i = 0; i < k && i < TOP; i++) {
            len = snprintf(buf, sizeof buf, "S %lld %lld %llu |", (long long)snap[i].live_bytes, (long long)snap[i].live_count, (unsigned long long)snap[i].allocs);
            for (int f = 0; f < DEPTH && snap[i].frames[f]; f++)
                len += snprintf(buf + len, sizeof buf - len, " %lx", (unsigned long)snap[i].frames[f]);
            buf[len++] = '\n';
            write(fd, buf, len);
        }
        close(fd);
    }
    busy = 0;
}

static void *dumper(void *arg) {
    (void)arg;
    // The memory map, once, for turning addresses into file offsets.
    busy = 1;
    int in = open("/proc/self/maps", O_RDONLY), out = open("/tmp/allocprof-maps.txt", O_WRONLY | O_CREAT | O_TRUNC, 0644);
    if (in >= 0 && out >= 0) {
        ssize_t r;
        while ((r = read(in, buf, sizeof buf)) > 0) write(out, buf, r);
    }
    if (in >= 0) close(in);
    if (out >= 0) close(out);
    busy = 0;
    for (int n = 1;; n++) {
        sleep(EVERY);
        dump(n);
    }
    return NULL;
}

__attribute__((constructor)) static void init(void) {
    char exe[512];
    ssize_t n = readlink("/proc/self/exe", exe, sizeof exe - 1);
    if (n <= 0) return;
    exe[n] = 0;
    size_t want = strlen(ALLOCPROF_EXE);
    if ((size_t)n < want || strcmp(exe + n - want, ALLOCPROF_EXE) != 0) return;
    ptrs = mmap(NULL, sizeof(struct ent) * NPTR, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE, -1, 0);
    sites = mmap(NULL, sizeof(struct site) * NSITE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE, -1, 0);
    if (ptrs == MAP_FAILED || sites == MAP_FAILED) return;
    busy = 1;
    pthread_t t;
    pthread_create(&t, NULL, dumper, NULL);
    busy = 0;
    active = 1;
}
