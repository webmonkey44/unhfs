#ifndef JSON_FILE_TREE_H
#define JSON_FILE_TREE_H

#include <stdio.h>

#include "libhfs_bridge.h"

/* Read-only recursive JSON serialization of one mounted bridge tree. */

#ifdef __cplusplus
extern "C" {
#endif

/*
 * Writes the complete filesystem tree rooted at the mounted HFS volume
 * to a JSON file.
 *
 * Returns 0 on success.
 * Returns -1 on failure.
 */
int
json_file_tree_write(
        LibhfsDirectory *directory,
        const char *filename);

#ifdef __cplusplus
}
#endif

#endif /* JSON_FILE_TREE_H */
/*end of json_file_tree.h*/