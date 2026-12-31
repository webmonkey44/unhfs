#ifndef PATTERN_H
#define PATTERN_H

/* Match a decoded filesystem path against a user-supplied shell pattern. */

int pattern_match(
    const char *pattern,
    const char *filename);

#endif
/*end of pattern.h*/