#include "util.h"

#include <stdio.h>
#include <string.h>
#include <stdlib.h>
#include <sys/stat.h>
#include <errno.h>
#include <limits.h>

#ifdef _WIN32
#define PATH_SEPARATOR '\\'
#else
#define PATH_SEPARATOR '/'
#endif

/*
 * Shared filesystem utilities.  These helpers centralize path construction,
 * recursive directory creation, extension replacement, and small file tests
 * so extraction code does not duplicate platform-specific separator logic.
 */


/*
 * Slash is legal in HFS filenames but is a directory
 * separator on Unix.
 *
 * Replace it with U+2215 (Division Slash), which looks
 * similar but is a legal filename character.
 * this code is out of date.
 */
/*
int
util_sanitize_filename(
        const char *input,
        char *output,
        size_t output_size)
{
    size_t i;
    size_t j = 0;

    if (input == NULL ||
        output == NULL ||
        output_size == 0)
    {
        return -1;
    }

    for (i = 0;
         input[i] != '\0';
         i++)
    {
        if (j >= output_size - 1)
        {
            return -1;
        }

        switch (input[i])
        {
            *
             * Slash is legal on HFS but not on Unix.
             * Replace it with the Unicode division slash.
             *
            case '/':
                if (j > output_size - 4)
                {
                    return -1;
                }

                output[j++] = 0xE2;
                output[j++] = 0x88;
                output[j++] = 0x95;
                break;

            default:
                output[j++] = input[i];
                break;
        }
    }

    output[j] = '\0';

    return 0;
}
 */
int
util_file_exists(
        const char *filename)
{
    struct stat st;

    return stat(filename, &st) == 0;
}

int
util_strip_extension(
        const char *filename,
        char *output,
        size_t output_size)
{
    const char *dot;
    size_t length;

    dot = strrchr(filename, '.');

    if (dot == NULL)
        length = strlen(filename);
    else
        length = (size_t)(dot - filename);

    if (length + 1 > output_size)
        return -1;

    memcpy(output, filename, length);
    output[length] = '\0';

    return 0;
}

int
util_replace_extension(
        const char *filename,
        const char *extension,
        char *output,
        size_t output_size)
{
    char base[PATH_MAX];

    if (util_strip_extension(
            filename,
            base,
            sizeof(base)))
        return -1;

    if (snprintf(
            output,
            output_size,
            "%s%s",
            base,
            extension) >= (int)output_size)
    {
        return -1;
    }

    return 0;
}
int
util_mkdir_p(
        const char *path)
{
    char tmp[PATH_MAX];
    char *p;

    if (path == NULL || *path == '\0')
        return -1;

    if (strlen(path) >= sizeof(tmp))
        return -1;

    strcpy(tmp, path);

    /*
     * Remove trailing separator.
     */

    p = tmp + strlen(tmp);

    while (p > tmp && *(p - 1) == PATH_SEPARATOR)
    {
        *(--p) = '\0';
    }

    /*
     * Walk the path creating components.
     */

    for (p = tmp + 1; *p; p++)
    {
        if (*p != PATH_SEPARATOR)
            continue;

        *p = '\0';

        if (mkdir(tmp, 0755) != 0 &&
            errno != EEXIST)
        {
            return -1;
        }

        *p = PATH_SEPARATOR;
    }

    if (mkdir(tmp, 0755) != 0 &&
        errno != EEXIST)
    {
        return -1;
    }

    return 0;
}
int
util_make_parent_dirs(
        const char *filename)
{
    char path[PATH_MAX];
    char *slash;

    if (filename == NULL)
        return -1;

    if (strlen(filename) >= sizeof(path))
        return -1;

    strcpy(path, filename);

    slash = strrchr(path, PATH_SEPARATOR);

    if (slash == NULL)
    {
        /*
         * File is in the current directory.
         */

        return 0;
    }

    *slash = '\0';

    if (*path == '\0')
        return 0;

    return util_mkdir_p(path);
}
/**/

int
util_percent_filename(
        const char *filename,
        char *output,
        size_t output_size)
{
    const char *slash;
    size_t directory_length;

    if (filename == NULL ||
        output == NULL ||
        output_size == 0)
    {
        return -1;
    }

    slash = strrchr(filename, PATH_SEPARATOR);

    if (slash == NULL)
    {
        if (snprintf(
                output,
                output_size,
                "%%%s",
                filename) >= (int)output_size)
        {
            return -1;
        }

        return 0;
    }

    directory_length = (size_t)(slash - filename) + 1;

    if (directory_length + 1 + strlen(slash + 1) + 1 > output_size)
    {
        return -1;
    }

    memcpy(
            output,
            filename,
            directory_length);

    output[directory_length] = '%';

    strcpy(
            output + directory_length + 1,
            slash + 1);

    return 0;
}

/**/
int
util_make_extract_directory(
        const char *image_name,
        const char *requested_directory,
        char *output,
        size_t output_size)
{
    const char *basename;
    char name[PATH_MAX];

    if (requested_directory != NULL)
    {
        if (strlen(requested_directory) + 1 >
            output_size)
        {
            return -1;
        }

        strcpy(output, requested_directory);
    }
    else
    {
        basename = strrchr(image_name, PATH_SEPARATOR);

        if (basename != NULL)
            basename++;
        else
            basename = image_name;

        if (util_strip_extension(
                basename,
                name,
                sizeof(name)))
        {
            return -1;
        }

        if (snprintf(
                output,
                output_size,
                "./%s",
                name) >= (int)output_size)
        {
            return -1;
        }
    }

    return util_mkdir_p(output);
}
/**/

int
util_to_hfs_path(
        const char *unix_path,
        char *hfs_path,
        size_t size)
{
    size_t i;
    size_t j = 0;

    if (unix_path == NULL ||
        hfs_path == NULL ||
        size < 2)
    {
        return -1;
    }

    /*
     * HFSTools expects absolute HFS paths.
     */

    hfs_path[j++] = ':';

    for (i = 0;
         unix_path[i] && j < size - 1;
         i++)
    {
        if (unix_path[i] == '/')
            hfs_path[j++] = ':';
        else
            hfs_path[j++] = unix_path[i];
    }

    hfs_path[j] = '\0';

    return 0;
}


/*end of util.c*/