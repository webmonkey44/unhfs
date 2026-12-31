#include "json_file_tree.h"
#include "macroman.h"
#include "walk.h"
#include "macenc.h"

#include <limits.h>
#include <stdio.h>
#include <string.h>

/*
 * Recursive filesystem-tree JSON writer.  Catalog nodes remain owned by the
 * libhfs bridge; this module only reads them, decodes names through the shared
 * charset layer, escapes JSON text, and writes a stable nested representation.
 */

/*
 * --------------------------------------------------------------------------
 * Internal helpers
 * --------------------------------------------------------------------------
 */

static void
json_indent(
        FILE *fp,
        int depth)
{
    int i;

    for (i = 0; i < depth; i++)
        fputs("    ", fp);
}

#define json_escape json_escape_to

static void
json_write_node(
        FILE *fp,
        const LibhfsNode *node,
        int depth)
{
    size_t i;
    size_t child_count;
    const LibhfsCatalogRecord *record;

    char type[32];
    char creator[32];
    char decoded_name[PATH_MAX];
    const char *encoding = node->encoding ? node->encoding : "roman";
    char decoded_path[PATH_MAX];

    record = libhfs_record(node);

    child_count = libhfs_child_count(node);

    /* OSType codes are four MacRoman bytes ('EUD\xC6' is "EUD∆"). */
    if (macenc_decode(macenc_by_script(0),
                      (const unsigned char *)&record->type, 4,
                      type, sizeof(type)) < 0)
        strcpy(type, "????");

    if (macenc_decode(macenc_by_script(0),
                      (const unsigned char *)&record->creator, 4,
                      creator, sizeof(creator)) < 0)
        strcpy(creator, "????");

    /* The root has no Unix name of its own: show the volume name. */
    if (!libhfs_parent(node))
    {
        if (macroman_decode_name_ex(record->name, record->script,
                                    decoded_name, sizeof(decoded_name),
                                    &encoding) != 0)
            strcpy(decoded_name, "?");
    }
    else
    {
        snprintf(decoded_name, sizeof(decoded_name), "%s",
                 node->unix_name ? node->unix_name : "?");
    }

    if (hfs_unix_path(
            node,
            decoded_path,
            sizeof(decoded_path)) != 0)
    {
        strncpy(decoded_path, libhfs_path(node), sizeof(decoded_path) - 1);
        decoded_path[sizeof(decoded_path) - 1] = '\0';
    }

    json_indent(fp, depth);
    fputs("{\n", fp);

    json_indent(fp, depth + 1);
    fputs("\"name\": \"", fp);
    json_escape(fp, decoded_name);
    fputs("\",\n", fp);

    {
        char hex[64];
        hex_name(record->name, hex, sizeof(hex));
        json_indent(fp, depth + 1);
        fprintf(fp, "\"name_hex\": \"%s\",\n", hex);
    }

    json_indent(fp, depth + 1);
    fputs("\"path\": \"", fp);
    json_escape(fp, decoded_path);
    fputs("\",\n", fp);

    json_indent(fp, depth + 1);
    fprintf(fp,
            "\"cnid\": %ld,\n",
            record->cnid);

    json_indent(fp, depth + 1);
    fprintf(fp,
            "\"parent_cnid\": %ld,\n",
            record->parent_cnid);

    json_indent(fp, depth + 1);
    fprintf(fp,
            "\"directory\": %s,\n",
            record->directory ? "true" : "false");

    json_indent(fp, depth + 1);
    fprintf(fp,
            "\"data_size\": %llu,\n",
            (unsigned long long)record->data_size);

    json_indent(fp, depth + 1);
    fprintf(fp,
            "\"resource_size\": %llu,\n",
            (unsigned long long)record->resource_size);

    json_indent(fp, depth + 1);
    fprintf(fp,
            "\"create_time\": %lld,\n",
            (long long)record->create_time);

    json_indent(fp, depth + 1);
    fprintf(fp,
            "\"modify_time\": %lld,\n",
            (long long)record->modify_time);

    /* fdScript/frScript: -1 when the Finder info names no script (bit 7
     * clear), else the Mac OS script code the name is written in. */
    json_indent(fp, depth + 1);
    fprintf(fp,
            "\"script\": %d,\n",
            (record->script & 0x80) ? (record->script & 0x7F) : -1);

    json_indent(fp, depth + 1);
    fprintf(fp, "\"encoding\": \"%s\",\n", encoding);

    json_indent(fp, depth + 1);
    fputs("\"type\": \"", fp);
    json_escape(fp, type);
    fputs("\",\n", fp);

    json_indent(fp, depth + 1);
    fputs("\"creator\": \"", fp);
    json_escape(fp, creator);
    fputs("\",\n", fp);

    json_indent(fp, depth + 1);
    fputs("\"children\": [", fp);

    if (child_count != 0)
        fputc('\n', fp);

    for (i = 0; i < child_count; i++)
    {
        json_write_node(
                fp,
                libhfs_child(node, i),
                depth + 2);

        if (i + 1 != child_count)
            fputc(',', fp);

        fputc('\n', fp);
    }

    if (child_count != 0)
        json_indent(fp, depth + 1);

    fputs("]\n", fp);

    json_indent(fp, depth);
    fputc('}', fp);
}

/*
 * --------------------------------------------------------------------------
 * Public API
 * --------------------------------------------------------------------------
 */

int
json_file_tree_write(
        LibhfsDirectory *directory,
        const char *filename)
{
    FILE *fp;
    const LibhfsNode *root;
    int result;

    if (!directory || !filename)
        return -1;

    fp = fopen(filename, "w");

    if (!fp)
        return -1;

    if (walk_prepare(directory) != 0)
    {
        fclose(fp);
        return -1;
    }

    root = libhfs_root(directory);

    if (!root)
    {
        fclose(fp);
        return -1;
    }

    json_write_node(
            fp,
            root,
            0);

    fputc('\n', fp);

    result = ferror(fp);

    if (fclose(fp) != 0)
        return -1;

    if (result)
        return -1;

    return 0;
}



/*end of json_file_tree.c*/