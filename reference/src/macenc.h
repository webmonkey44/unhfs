/*
 * macenc.h -- Mac OS text encodings to UTF-8, from Apple's mapping tables.
 *
 * HFS stores names as bytes in a Mac OS script encoding. Which one is
 * recorded per name in the Finder info (fdScript / frScript, bit 7 set
 * = valid); otherwise it is the system script of the Mac that wrote the
 * name, which HFS does not record. The tables are generated into
 * macenc_tables.c by tools/gen_macenc.pl, so no iconv is needed: glibc
 * has no MacJapanese, MacChineseTrad, MacKorean, MacArabic, MacHebrew
 * or MacGreek at all.
 */
#ifndef MACENC_H
#define MACENC_H

#include <stddef.h>
#include <stdint.h>

typedef struct { uint16_t mac; uint16_t uni; } MacEncPair;
typedef struct { uint16_t mac; uint8_t n; uint32_t cp[6]; } MacEncSeq;

typedef struct {
    const char *id;             /* short name for --encoding */
    const char *name;           /* Apple's name */
    int script;                 /* Mac OS script code, -1 = a region variant */
    uint16_t lead[8];           /* bit set: byte 0x80+n starts a 2-byte code */
    const MacEncPair *map;      /* sorted by mac; one BMP code point */
    int nmap;
    const MacEncSeq *seq;       /* sorted by mac; several code points */
    int nseq;
} MacEncoding;

extern const MacEncoding macenc_list[];
extern const int macenc_count;

/* By Mac OS script code (Finder info), or NULL if there is no table. */
const MacEncoding *macenc_by_script(int script);

/* By id ("roman", "japanese", ...) or Apple name ("MacJapanese"), or a
 * script number. NULL if unknown. */
const MacEncoding *macenc_by_name(const char *name);

/* Decodes `len` bytes to NUL-terminated UTF-8. Returns 0, or -1 if a
 * byte has no mapping in this encoding or the output does not fit. */
int macenc_decode(const MacEncoding *enc, const unsigned char *in,
                  size_t len, char *out, size_t outsize);

#endif
