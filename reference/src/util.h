#ifndef UTIL_H
#define UTIL_H

#include <stddef.h>

/* Platform-neutral path, directory, extension, and file utility contracts. */

int util_file_exists(
        const char *filename);

int util_mkdir_p(
        const char *path);

int util_make_parent_dirs(
        const char *filename);

int util_strip_extension(
        const char *filename,
        char *output,
        size_t output_size);

int util_replace_extension(
        const char *filename,
        const char *extension,
        char *output,
        size_t output_size);

int util_make_extract_directory(
        const char *image_name,
        const char *requested_directory,
        char *output,
        size_t output_size);

int util_to_hfs_path(
    const char *unix_path,
    char *hfs_path,
    size_t size);
/*
 * Build the pathname for a resource fork.
 *
 * Example:
 *
 *      Disk/System
 *
 * becomes
 *
 *      Disk/%System
 */

int
util_percent_filename(
        const char *filename,
        char *output,
        size_t output_size);



#endif
/*end of util.h*/