#ifndef DOLOS_SHIM_ASSERT_H
#define DOLOS_SHIM_ASSERT_H
#ifndef __cplusplus
#define static_assert _Static_assert
#endif
#ifdef NDEBUG
#define assert(x) ((void)0)
#else
_Noreturn void __assert_fail(const char *, const char *, int, const char *);
#define assert(x) ((void)((x) || (__assert_fail(#x, __FILE__, __LINE__, __func__), 0)))
#endif
#endif
