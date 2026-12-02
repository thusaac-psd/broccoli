#ifndef DOLOS_SHIM_TIME_H
#define DOLOS_SHIM_TIME_H
typedef long long time_t;
typedef long long clock_t;
struct timespec { time_t tv_sec; long tv_nsec; };
typedef const struct __clockid *clockid_t;
extern const struct __clockid _CLOCK_MONOTONIC;
#define CLOCK_MONOTONIC (&_CLOCK_MONOTONIC)
int clock_gettime(clockid_t, struct timespec *);
#endif
