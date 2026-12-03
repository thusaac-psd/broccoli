#ifndef DOLOS_SHIM_ENDIAN_H
#define DOLOS_SHIM_ENDIAN_H
#include <stdint.h>
/* WebAssembly is little-endian. */
#define le16toh(x) ((uint16_t)(x))
#define be16toh(x) ((uint16_t)__builtin_bswap16(x))
#define htole16(x) ((uint16_t)(x))
#define htobe16(x) ((uint16_t)__builtin_bswap16(x))
#define le32toh(x) ((uint32_t)(x))
#define be32toh(x) ((uint32_t)__builtin_bswap32(x))
#endif
