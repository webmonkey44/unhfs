#include "pattern.h"

#include <fnmatch.h>

/*
 * Thin wildcard adapter.  Keeping fnmatch behind this function gives the
 * extractor one stable boolean predicate while preserving platform wildcard
 * semantics supplied by the C library.
 */

int pattern_match(
    const char *pattern,
    const char *filename)
{
    /* fnmatch returns zero for a match, so invert its status convention. */
    return fnmatch(pattern,filename,0)==0;
}
/*end of pattern.c*/