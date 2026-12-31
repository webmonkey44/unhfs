#ifndef IMAGE_H
#define IMAGE_H

/* How an opened image is used (kept for the hfs_image API). */
typedef enum
{
    IMAGE_TEMPORARY,
    IMAGE_KEEP,
    IMAGE_KEEP_IF_CONVERTED
} ImageOutputMode;

#endif
