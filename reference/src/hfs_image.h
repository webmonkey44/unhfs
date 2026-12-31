#ifndef HFS_IMAGE_H
#define HFS_IMAGE_H

#include <stddef.h>
#include "image.h"

/* Normalize supported container formats into a mountable raw HFS image. */

/*
 * Open an image for mounting.
 *
 * Raw HFS images are returned unchanged.
 * Other formats are converted automatically.
 *
 * mounted_image receives the filename that should be mounted.
 */

/*
 * Open an image for mounting.
 *
 * Raw HFS images are returned unchanged.
 * Other formats are converted automatically.
 *
 * mounted_image receives the filename that should be mounted.
 */

int
hfs_image_open(
        const char *filename,
        char *mounted_image,
        size_t mounted_image_size,
        ImageOutputMode mode);

/*
 * Remove any temporary conversion created by
 * hfs_image_open().
 */

void
hfs_image_close(
        const char *mounted_image,
        ImageOutputMode mode);

/*
 * Convert an image to a raw HFS image.
 *
 * output may be:
 *
 *   NULL
 *       Create <input>.hfs beside the original.
 *
 *   non-NULL
 *       Write to the specified filename.
 *
 * Returns 0 on success.
 */

int
hfs_image_convert(
        const char *input,
        const char *output);

/*
 * CLI helper.
 *
 * output_filename may be NULL to create
 * <input>.hfs beside the original image.
 */

/* Finds the HFS volume in FILENAME: byte offset, length and a format
 * name. Returns 0, or -1 after printing why. */
int
hfs_image_locate(
        const char *filename,
        unsigned long long *off,
        unsigned long long *len,
        const char **kind);

int
convert_image(
        const char *input_filename,
        const char *output_filename);

#endif
/*end of hfs_image.h*/