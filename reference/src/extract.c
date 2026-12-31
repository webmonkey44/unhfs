#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "extract.h"
#include "walk.h"
#include "util.h"
#include "pattern.h"
#include "hfs_image.h"
#include "libhfs_bridge.h"
#include "json_logger.h"
#include "json_file_tree.h"
#include <fcntl.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <errno.h>
#include <unistd.h>
#include <stdint.h>
#include <time.h>
#include "libhfs/hfs.h"
#include "macenc.h"

/*
 * Extraction coordinator.
 *
 * This module owns the high-level workflow: normalize/open the image, mount
 * it, optionally create JSON manifests, traverse catalog nodes, recover data
 * and resource forks, apply filters, and unwind temporary resources on every
 * exit path.  Low-level naming, process, and image details stay delegated to
 * their respective modules.
 */

typedef struct
{
    const Options *opts;

    char root[1024];

    int had_failures;

    JsonLogger logger;

} ExtractContext;

/* Path to the currently opened raw image (temporary or kept). */
static char current_mounted_image[1024] = "";

static void
measure_extracted_file(
        const char *destination,
        char *data_file,
        size_t data_file_size,
        char *resource_file,
        size_t resource_file_size,
        unsigned long *data_size,
        unsigned long *resource_size,
        int *data_exists,
        int *resource_exists)
{
    struct stat st;

    *data_size = 0;
    *resource_size = 0;
    *data_exists = 0;
    *resource_exists = 0;

    strncpy(
            data_file,
            destination,
            data_file_size - 1);

    data_file[data_file_size - 1] = '\0';

    if (stat(destination, &st) == 0)
    {
        *data_exists = 1;
        *data_size = (unsigned long)st.st_size;
    }

    if (util_percent_filename(
            destination,
            resource_file,
            resource_file_size) == 0)
    {
        if (stat(resource_file, &st) == 0)
        {
            *resource_exists = 1;
            *resource_size = (unsigned long)st.st_size;
        }
    }
}

static int
should_extract(
        const Options *opts,
        const char *path)
{
    int i;

    if (opts->file_count == 0)
        return 1;

    for (i = 0; i < opts->file_count; i++)
    {
        if (pattern_match(
                opts->files[i],
                path))
        {
            return 1;
        }

        if (strstr(
                path,
                opts->files[i]) != NULL)
        {
            return 1;
        }
    }

    return 0;
}

/*
 * Copies one fork of an open libhfs file to a host file.
 * fork 0 = data, 1 = resource. Returns 0 or -1.
 */
static int
copy_fork(
        hfsfile *file,
        int fork,
        const char *destination)
{
    char buf[65536];
    long n;
    int fd;

    if (hfs_setfork(file, fork) < 0 ||
        hfs_seek(file, 0, HFS_SEEK_SET) < 0)
        return -1;

    fd = open(destination, O_CREAT | O_TRUNC | O_WRONLY, 0644);

    if (fd < 0)
    {
        fprintf(stderr, "Cannot create %s: %s\n",
                destination, strerror(errno));
        return -1;
    }

    while ((n = hfs_read(file, buf, sizeof(buf))) > 0)
    {
        if (write(fd, buf, (size_t)n) != (ssize_t)n)
        {
            fprintf(stderr, "Write failed: %s: %s\n",
                    destination, strerror(errno));
            close(fd);
            return -1;
        }
    }

    if (close(fd) != 0 || n < 0)
        return -1;

    return 0;
}

/*
 * Extracts a file with the bundled libhfs: the data fork goes to
 * DESTINATION (always, even when empty) and a non-empty resource fork
 * to %DESTINATION.
 */
static int
copy_hfs_file(
        const HFSNode *node,
        const char *destination,
        const Options *opts)
{
    char resource_file[1024];
    hfsfile *file;
    int rc = -1;

    if (util_make_parent_dirs(destination))
        return -1;

    if (opts->keep_existing && access(destination, F_OK) == 0)
    {
        if (opts->verbose)
            printf("Kept existing %s\n", destination);
        return 0;
    }

    file = hfs_open((hfsvol *)node->volume, node->hfs_path);

    if (!file)
    {
        fprintf(stderr, "Cannot open %s: %s\n",
                node->unix_path, hfs_error ? hfs_error : "unknown error");
        return -1;
    }

    if (copy_fork(file, 0, destination))
        goto out;

    if (node->resource_size > 0)
    {
        if (util_percent_filename(destination, resource_file,
                                  sizeof(resource_file)) ||
            copy_fork(file, 1, resource_file))
            goto out;
    }

    rc = 0;

out:
    hfs_close(file);
    return rc;
}

static int
extract_callback(
        const HFSNode *node,
        void *userdata)
{
    ExtractContext *ctx;
    const Options *opts;

    char destination[1024];

    unsigned long actual_data = 0;
    unsigned long actual_resource = 0;

    char actual_data_path[1024];
    char actual_resource_path[1024];

    int actual_data_exists = 0;
    int actual_resource_exists = 0;

    ctx = (ExtractContext *)userdata;
    opts = ctx->opts;

    if (!should_extract(
            opts,
            node->unix_path))
    {
        return 0;
    }

    {
        size_t root_len = strlen(ctx->root);
        size_t path_len = strlen(node->unix_path);
        size_t available = sizeof(destination) - 1;
        size_t pos = 0;

        if (root_len > 0)
        {
            size_t copy_len =
                    root_len < available ?
                    root_len :
                    available;

            memcpy(
                    destination + pos,
                    ctx->root,
                    copy_len);

            pos += copy_len;
            available -= copy_len;
        }

        if (available > 0)
        {
            destination[pos++] = '/';
            available--;
        }

        if (available > 0)
        {
            size_t copy_len =
                    path_len < available ?
                    path_len :
                    available;

            memcpy(
                    destination + pos,
                    node->unix_path,
                    copy_len);

            pos += copy_len;
        }

        destination[pos] = '\0';
    }

    /*
     * Directory
     */

    if (node->directory)
    {
        if (util_mkdir_p(destination))
        {
            fprintf(stderr,
                    "Failed to create directory: %s\n",
                    destination);

            ctx->had_failures = 1;

            if (opts->json)
            {
                json_logger_record(
                        &ctx->logger,
                        node,
                        destination,
                        0,
                        0,
                        0,
                        "",
                        "",
                        0,
                        0);
            }

            return 0;
        }

        if (opts->verbose)
        {
            printf("Created directory: %s\n",
                   destination);
        }

        if (opts->json)
        {
            json_logger_record(
                    &ctx->logger,
                    node,
                    destination,
                    1,
                    0,
                    0,
                    "",
                    "",
                    0,
                    0);
        }

        return 0;
    }

#ifdef WALK_DEBUG
    printf("MACOS NAME = [%s]\n", node->macos_filename);
    printf("UNIX NAME  = [%s]\n", node->unix_filename);
    printf("UNIX PATH  = [%s]\n", node->unix_path);
    printf("HFS PATH   = [%s]\n", node->hfs_path);
#endif

    if (copy_hfs_file(
            node,
            destination,
            opts))
    {
        char failed_path[1024];

        fprintf(stderr,
                "Failed to extract: %s\n",
                node->unix_path);

        unlink(destination);

        if (snprintf(
                failed_path,
                sizeof(failed_path),
                "%s.failed",
                destination) < (int)sizeof(failed_path))
        {
            if (util_make_parent_dirs(
                    failed_path) == 0)
            {
                int fd = open(
                        failed_path,
                        O_CREAT | O_TRUNC | O_WRONLY,
                        0644);

                if (fd >= 0)
                {
                    const char *msg =
                            "Extraction failed\n";

                    write(
                            fd,
                            msg,
                            strlen(msg));

                    close(fd);
                }
            }
        }

        ctx->had_failures = 1;

        if (opts->json)
        {
            json_logger_record(
                    &ctx->logger,
                    node,
                    destination,
                    0,
                    0,
                    0,
                    "",
                    "",
                    0,
                    0);
        }

        return 0;
    }

    measure_extracted_file(
            destination,
            actual_data_path,
            sizeof(actual_data_path),
            actual_resource_path,
            sizeof(actual_resource_path),
            &actual_data,
            &actual_resource,
            &actual_data_exists,
            &actual_resource_exists);

    if (opts->verbose)
    {
        printf("Extracted %s\n",
               destination);
    }

    if (opts->json)
    {
        json_logger_record(
                &ctx->logger,
                node,
                destination,
                1,
                actual_data,
                actual_resource,
                actual_data_path,
                actual_resource_path,
                actual_data_exists,
                actual_resource_exists);
    }

    return 0;
}
/**/
int
extract_image(
        const Options *opts)
{
    ExtractContext ctx;
    char mounted_image[1024];
    int result;

    if (hfs_image_open(
            opts->image,
            mounted_image,
            sizeof(mounted_image),
            IMAGE_TEMPORARY))
    {
        fprintf(stderr,
                "Unable to open image: %s\n",
                opts->image);

        return 3;
    }

    strncpy(current_mounted_image, mounted_image,
            sizeof(current_mounted_image) - 1);
    current_mounted_image[sizeof(current_mounted_image) - 1] = '\0';

    ctx.opts = opts;
    ctx.had_failures = 0;

    if (opts->json)
        {
        if (json_logger_begin(
                &ctx.logger,
                opts->json_output,
                opts->image))
                {
                        fprintf(stderr,
                                "Unable to create JSON manifest.\n");
                        return 1;
                }
        }

    if (opts->json_file_tree)
    {
        LibhfsDirectory *dir_handle = NULL;

        if (libhfs_open(
                mounted_image,
                &dir_handle) != 0)
        {
            fprintf(stderr,
                    "Unable to open HFS tree for JSON file-tree manifest.\n");
            return 1;
        }

        if (json_file_tree_write(
                dir_handle,
                opts->json_file_tree_output))
        {
            fprintf(stderr,
                    "Unable to create JSON file-tree manifest.\n");
            libhfs_close(dir_handle);
            return 1;
        }

        libhfs_close(dir_handle);
    }

    if (util_make_extract_directory(
            opts->image,
            opts->directory,
            ctx.root,
            sizeof(ctx.root)))
    {
        fprintf(stderr,
                "Failed to create extraction directory.\n");

        hfs_image_close(
                mounted_image,
                IMAGE_TEMPORARY);

        return 1;
    }

    printf(
        "Extracting into %s\n",
        ctx.root);

    result = hfs_walk(
            current_mounted_image,
            "",
            extract_callback,
            &ctx);

    hfs_image_close(
            mounted_image,
            IMAGE_TEMPORARY);

    printf(
        "Done.\n");
        if (opts->json)
{
    json_logger_end(
            &ctx.logger);
}
    return result != 0 || ctx.had_failures ? 1 : 0;
}
/**/
/*
 * One line per catalog entry, in catalog order:
 *   d|f  TYPE/CRTR  data-size  rsrc-size  YYYY-MM-DD HH:MM  path
 * Dates are the Mac's wall clock.
 */
/* Listing text: control characters as \r, \t, \n or \ooo, '\\' as
 * "\\\\", like tar. */
static void
put_listing(const char *s)
{
    const unsigned char *p = (const unsigned char *)s;

    for (; *p; p++) {
        if (*p == '\\')
            fputs("\\\\", stdout);
        else if (*p == '\r')
            fputs("\\r", stdout);
        else if (*p == '\t')
            fputs("\\t", stdout);
        else if (*p == '\n')
            fputs("\\n", stdout);
        else if (*p < 0x20 || *p == 0x7F)
            printf("\\%03o", *p);
        else
            putchar(*p);
    }
}

static int
list_callback(
        const HFSNode *node,
        void *userdata)
{
    const Options *opts = userdata;
    time_t t = (time_t)node->modify_time;
    struct tm tm;
    char date[32];
    char tc[64];
    size_t i;

    if (!should_extract(opts, node->unix_path))
        return 0;

    gmtime_r(&t, &tm);
    strftime(date, sizeof(date), "%Y-%m-%d %H:%M", &tm);

    if (node->directory)
    {
        printf("d %-9s %10s %10s %s ", "", "", "", date);
        put_listing(node->unix_path);
        fputs("/\n", stdout);
        return 0;
    }

    snprintf(tc, sizeof(tc), "%s/%s", node->type, node->creator);

    fputs("f ", stdout);
    put_listing(tc);
    for (i = strlen(tc); i < 9; i++)
        putchar(' ');
    printf(" %10lu %10lu %s ",
           (unsigned long)node->data_size,
           (unsigned long)node->resource_size, date);
    put_listing(node->unix_path);
    putchar('\n');
    return 0;
}

int
list_image(
        const Options *opts)
{
    char mounted_image[1024];
    int rc;

    if (hfs_image_open(
            opts->image,
            mounted_image,
            sizeof(mounted_image),
            IMAGE_TEMPORARY))
    {
        fprintf(stderr,
                "Unable to open image: %s\n",
                opts->image);

        return 3;
    }

    rc = hfs_walk(mounted_image, "", list_callback, (void *)opts);

    if (rc != 0)
        fprintf(stderr, "Unable to read the HFS catalog: %s\n",
                opts->image);

    hfs_image_close(
            mounted_image,
            IMAGE_TEMPORARY);

    return rc != 0 ? 3 : 0;
}

typedef struct
{
    unsigned long folders;
    unsigned long files;
    unsigned long long bytes;
    unsigned long errors;
} CheckCounts;

static long
read_fork(hfsfile *file, int fork)
{
    char buf[65536];
    long n, total = 0;

    if (hfs_setfork(file, fork) < 0 || hfs_seek(file, 0, HFS_SEEK_SET) < 0)
        return -1;
    while ((n = hfs_read(file, buf, sizeof(buf))) > 0)
        total += n;
    return n < 0 ? -1 : total;
}

static int
check_callback(
        const HFSNode *node,
        void *userdata)
{
    CheckCounts *c = userdata;
    hfsfile *file;
    long d, r;

    if (node->directory)
    {
        c->folders++;
        return 0;
    }
    c->files++;
    file = hfs_open((hfsvol *)node->volume, node->hfs_path);
    if (!file)
    {
        printf("error: cannot open %s\n", node->unix_path);
        c->errors++;
        return 0;
    }
    d = read_fork(file, 0);
    r = read_fork(file, 1);
    hfs_close(file);
    if (d != (long)node->data_size || r != (long)node->resource_size)
    {
        printf("error: short read %s (data %ld of %lu, rsrc %ld of %lu)\n",
               node->unix_path, d, (unsigned long)node->data_size,
               r, (unsigned long)node->resource_size);
        c->errors++;
    }
    if (d > 0)
        c->bytes += (unsigned long long)d;
    if (r > 0)
        c->bytes += (unsigned long long)r;
    return 0;
}

int
check_image(
        const Options *opts)
{
    char mounted_image[1024];
    CheckCounts c = {0, 0, 0, 0};
    int rc;

    if (hfs_image_open(opts->image, mounted_image,
                       sizeof(mounted_image), IMAGE_TEMPORARY))
    {
        fprintf(stderr, "Unable to open image: %s\n", opts->image);
        return 3;
    }
    rc = hfs_walk(mounted_image, "", check_callback, &c);
    hfs_image_close(mounted_image, IMAGE_TEMPORARY);
    if (rc != 0)
    {
        fprintf(stderr, "Unable to read the HFS catalog: %s\n", opts->image);
        return 3;
    }
    printf("%lu folders, %lu files, %llu bytes, %lu errors\n",
           c.folders, c.files, c.bytes, c.errors);
    return c.errors ? 1 : 0;
}
/*end of extract.c*/
