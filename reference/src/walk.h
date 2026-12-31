#ifndef WALK_H
#define WALK_H

#include <stddef.h>
#include <stdint.h>
#include <limits.h>

/*
 * Traversal data contract.  HFSNode contains both raw/original identifiers
 * and decoded Unix-facing names so extraction can preserve source metadata
 * while operating safely on host paths.
 */

typedef struct HFSNode
{
    int directory;

    /* fdScript/frScript from the Finder info: bit 7 set = the low bits
     * are the Mac OS script code the name is written in. */
    unsigned char script;

    char type[20];              /* MacRoman decoded, UTF-8 */
    char creator[20];

    uint32_t data_size;
    uint32_t resource_size;

    /* Mac wall-clock times, seconds since 1970 as if UTC (1904 dates
     * are negative). */
    int64_t create_time;
    int64_t modify_time;

    /* Open libhfs volume (hfsvol *) the node belongs to; valid only
     * during the walk callback. */
    void *volume;
    
    /*
     * Original filename exactly as reported by hls.
     *
     * No character substitutions or compatibility
     * conversions are ever applied to this field.
     *
     * Examples:
     *
     *     A/ROSE
     *     Apple File Exchange
     *     Finder
     */
    char original_macos_filename[PATH_MAX];

    /*
     * Raw filename exactly as reported by hls.
     * Example:
     *     A/ROSE
     *     Finder
     *     Apple File Exchange
     */
    char macos_filename[PATH_MAX];

    /* Decoded Mac path, ':' separated (":Folder:A/ROSE"). */
    char mac_path[PATH_MAX];

    /* Raw name bytes in hex: lossless. */
    char name_hex[64];

    /*
     * Unix-safe filename.
     * Example:
     *     A∕ROSE
     *     Finder
     */
    char unix_filename[PATH_MAX];

    /*
     * Relative path.
     * Examples:
     *     Apple File Exchange Folder/Finder
     *     A∕ROSE
     */
    char unix_path[PATH_MAX];

    /*
     * HFSTools pathname.
     * Examples:
     *     :Finder
     *     :Apple File Exchange Folder:Finder
     */
    char hfs_path[PATH_MAX];

} HFSNode;

typedef int (*walk_callback)(
        const HFSNode *node,
        void *userdata);

int hfs_walk(
        const char *image_path,
        const char *directory,
        walk_callback callback,
        void *userdata);

/* Before a walk: pick the volume script and give every node a unique
 * Unix name (see walk.c). HANDLE is a LibhfsDirectory *. */
int walk_prepare(void *handle);

int hfs_mac_path(const void *node, char *output, size_t output_size);

/* Unix path of a catalog node: each ancestor's name decoded with its
 * own script code, joined with '/'. */
int hfs_unix_path(const void *node, char *output, size_t output_size);

#endif
/*end of walk.h*/