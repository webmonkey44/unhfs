#define _FILE_OFFSET_BITS 64
#include "hfs_image.h"
#include "util.h"

#include <stdint.h>
#include <stdio.h>
#include <string.h>

/*
 * Image layer.
 *
 * Finds the HFS volume inside the input file and points libhfs at it
 * with a byte window (os_set_window). Nothing is copied or converted
 * to temporary files. Formats, tried in this order:
 *
 *   DiskCopy 4.2   84-byte header, raw sectors follow
 *   raw HFS        'BD' at byte 1024
 *   partitioned    Apple partition map, first Apple_HFS partition
 *                  (hard disk images, hybrid CDs)
 */

void os_set_window(unsigned long long base, unsigned long long length);

static uint32_t be32(const unsigned char *p)
{
    return ((uint32_t)p[0] << 24) | ((uint32_t)p[1] << 16) |
           ((uint32_t)p[2] << 8) | p[3];
}

static uint16_t be16(const unsigned char *p)
{
    return (uint16_t)((p[0] << 8) | p[1]);
}

static int read_at(FILE *fp, unsigned long long off, void *buf, size_t n)
{
    if (fseeko(fp, (off_t)off, SEEK_SET) != 0)
        return -1;
    return fread(buf, 1, n, fp) == n ? 0 : -1;
}

static int is_hfs_at(FILE *fp, unsigned long long off)
{
    unsigned char sig[2];

    return read_at(fp, off + 1024, sig, 2) == 0 && be16(sig) == 0x4244;
}

static const char *bad_volume_kind(FILE *fp, unsigned long long off)
{
    unsigned char sig[2];

    if (read_at(fp, off + 1024, sig, 2) != 0)
        return NULL;
    if (be16(sig) == 0xD2D7)
        return "MFS";
    if (be16(sig) == 0x482B || be16(sig) == 0x4858)
        return "HFS+";
    return NULL;
}

static int find_apm(FILE *fp, unsigned long long size,
                    unsigned long long *off, unsigned long long *len)
{
    unsigned char e[512];
    uint32_t bs = 512, n, i, u;

    if (read_at(fp, 0, e, 512) == 0 && be16(e) == 0x4552) {
        uint32_t b = be16(e + 2);
        if (b == 512 || b == 1024 || b == 2048 || b == 4096)
            bs = b;
    }
    if (read_at(fp, 512, e, 512) != 0 || be16(e) != 0x504D)
        return -1;
    n = be32(e + 4);
    if (n == 0 || n > 256)
        return -1;
    for (i = 0; i < n; i++) {
        uint32_t start, count, lgstart, datacnt;
        unsigned long long o, l;

        if (read_at(fp, 512ULL * (i + 1), e, 512) != 0 || be16(e) != 0x504D)
            return -1;
        if (memcmp(e + 48, "Apple_HFS", 10) != 0)
            continue;
        start = be32(e + 8);
        count = be32(e + 12);
        lgstart = be32(e + 80);
        datacnt = be32(e + 84);
        /* Apple CDs say 2048 in the driver descriptor but count the
         * map in 512-byte blocks: try 512 first, then the DDR size. */
        for (u = 512; ; u = bs) {
            o = (unsigned long long)start * u;
            l = (unsigned long long)count * u;
            if (datacnt && lgstart + (unsigned long long)datacnt <= count) {
                o += (unsigned long long)lgstart * u;
                l = (unsigned long long)datacnt * u;
            }
            if (o < size && is_hfs_at(fp, o)) {
                if (o + l > size)
                    l = size - o;
                *off = o;
                *len = l;
                return 0;
            }
            if (u == bs)
                break;
        }
    }
    return -1;
}

int hfs_image_locate(const char *filename, unsigned long long *off,
                     unsigned long long *len, const char **kind)
{
    unsigned char h[84];
    unsigned long long size;
    const char *bad;
    FILE *fp = fopen(filename, "rb");
    int rc = -1;

    if (!fp) {
        fprintf(stderr, "Cannot open %s\n", filename);
        return -1;
    }
    if (fseeko(fp, 0, SEEK_END) != 0) {
        fclose(fp);
        return -1;
    }
    size = (unsigned long long)ftello(fp);

    if (size >= 84 && read_at(fp, 0, h, 84) == 0 && h[0] <= 63 &&
        be16(h + 82) == 0x0100 && be32(h + 64) > 0 &&
        84ULL + be32(h + 64) + be32(h + 68) <= size &&
        is_hfs_at(fp, 84)) {
        *off = 84;
        *len = be32(h + 64);
        *kind = "DiskCopy 4.2";
        rc = 0;
    } else if (is_hfs_at(fp, 0)) {
        *off = 0;
        *len = size;
        *kind = "raw HFS";
        rc = 0;
    } else if (find_apm(fp, size, off, len) == 0) {
        *kind = "partitioned";
        rc = 0;
    } else if ((bad = bad_volume_kind(fp, 0)) != NULL ||
               (size >= 84 && (bad = bad_volume_kind(fp, 84)) != NULL)) {
        fprintf(stderr, "%s: %s volumes are not supported\n", filename, bad);
    } else {
        fprintf(stderr, "%s: no HFS volume found\n", filename);
    }
    fclose(fp);
    return rc;
}

int hfs_image_open(const char *filename, char *mounted_image,
                   size_t mounted_image_size, ImageOutputMode mode)
{
    unsigned long long off, len;
    const char *kind;

    (void)mode;
    if (hfs_image_locate(filename, &off, &len, &kind) != 0)
        return -1;
    if (strlen(filename) + 1 > mounted_image_size)
        return -1;
    strcpy(mounted_image, filename);
    os_set_window(off, len);
    return 0;
}

void hfs_image_close(const char *mounted_image, ImageOutputMode mode)
{
    (void)mounted_image;
    (void)mode;
    os_set_window(0, 0);
}

int hfs_image_convert(const char *input, const char *output)
{
    unsigned long long off, len;
    const char *kind;
    char buf[65536];
    FILE *in, *out;
    int rc = 0;

    if (hfs_image_locate(input, &off, &len, &kind) != 0)
        return -1;
    printf("Writing raw HFS volume from %s image...\n", kind);
    in = fopen(input, "rb");
    if (!in)
        return -1;
    out = fopen(output, "wb");
    if (!out || fseeko(in, (off_t)off, SEEK_SET) != 0) {
        fclose(in);
        if (out)
            fclose(out);
        return -1;
    }
    while (len > 0) {
        size_t n = len > sizeof(buf) ? sizeof(buf) : (size_t)len;
        if (fread(buf, 1, n, in) != n || fwrite(buf, 1, n, out) != n) {
            rc = -1;
            break;
        }
        len -= n;
    }
    fclose(in);
    if (fclose(out) != 0)
        rc = -1;
    return rc;
}

int convert_image(const char *input_filename, const char *output_filename)
{
    char output[1024];

    if (output_filename && *output_filename) {
        snprintf(output, sizeof(output), "%s", output_filename);
    } else if (util_replace_extension(input_filename, ".hfs", output,
                                      sizeof(output))) {
        return 1;
    }
    if (strcmp(output, input_filename) == 0) {
        fprintf(stderr, "Output would overwrite the input: %s\n", output);
        return 1;
    }
    if (hfs_image_convert(input_filename, output)) {
        fprintf(stderr, "Conversion failed: %s\n", input_filename);
        return 1;
    }
    printf("Wrote %s\n", output);
    return 0;
}
