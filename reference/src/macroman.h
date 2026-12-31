#ifndef MACROMAN_H
#define MACROMAN_H

#include <limits.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "macenc.h"

/*
 * Raw HFS names (bytes in a Mac OS script) to UTF-8 Unix path
 * components. See macroman.c for the rules.
 */

/* Script for names whose Finder info names none; NULL = guess. */
void macroman_set_encoding(const MacEncoding *enc);

/* Script that unflagged names on this volume most likely use (the
 * dominant flagged script), tried first like a system script; NULL =
 * none. */
void macroman_set_volume_encoding(const MacEncoding *enc);

/* Old option, no effect: guessing is the default. */
void macroman_set_nonenglish(bool enabled);

/* One name to a safe UTF-8 component. SCRIPT is fdScript/frScript.
 * *ENCODING (if not NULL) gets the encoding id used ("roman",
 * "japanese", ... or "utf8"). */
int macroman_decode_name_ex(const char *input, unsigned char script,
                            char *output, size_t output_size,
                            const char **encoding);
/* The same without the Unix fixes ('/' kept, "." kept). */
int macroman_decode_raw(const char *input, unsigned char script,
                        char *output, size_t output_size,
                        const char **encoding);

/* JSON string body: " \\ \n \r \t escaped, other controls as \u00XX. */
#include <stdio.h>
void json_escape_to(FILE *fp, const char *text);

/* Raw name bytes as lowercase hex. */
void hex_name(const char *input, char *out, size_t size);

int macroman_decode_name(const char *input, unsigned char script,
                         char *output, size_t output_size);

#endif
