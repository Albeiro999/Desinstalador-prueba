// Reloj lento para grabar la demo: con LENTO=4 el programa cree que pasa un segundo cada cuatro. Se
// graba despacio y a buen tamaño, y luego el vídeo se acelera: sale fluido aunque dibuje la CPU.
//   gcc -shared -fPIC -O2 -o lento.so lento.c -ldl
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdlib.h>
#include <time.h>

typedef int (*gettime_t)(clockid_t, struct timespec *);
typedef int (*csleep_t)(clockid_t, int, const struct timespec *, struct timespec *);
static gettime_t real_gettime;
static csleep_t real_csleep;
static double factor = 1, base;

static double sec(const struct timespec *t) { return t->tv_sec + t->tv_nsec / 1e9; }
static struct timespec spec(double s) {
    if (s < 0) s = 0;
    struct timespec t = { (time_t)s, 0 };
    t.tv_nsec = (long)((s - t.tv_sec) * 1e9);
    return t;
}

__attribute__((constructor)) static void start(void) {
    const char *f = getenv("LENTO");
    struct timespec t;
    real_gettime = (gettime_t)dlsym(RTLD_NEXT, "clock_gettime");
    real_csleep = (csleep_t)dlsym(RTLD_NEXT, "clock_nanosleep");
    real_gettime(CLOCK_MONOTONIC, &t);
    base = sec(&t);
    if (f && atof(f) > 0) factor = atof(f);
}

int clock_gettime(clockid_t id, struct timespec *out) {
    if (!real_gettime) real_gettime = (gettime_t)dlsym(RTLD_NEXT, "clock_gettime");
    int r = real_gettime(id, out);
    if (r == 0 && id == CLOCK_MONOTONIC) *out = spec(base + (sec(out) - base) / factor);
    return r;
}

int clock_nanosleep(clockid_t id, int flags, const struct timespec *want, struct timespec *rest) {
    struct timespec t = flags & TIMER_ABSTIME ? spec(base + (sec(want) - base) * factor) : spec(sec(want) * factor);
    return real_csleep(id, flags, &t, rest);
}

int nanosleep(const struct timespec *want, struct timespec *rest) {
    struct timespec t = spec(sec(want) * factor);
    return real_csleep(CLOCK_REALTIME, 0, &t, rest);
}
