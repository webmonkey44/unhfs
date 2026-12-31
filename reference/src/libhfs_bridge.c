#include "libhfs_bridge.h"

#include <stdlib.h>
#include <stdio.h>
#include <string.h>

#include "libhfs.h"
#include "libhfs/record.h"
#include "volume.h"

/*
 * Project-owned bridge around the bundled libhfs API.  The legacy library
 * exposes transient directory records, while unhfs needs a persistent tree
 * with parent links, decoded-independent raw names, paths, and extents.  The
 * bridge builds and owns that object graph for the lifetime of one open
 * directory and converts library records into stable public structures.
 */


/*
 * ==========================================================================
 * Internal function declarations
 * ==========================================================================
 *
 * Functions may be defined in any order below.
 */
/* --------------------------------------------------------------------------
 * Internal helpers
 * -------------------------------------------------------------------------- */

static LibhfsNode *node_create(void);

static void node_destroy(
        LibhfsNode *node);

static int directory_add_node(
        LibhfsDirectory *dir,
        LibhfsNode *node);

static LibhfsNode *directory_find_cnid(
        LibhfsDirectory *dir,
        long cnid);

static int node_add_child(
        LibhfsNode *parent,
        LibhfsNode *child);

static int scan_directory(
        LibhfsDirectory *dir,
        LibhfsNode *parent);

static int populate_node(
        LibhfsDirectory *dir,
        LibhfsNode *node);

static int populate_extents(
        LibhfsDirectory *dir,
        LibhfsNode *node);

static char *build_path(
        const LibhfsNode *node);

static void copy_dirent_to_record(
        const hfsdirent *ent,
        LibhfsCatalogRecord *record);



/* --------------------------------------------------------------------------
 * Public API
 * -------------------------------------------------------------------------- */

const char *
libhfs_path(
        const LibhfsNode *node);

int libhfs_print_info(
        const char *image_path,
        const char *hfs_path);

int libhfs_get_extents(
        const char *image_path,
        const char *hfs_path,
        LibhfsExtent *extents,
        size_t max_extents,
        size_t *count);

int libhfs_open(
        const char *image_path,
        LibhfsDirectory **handle);

void libhfs_close(
        LibhfsDirectory *handle);

const char *libhfs_root_path(void);

const LibhfsNode *libhfs_root(
        LibhfsDirectory *handle);

const LibhfsNode *libhfs_find_cnid(
        LibhfsDirectory *handle,
        long cnid);

const LibhfsNode *libhfs_find_path(
        LibhfsDirectory *handle,
        const char *path);

const LibhfsNode *libhfs_parent(
        const LibhfsNode *node);

size_t libhfs_child_count(
        const LibhfsNode *node);

const LibhfsNode *libhfs_child(
        const LibhfsNode *node,
        size_t index);

const LibhfsCatalogRecord *libhfs_record(
        const LibhfsNode *node);

const LibhfsExtent *libhfs_extents(
        const LibhfsNode *node,
        size_t *count);

int libhfs_list_directory(
        LibhfsDirectory *handle,
        const char *directory_path,
        LibhfsCatalogRecord **records,
        size_t *count);

void libhfs_free_directory(
        LibhfsCatalogRecord *records);

int libhfs_lookup_path(
        LibhfsDirectory *handle,
        const char *path,
        LibhfsCatalogRecord *record);

int libhfs_get_extents_by_cnid(
        LibhfsDirectory *handle,
        long cnid,
        LibhfsExtent *extents,
        size_t max_extents,
        size_t *count);

int libhfs_lookup_cnid(
        LibhfsDirectory *handle,
        long cnid,
        LibhfsCatalogRecord *record);
/*
 * ==========================================================================
 * Implementation notes
 * ==========================================================================
 *
 * - All structure definitions belong in libhfs_bridge.h.
 * - This file contains only function implementations.
 * - Internal helper functions are forward-declared above.
 */


/*
 * ==========================================================================
 * Internal helpers
 * ==========================================================================
 */


const char *
libhfs_path(
        const LibhfsNode *node)
{
    if (!node)
        return NULL;

    return node->path;
}

static LibhfsNode *
node_create(void)
{
    LibhfsNode *node;

    node = calloc(1, sizeof(*node));

    return node;
}

static void
node_destroy(
        LibhfsNode *node)
{
    if (!node)
        return;

    free(node->children);
    free(node->path);
    free(node->unix_name);
    free(node->mac_name);
    free(node->extents);

    free(node);
}

static int
directory_add_node(
        LibhfsDirectory *dir,
        LibhfsNode *node)
{
    LibhfsNode **tmp;
    size_t new_capacity;

    if (!dir || !node)
        return -1;

    if (dir->node_count == dir->node_capacity)
    {
        new_capacity =
            dir->node_capacity ?
            dir->node_capacity * 2 :
            64;

        tmp = realloc(
                dir->nodes,
                new_capacity * sizeof(*tmp));

        if (!tmp)
            return -1;

        dir->nodes = tmp;
        dir->node_capacity = new_capacity;
    }

    dir->nodes[dir->node_count++] = node;

    return 0;
}

static LibhfsNode *
directory_find_cnid(
        LibhfsDirectory *dir,
        long cnid)
{
    size_t i;

    if (!dir)
        return NULL;

    for (i = 0; i < dir->node_count; i++)
    {
        if (dir->nodes[i]->record.cnid == cnid)
            return dir->nodes[i];
    }

    return NULL;
}

static int
node_add_child(
        LibhfsNode *parent,
        LibhfsNode *child)
{
    LibhfsNode **tmp;
    size_t new_capacity;

    if (!parent || !child)
        return -1;

    if (parent->child_count == parent->child_capacity)
    {
        new_capacity =
            parent->child_capacity ?
            parent->child_capacity * 2 :
            8;

        tmp = realloc(
                parent->children,
                new_capacity * sizeof(*tmp));

        if (!tmp)
            return -1;

        parent->children = tmp;
        parent->child_capacity = new_capacity;
    }

    parent->children[parent->child_count++] = child;

    child->parent = parent;

    return 0;
}

static int
scan_directory(
        LibhfsDirectory *dir,
        LibhfsNode *parent)
{
    hfsdir *directory;
    hfsdirent ent;

    if (!dir || !parent)
        return -1;

    directory =
        hfs_opendir(
                dir->volume,
                parent->path);

    if (!directory)
        return -1;

    while (hfs_readdir(
                directory,
                &ent) == 0)
    {
        LibhfsNode *child;

        child = node_create();

        if (!child)
        {
            hfs_closedir(directory);
            return -1;
        }

        copy_dirent_to_record(
                &ent,
                &child->record);

        if (node_add_child(
                parent,
                child))
        {
            node_destroy(child);
            hfs_closedir(directory);
            return -1;
        }

        child->path = build_path(child);

        if (!child->path)
        {
            parent->child_count--;
            node_destroy(child);
            hfs_closedir(directory);
            return -1;
        }

        if (directory_add_node(
                dir,
                child))
        {
            parent->child_count--;
            node_destroy(child);
            hfs_closedir(directory);
            return -1;
        }

        if (populate_node(
                dir,
                child))
        {
            hfs_closedir(directory);
            return -1;
        }

        if (populate_extents(
                dir,
                child))
        {
            hfs_closedir(directory);
            return -1;
        }

        if (child->record.directory)
        {
            if (scan_directory(
                    dir,
                    child))
            {
                hfs_closedir(directory);
                return -1;
            }
        }
    }

    hfs_closedir(directory);

    return 0;
}



static int
populate_node(
        LibhfsDirectory *dir,
        LibhfsNode *node)
{
    hfsdirent ent;

    if (!dir || !node)
        return -1;

    if (!node->path)
        node->path = build_path(node);

    if (!node->path)
        return -1;

    if (hfs_stat(
            dir->volume,
            node->path,
            &ent) == -1)
        return -1;

    copy_dirent_to_record(
            &ent,
            &node->record);

    /*
     * Preserve the original catalog record so future APIs can expose
     * additional metadata without another catalog lookup.
     */

    r_packdirent(&node->record.catdata, &ent);

    return 0;
}




static char *
build_path(
        const LibhfsNode *node)
{
    char *path;
    size_t length;

    if (!node)
        return NULL;

    if (node->path)
        return strdup(node->path);

    if (!node->parent)
        return strdup(":");

    if (!node->parent->path)
        return NULL;

    length =
        strlen(node->parent->path) +
        strlen(node->record.name) +
        2;

    path = malloc(length);

    if (!path)
        return NULL;

    if (strcmp(node->parent->path, ":") == 0)
        snprintf(path,
                 length,
                 ":%s",
                 node->record.name);
    else
        snprintf(path,
                 length,
                 "%s:%s",
                 node->parent->path,
                 node->record.name);

    return path;
}

static void
copy_dirent_to_record(
        const hfsdirent *ent,
        LibhfsCatalogRecord *record)
{
    memset(record, 0, sizeof(*record));

    strncpy(record->name,
            ent->name,
            HFS_MAX_FLEN);

    record->name[HFS_MAX_FLEN] = '\0';

    record->directory =
        (ent->flags & HFS_ISDIR) != 0;

    record->cnid = ent->cnid;
    record->parent_cnid = ent->parid;

    record->flags = ent->fdflags;
    record->script = ent->script;

    record->create_time = ent->crdate;
    record->modify_time = ent->mddate;

    if (!record->directory)
    {
        record->data_size =
            ent->u.file.dsize;

        record->resource_size =
            ent->u.file.rsize;

        memcpy(&record->type,
               ent->u.file.type,
               4);

        memcpy(&record->creator,
               ent->u.file.creator,
               4);
    }
}

/*
 * Prints catalog information for a given HFS path inside a raw image.
 * Uses the bundled libhfs static library.
 */
int
libhfs_print_info(
        const char *image_path,
        const char *hfs_path)
{
    LibhfsDirectory *dir;
    const LibhfsNode *node;
    const LibhfsCatalogRecord *record;

    if (!image_path || !hfs_path)
        return -1;

    if (libhfs_open(
            image_path,
            &dir))
        return -1;

    node = libhfs_find_path(
            dir,
            hfs_path);

    if (!node)
    {
        libhfs_close(dir);
        return -1;
    }

    record = libhfs_record(node);

    fprintf(stderr,
            "libhfs: Catalog entry for %s:\n",
            hfs_path);

    fprintf(stderr,
            "  CNID: %ld\n",
            record->cnid);

    fprintf(stderr,
            "  Parent CNID: %ld\n",
            record->parent_cnid);

    fprintf(stderr,
            "  Directory: %s\n",
            record->directory ? "yes" : "no");

    fprintf(stderr,
            "  Data size: %lu\n",
            (unsigned long)record->data_size);

    fprintf(stderr,
            "  Resource size: %lu\n",
            (unsigned long)record->resource_size);

    fprintf(stderr,
            "  Type: %.4s\n",
            (char *)&record->type);

    fprintf(stderr,
            "  Creator: %.4s\n",
            (char *)&record->creator);

    libhfs_close(dir);

    return 0;
}

int
libhfs_get_extents(
        const char *image_path,
        const char *hfs_path,
        LibhfsExtent *extents,
        size_t max_extents,
        size_t *count)
{
    LibhfsDirectory *dir;
    const LibhfsNode *node;
    size_t i;

    if (!image_path ||
        !hfs_path ||
        !extents ||
        !count)
        return -1;

    if (libhfs_open(
            image_path,
            &dir))
        return -1;

    node = libhfs_find_path(
            dir,
            hfs_path);

    if (!node)
    {
        libhfs_close(dir);
        return -1;
    }

    *count = node->extent_count;

    if (*count > max_extents)
        *count = max_extents;

    for (i = 0; i < *count; i++)
        extents[i] = node->extents[i];

    libhfs_close(dir);

    return 0;
}


/*new*/






int
libhfs_open(
        const char *image_path,
        LibhfsDirectory **handle)
{
    LibhfsDirectory *dir;

    if (!image_path || !handle)
        return -1;

    dir = calloc(1, sizeof(*dir));

    if (!dir)
        return -1;

    dir->volume =
        hfs_mount(
                image_path,
                0,
                HFS_MODE_RDONLY);

    if (!dir->volume)
    {
        free(dir);
        return -1;
    }

    dir->root = node_create();

    if (!dir->root)
    {
        hfs_umount(dir->volume);
        free(dir);
        return -1;
    }

    dir->root->path = strdup(":");

    if (!dir->root->path)
    {
        node_destroy(dir->root);
        hfs_umount(dir->volume);
        free(dir);
        return -1;
    }

    if (populate_node(
            dir,
            dir->root))
    {
        node_destroy(dir->root);
        hfs_umount(dir->volume);
        free(dir);
        return -1;
    }

    if (directory_add_node(
            dir,
            dir->root))
    {
        node_destroy(dir->root);
        hfs_umount(dir->volume);
        free(dir);
        return -1;
    }

    if (scan_directory(
            dir,
            dir->root))
    {
        libhfs_close(dir);
        return -1;
    }

    *handle = dir;

    return 0;
}


void
libhfs_close(
        LibhfsDirectory *handle)
{
    size_t i;

    if (!handle)
        return;

    /*
     * Destroy every cached node.
     *
     * Nodes are stored in the flat index, so each node is destroyed
     * exactly once. node_destroy() is responsible only for freeing
     * memory owned by the node itself (children array, path,
     * extents, etc.) and must NOT recurse into children.
     */

    if (handle->nodes)
    {
        for (i = 0; i < handle->node_count; i++)
        {
            if (handle->nodes[i])
                node_destroy(handle->nodes[i]);
        }

        free(handle->nodes);

        handle->nodes = NULL;
        handle->node_count = 0;
        handle->node_capacity = 0;
    }

    handle->root = NULL;

    /*
     * Finally unmount the volume.
     */

    if (handle->volume)
    {
        hfs_umount(handle->volume);
        handle->volume = NULL;
    }

    free(handle);
}


const char *
libhfs_root_path(void)
{
    return ":";
}

const LibhfsNode *
libhfs_root(
        LibhfsDirectory *handle)
{
    if (!handle)
        return NULL;

    return handle->root;
}

const LibhfsNode *
libhfs_find_cnid(
        LibhfsDirectory *handle,
        long cnid)
{
    return directory_find_cnid(
            handle,
            cnid);
}

const LibhfsNode *
libhfs_find_path(
        LibhfsDirectory *handle,
        const char *path)
{
    size_t i;

    if (!handle || !path)
        return NULL;

    for (i = 0; i < handle->node_count; i++)
    {
        LibhfsNode *node = handle->nodes[i];

        if (!node->path)
            continue;

        if (strcmp(node->path, path) == 0)
            return node;
    }

    return NULL;
}


const LibhfsNode *
libhfs_parent(
        const LibhfsNode *node)
{
    if (!node)
        return NULL;

    return node->parent;
}

size_t
libhfs_child_count(
        const LibhfsNode *node)
{
    if (!node)
        return 0;

    return node->child_count;
}

const LibhfsNode *
libhfs_child(
        const LibhfsNode *node,
        size_t index)
{
    if (!node)
        return NULL;

    if (index >= node->child_count)
        return NULL;

    return node->children[index];
}

const LibhfsCatalogRecord *
libhfs_record(
        const LibhfsNode *node)
{
    if (!node)
        return NULL;

    return &node->record;
}

const LibhfsExtent *
libhfs_extents(
        const LibhfsNode *node,
        size_t *count)
{
    if (count)
        *count = 0;

    if (!node)
        return NULL;

    if (count)
        *count = node->extent_count;

    return node->extents;
}

int
libhfs_list_directory(
        LibhfsDirectory *handle,
        const char *directory_path,
        LibhfsCatalogRecord **records,
        size_t *count)
{
    const LibhfsNode *dir;
    LibhfsCatalogRecord *list;
    size_t i;

    if (!handle ||
        !directory_path ||
        !records ||
        !count)
        return -1;

    dir = libhfs_find_path(
            handle,
            directory_path);

    if (!dir)
        return -1;

    if (!dir->record.directory)
        return -1;

    list = calloc(
            dir->child_count,
            sizeof(*list));

    if (!list && dir->child_count)
        return -1;

    for (i = 0; i < dir->child_count; i++)
        list[i] = dir->children[i]->record;

    *records = list;
    *count = dir->child_count;

    return 0;
}


void
libhfs_free_directory(
        LibhfsCatalogRecord *records)
{
    free(records);
}


int
libhfs_lookup_path(
        LibhfsDirectory *handle,
        const char *path,
        LibhfsCatalogRecord *record)
{
    const LibhfsNode *node;

    if (!handle || !path || !record)
        return -1;

    node = libhfs_find_path(
            handle,
            path);

    if (!node)
        return -1;

    *record = node->record;

    return 0;
}







int
libhfs_get_extents_by_cnid(
        LibhfsDirectory *handle,
        long cnid,
        LibhfsExtent *extents,
        size_t max_extents,
        size_t *count)
{
    const LibhfsNode *node;
    size_t i;

    if (!handle ||
        !extents ||
        !count)
        return -1;

    node = libhfs_find_cnid(
            handle,
            cnid);

    if (!node)
        return -1;

    *count = node->extent_count;

    if (*count > max_extents)
        *count = max_extents;

    for (i = 0; i < *count; i++)
        extents[i] = node->extents[i];

    return 0;
}

int
libhfs_lookup_cnid(
        LibhfsDirectory *handle,
        long cnid,
        LibhfsCatalogRecord *record)
{
    const LibhfsNode *node;

    if (!handle || !record)
        return -1;

    node = libhfs_find_cnid(
            handle,
            cnid);

    if (!node)
        return -1;

    *record = node->record;

    return 0;
}

static int
populate_extents(
        LibhfsDirectory *dir,
        LibhfsNode *node)
{
    CatDataRec data;
    long parid;
    char fname[HFS_MAX_FLEN + 1];
    size_t count;
    int i;

    if (!dir || !node)
        return -1;

    if (node->record.directory)
        return 0;

    if (node->extents)
        return 0;

    if (v_resolve(
            &dir->volume,
            node->path,
            &data,
            &parid,
            fname,
            NULL) == -1)
        return -1;

    node->extents = calloc(
            3,
            sizeof(*node->extents));

    if (!node->extents)
        return -1;

    count = 0;

    for (i = 0; i < 3; i++)
    {
        ExtDescriptor ex;

        ex = data.u.fil.filExtRec[i];

        if (ex.xdrNumABlks == 0)
            continue;

        node->extents[count].offset =
            (uint64_t)dir->volume->vstart * HFS_BLOCKSZ +
            (uint64_t)ex.xdrStABN * dir->volume->mdb.drAlBlkSiz;

        node->extents[count].length =
            (uint64_t)ex.xdrNumABlks *
            dir->volume->mdb.drAlBlkSiz;

        count++;
    }

    node->extent_count = count;
    node->extent_capacity = 3;

    return 0;
}


/*END OF libhfs_bridge.c*/
/*end of libhfs_bridge.c*/