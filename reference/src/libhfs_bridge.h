#ifndef LIBHFS_BRIDGE_H
#define LIBHFS_BRIDGE_H

#include <stddef.h>
#include <stdint.h>

#include "libhfs/libhfs.h"

/*
 * Stable public view of the bundled libhfs data.  Callers may traverse and
 * inspect these objects but must release the complete graph through
 * libhfs_close(), never by freeing an individual node directly.
 */

#ifdef __cplusplus
extern "C" {
#endif

/*INSTRUCTION: ensure all structs used in libhfs_bridge.h and libhfs_bridge.c are stored here and not clogging up the libhfs_bridge.c file irregardless if they are publicly used or not*/

/*
 * --------------------------------------------------------------------------
 *  Extent descriptor
 * --------------------------------------------------------------------------
 */
typedef struct
{
    uint64_t offset;
    uint64_t length;

} LibhfsExtent;

/*
 * --------------------------------------------------------------------------
 *  Public catalog record
 * --------------------------------------------------------------------------
 *
 *  This is a stable representation of a catalog record.
 *
 *  The original libhfs CatDataRec is retained so later APIs can expose
 *  additional metadata without requiring another catalog lookup.
 */

typedef struct
{
    char name[HFS_MAX_FLEN + 1];

    int directory;

    uint32_t type;
    uint32_t creator;

    uint64_t data_size;
    uint64_t resource_size;

    long cnid;
    long parent_cnid;

    uint16_t flags;

    unsigned char script;       /* fdScript/frScript: bit 7 = valid script */

    int64_t create_time;        /* Mac wall clock as Unix seconds */
    int64_t modify_time;

    CatDataRec catdata;

} LibhfsCatalogRecord;

/*
 * --------------------------------------------------------------------------
 *  Persistent filesystem node
 * --------------------------------------------------------------------------
 *
 *  These objects live for the lifetime of a mounted LibhfsDirectory.
 *
 *  Nodes are owned by the directory and must never be freed directly.
 */

typedef struct LibhfsNode
{
    LibhfsCatalogRecord record;

    struct LibhfsNode *parent;

    struct LibhfsNode **children;
    size_t child_count;
    size_t child_capacity;

    char *path;

    char *unix_name;            /* unique decoded name, set by walk_prepare() */
    char *mac_name;             /* decoded name as the Mac shows it */
    const char *encoding;       /* encoding id used for unix_name */

    LibhfsExtent *extents;
    size_t extent_count;
    size_t extent_capacity;

    uint32_t state;

} LibhfsNode;


typedef struct
{
    hfsvol *volume;

    LibhfsNode *root;

    LibhfsNode **nodes;

    size_t node_count;
    size_t node_capacity;

} LibhfsDirectory;







/*
 * ==========================================================================
 *  Mount / unmount
 * ==========================================================================
 */

int
libhfs_open(
        const char *image_path,
        LibhfsDirectory **handle);

void
libhfs_close(
        LibhfsDirectory *handle);


/*
 * ==========================================================================
 *  New persistent object model
 * ==========================================================================
 *
 *  These APIs will eventually become the preferred interface.
 *  Existing APIs remain available below for backwards compatibility.
 */

/*
 * Returns the root filesystem node.
 */

const LibhfsNode *
libhfs_root(
        LibhfsDirectory *handle);


/*
 * Lookup.
 */

const LibhfsNode *
libhfs_find_path(
        LibhfsDirectory *handle,
        const char *path);

const LibhfsNode *
libhfs_find_cnid(
        LibhfsDirectory *handle,
        long cnid);


/*
 * Tree traversal.
 */

const LibhfsNode *
libhfs_parent(
        const LibhfsNode *node);

size_t
libhfs_child_count(
        const LibhfsNode *node);

const LibhfsNode *
libhfs_child(
        const LibhfsNode *node,
        size_t index);


/*
 * Accessors.
 */

const LibhfsCatalogRecord *
libhfs_record(
        const LibhfsNode *node);

const LibhfsExtent *
libhfs_extents(
        const LibhfsNode *node,
        size_t *count);

const char *
libhfs_path(
        const LibhfsNode *node);


/*
 * ==========================================================================
 *  Legacy API
 * ==========================================================================
 *
 *  These remain implemented while callers are migrated onto the object model.
 */

/*
 * Directory enumeration.
 */

const char *
libhfs_root_path(void);

int
libhfs_list_directory(
        LibhfsDirectory *handle,
        const char *directory_path,
        LibhfsCatalogRecord **records,
        size_t *count);

void
libhfs_free_directory(
        LibhfsCatalogRecord *records);


/*
 * Lookup.
 */

int
libhfs_lookup_path(
        LibhfsDirectory *handle,
        const char *path,
        LibhfsCatalogRecord *record);

int
libhfs_lookup_cnid(
        LibhfsDirectory *handle,
        long cnid,
        LibhfsCatalogRecord *record);


/*
 * Extents.
 */

int
libhfs_get_extents_by_cnid(
        LibhfsDirectory *handle,
        long cnid,
        LibhfsExtent *extents,
        size_t max_extents,
        size_t *count);




/*
 * ==========================================================================
 *  Legacy convenience helpers
 * ==========================================================================
 *
 *  These mount the image, perform one operation, and immediately unmount.
 */

int
libhfs_get_extents(
        const char *image_path,
        const char *hfs_path,
        LibhfsExtent *extents,
        size_t max_extents,
        size_t *count);

int
libhfs_print_info(
        const char *image_path,
        const char *hfs_path);






#ifdef __cplusplus
}
#endif

#endif /* LIBHFS_BRIDGE_H */

/*END OF libhfs_bridge.h*/
/*end of libhfs_bridge.h*/