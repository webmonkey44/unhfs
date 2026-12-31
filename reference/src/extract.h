#ifndef EXTRACT_H
#define EXTRACT_H

#include "cli.h"

/* Coordinates mounting, traversal, extraction, resource forks, and manifests. */

int extract_image(const Options *opts);

int list_image(const Options *opts);
int check_image(const Options *opts);

#endif
/*end of extract.h*/