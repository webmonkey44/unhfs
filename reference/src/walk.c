#include "walk.h"

#include "libhfs_bridge.h"
#include "macroman.h"

#include <limits.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/*
 * HFS traversal adapter.  The bridge owns the catalog tree; this module
 * converts each node into the project's HFSNode representation, decodes its
 * names, constructs safe Unix paths, and invokes the caller's callback in
 * depth-first order.
 */

static int
normalize_hfs_path(
        const char *directory,
        char *output,
        size_t output_size)
{
    if (!directory || !output || output_size == 0)
        return -1;

    if (directory[0] == '\0')
    {
        if (output_size < 2)
            return -1;

        output[0] = ':';
        output[1] = '\0';
        return 0;
    }

    if (directory[0] == ':')
    {
        if (strlen(directory) + 1 > output_size)
            return -1;

        strcpy(output, directory);
        return 0;
    }

    if (snprintf(output, output_size, ":%s", directory) >= (int)output_size)
        return -1;

    return 0;
}

/* Volume of the walk in progress, copied into every HFSNode. */
static void *walk_volume;

static int
build_node_from_libhfs(
        const LibhfsNode *source,
        HFSNode *destination)
{
    const LibhfsCatalogRecord *record;
    const char *path;

    if (!source || !destination)
        return -1;

    record = libhfs_record(source);
    if (!record)
        return -1;

    path = libhfs_path(source);
    if (!path)
        return -1;

    memset(destination, 0, sizeof(*destination));
    destination->volume = walk_volume;

    strncpy(destination->original_macos_filename,
            record->name,
            sizeof(destination->original_macos_filename) - 1);
    destination->original_macos_filename[
            sizeof(destination->original_macos_filename) - 1] = '\0';

    snprintf(destination->macos_filename,
             sizeof(destination->macos_filename), "%s",
             source->mac_name ? source->mac_name : "");
    hex_name(record->name, destination->name_hex,
             sizeof(destination->name_hex));
    if (hfs_mac_path(source, destination->mac_path,
                     sizeof(destination->mac_path)) != 0)
        return -1;

    destination->script = record->script;
    destination->create_time = record->create_time;
    destination->modify_time = record->modify_time;

    if (!source->unix_name)
        return -1;
    snprintf(destination->unix_filename,
             sizeof(destination->unix_filename), "%s", source->unix_name);

    if (hfs_unix_path(
            source,
            destination->unix_path,
            sizeof(destination->unix_path)) != 0)
    {
        return -1;
    }

    strncpy(destination->hfs_path,
            path,
            sizeof(destination->hfs_path) - 1);
    destination->hfs_path[
            sizeof(destination->hfs_path) - 1] = '\0';

    if (record->directory)
    {
        destination->directory = 1;
        strncpy(destination->type, "DIR", sizeof(destination->type) - 1);
        destination->type[sizeof(destination->type) - 1] = '\0';
        strncpy(destination->creator, "????", sizeof(destination->creator) - 1);
        destination->creator[sizeof(destination->creator) - 1] = '\0';
        destination->data_size = 0;
        destination->resource_size = 0;
    }
    else
    {
        destination->directory = 0;

        if (macenc_decode(macenc_by_script(0),
                          (const unsigned char *)&record->type, 4,
                          destination->type, sizeof(destination->type)) < 0)
            strcpy(destination->type, "????");
        if (macenc_decode(macenc_by_script(0),
                          (const unsigned char *)&record->creator, 4,
                          destination->creator,
                          sizeof(destination->creator)) < 0)
            strcpy(destination->creator, "????");

        destination->data_size =
                record->data_size > UINT32_MAX ?
                UINT32_MAX : (uint32_t)record->data_size;

        destination->resource_size =
                record->resource_size > UINT32_MAX ?
                UINT32_MAX : (uint32_t)record->resource_size;
    }

    return 0;
}

int
hfs_unix_path(
        const void *vnode,
        char *output,
        size_t output_size)
{
    /* Ancestors' unique names (walk_prepare) joined with '/'. */
    const LibhfsNode *chain[128];
    const LibhfsNode *p;
    size_t out_len = 0;
    int n = 0, i;

    if (!vnode || !output || output_size == 0)
        return -1;
    for (p = vnode; p && libhfs_parent(p); p = libhfs_parent(p))
    {
        if (n == (int)(sizeof(chain) / sizeof(chain[0])) || !p->unix_name)
            return -1;
        chain[n++] = p;
    }
    output[0] = '\0';
    for (i = n - 1; i >= 0; i--)
    {
        size_t dlen = strlen(chain[i]->unix_name);
        if (out_len + dlen + 2 >= output_size)
            return -1;
        if (out_len)
            output[out_len++] = '/';
        memcpy(output + out_len, chain[i]->unix_name, dlen + 1);
        out_len += dlen;
    }
    return 0;
}

/* Mac path of a node: ':' then decoded Mac names joined with ':'. */
int
hfs_mac_path(
        const void *vnode,
        char *output,
        size_t output_size)
{
    const LibhfsNode *chain[128];
    const LibhfsNode *p;
    size_t len = 0;
    int n = 0, i;

    for (p = vnode; p && libhfs_parent(p); p = libhfs_parent(p))
    {
        if (n == 128 || !p->mac_name)
            return -1;
        chain[n++] = p;
    }
    if (output_size < 2)
        return -1;
    output[0] = '\0';
    for (i = n - 1; i >= 0; i--)
    {
        size_t k = strlen(chain[i]->mac_name);
        if (len + k + 2 >= output_size)
            return -1;
        output[len++] = ':';
        memcpy(output + len, chain[i]->mac_name, k + 1);
        len += k;
    }
    if (n == 0)
        strcpy(output, ":");
    return 0;
}

/*
 * Volume script: the script flagged in more than half of the flagged
 * Finder infos, if it is not Roman (ties: the lower script code).
 */
static void count_scripts(const LibhfsNode *n, unsigned long *count)
{
    size_t i;

    if (n->record.script & 0x80)
        count[n->record.script & 0x7F]++;
    for (i = 0; i < n->child_count; i++)
        count_scripts(n->children[i], count);
}

/* Unique names per folder, in catalog order. A taken name gets "~2",
 * "~3", ... A file with a resource fork also takes "%NAME". */
static int name_taken(char **used, size_t nused, const char *name)
{
    size_t i;

    for (i = 0; i < nused; i++)
        if (strcmp(used[i], name) == 0)
            return 1;
    return 0;
}

static int assign_names(LibhfsNode *dir)
{
    /* used[] points at node names (owned by nodes) and at "%NAME"
     * strings (owned here, freed below). */
    char **used, **mine;
    size_t nused = 0, nmine = 0, i;
    int rc = 0;

    used = calloc(dir->child_count * 2 + 1, sizeof(char *));
    mine = calloc(dir->child_count + 1, sizeof(char *));
    if (!used || !mine)
    {
        free(used);
        free(mine);
        return -1;
    }
    for (i = 0; i < dir->child_count && rc == 0; i++)
    {
        LibhfsNode *c = dir->children[i];
        char base[PATH_MAX], name[PATH_MAX], rsrc[PATH_MAX + 1];
        int k = 1, rfork = !c->record.directory && c->record.resource_size > 0;
        const char *enc = "roman";

        if (macroman_decode_raw(c->record.name, c->record.script,
                                base, sizeof(base), &enc) != 0 ||
            !(c->mac_name = strdup(base)) ||
            macroman_decode_name_ex(c->record.name, c->record.script,
                                    base, sizeof(base), &enc) != 0)
        {
            rc = -1;
            break;
        }
        snprintf(name, sizeof(name), "%s", base);
        for (;;)
        {
            snprintf(rsrc, sizeof(rsrc), "%%%s", name);
            if (!name_taken(used, nused, name) &&
                !(rfork && name_taken(used, nused, rsrc)))
                break;
            snprintf(name, sizeof(name), "%s~%d", base, ++k);
        }
        c->unix_name = strdup(name);
        c->encoding = enc;
        if (!c->unix_name)
        {
            rc = -1;
            break;
        }
        used[nused++] = c->unix_name;
        if (rfork)
        {
            mine[nmine] = strdup(rsrc);
            if (!mine[nmine])
            {
                rc = -1;
                break;
            }
            used[nused++] = mine[nmine++];
        }
    }
    for (i = 0; i < nmine; i++)
        free(mine[i]);
    free(mine);
    free(used);
    for (i = 0; i < dir->child_count && rc == 0; i++)
        if (dir->children[i]->record.directory)
            rc = assign_names(dir->children[i]);
    return rc;
}

int walk_prepare(void *vhandle)
{
    LibhfsDirectory *h = vhandle;
    unsigned long count[128] = {0}, total = 0;
    int s, best = 0;

    if (!h || !h->root)
        return -1;
    if (h->root->unix_name)
        return 0;
    count_scripts(h->root, count);
    for (s = 0; s < 128; s++)
    {
        total += count[s];
        if (count[s] > count[best])
            best = s;
    }
    /* Only a real majority of the flagged names counts. */
    if (count[best] * 2 <= total)
        best = 0;
    macroman_set_volume_encoding(best ? macenc_by_script(best) : NULL);
    h->root->unix_name = strdup("");
    if (!h->root->unix_name)
        return -1;
    return assign_names(h->root);
}

static int
walk_directory(
        const LibhfsNode *directory,
        walk_callback callback,
        void *userdata)
{
    size_t count;
    size_t i;

    if (!directory || !callback)
        return -1;

    count = libhfs_child_count(directory);

    for (i = 0; i < count; i++)
    {
        const LibhfsNode *child = libhfs_child(directory, i);
        HFSNode node;

        if (!child)
            continue;

        if (build_node_from_libhfs(child, &node) != 0)
            return -1;

        if (callback(&node, userdata))
            return -1;

        if (child->record.directory)
        {
            if (walk_directory(child, callback, userdata) != 0)
                return -1;
        }
    }

    return 0;
}

int
hfs_walk(
        const char *image_path,
        const char *directory,
        walk_callback callback,
        void *userdata)
{
    LibhfsDirectory *root_handle = NULL;
    const LibhfsNode *start_node;
    char normalized_path[PATH_MAX];
    int rc = -1;
    HFSNode node;

    if (!callback || !image_path)
        return -1;

    if (directory == NULL)
        directory = "";

    if (normalize_hfs_path(
            directory,
            normalized_path,
            sizeof(normalized_path)) != 0)
    {
        return -1;
    }

    if (libhfs_open(
            image_path,
            &root_handle) != 0)
    {
        return -1;
    }

    walk_volume = root_handle->volume;

    if (walk_prepare(root_handle) != 0)
        goto cleanup;

    start_node = libhfs_find_path(
            root_handle,
            normalized_path);

    if (!start_node)
        goto cleanup;

    if (strcmp(normalized_path, ":") != 0)
    {
        if (build_node_from_libhfs(start_node, &node) != 0)
            goto cleanup;

        if (callback(&node, userdata))
            goto cleanup;
    }

    if (start_node->record.directory)
    {
        if (walk_directory(start_node, callback, userdata) != 0)
            goto cleanup;
    }
    else if (strcmp(normalized_path, ":") != 0)
    {
        /* File path was requested and already reported above. */
    }
    else
    {
        /* Root is a file? Impossible for HFS. */
        goto cleanup;
    }

    rc = 0;

cleanup:
    walk_volume = NULL;
    libhfs_close(root_handle);
    return rc;
}
/*end of walk.c*/