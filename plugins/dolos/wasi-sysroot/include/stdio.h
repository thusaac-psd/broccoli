#ifndef DOLOS_SHIM_STDIO_H
#define DOLOS_SHIM_STDIO_H
#include <stdarg.h>
#include <stddef.h>
typedef struct _IO_FILE FILE;
extern FILE *const stderr;
#define stderr (stderr)
int fprintf(FILE *, const char *, ...);
int printf(const char *, ...);
int snprintf(char *, size_t, const char *, ...);
int vsnprintf(char *, size_t, const char *, va_list);
int fputs(const char *, FILE *);
int fputc(int, FILE *);
int putc(int, FILE *);
FILE *fdopen(int, const char *);
int fclose(FILE *);
#endif
