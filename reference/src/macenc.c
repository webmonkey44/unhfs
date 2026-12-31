/*
 * macenc.c -- see macenc.h.
 */
#include "macenc.h"

#include <stdlib.h>
#include <string.h>
#include <strings.h>

const MacEncoding *
macenc_by_script(int script)
{
    int i;
    for (i = 0; i < macenc_count; i++)
        if (macenc_list[i].script == script)
            return &macenc_list[i];
    return NULL;
}

const MacEncoding *
macenc_by_name(const char *name)
{
    int i;
    char *end;
    long n;

    if (!name || !*name)
        return NULL;
    n = strtol(name, &end, 10);
    if (*end == '\0')
        return macenc_by_script((int)n);
    for (i = 0; i < macenc_count; i++)
        if (strcasecmp(name, macenc_list[i].id) == 0 ||
            strcasecmp(name, macenc_list[i].name) == 0)
            return &macenc_list[i];
    return NULL;
}

static int
is_lead(const MacEncoding *enc, unsigned char b)
{
    unsigned k;
    if (b < 0x80)
        return 0;
    k = b - 0x80u;
    return (enc->lead[k >> 4] >> (k & 15)) & 1;
}

static int
put_utf8(uint32_t c, char *out, size_t *pos, size_t size)
{
    unsigned char buf[4];
    size_t n, i;

    /* Apple's transcoding hints (U+F860-U+F87F) only steer round trips
     * back to Mac bytes; in a file name they are invisible junk. */
    if (c >= 0xF860 && c <= 0xF87F)
        return 0;
    if (c < 0x80) { buf[0] = (unsigned char)c; n = 1; }
    else if (c < 0x800) { buf[0] = 0xC0 | (c >> 6); buf[1] = 0x80 | (c & 0x3F); n = 2; }
    else if (c < 0x10000) { buf[0] = 0xE0 | (c >> 12); buf[1] = 0x80 | ((c >> 6) & 0x3F);
        buf[2] = 0x80 | (c & 0x3F); n = 3; }
    else { buf[0] = 0xF0 | (c >> 18); buf[1] = 0x80 | ((c >> 12) & 0x3F);
        buf[2] = 0x80 | ((c >> 6) & 0x3F); buf[3] = 0x80 | (c & 0x3F); n = 4; }
    if (*pos + n >= size)
        return -1;
    for (i = 0; i < n; i++)
        out[(*pos)++] = (char)buf[i];
    return 0;
}

static const MacEncPair *
find_pair(const MacEncoding *enc, uint16_t code)
{
    int lo = 0, hi = enc->nmap - 1;
    while (lo <= hi) {
        int mid = (lo + hi) / 2;
        if (enc->map[mid].mac == code) return &enc->map[mid];
        if (enc->map[mid].mac < code) lo = mid + 1; else hi = mid - 1;
    }
    return NULL;
}

static const MacEncSeq *
find_seq(const MacEncoding *enc, uint16_t code)
{
    int lo = 0, hi = enc->nseq - 1;
    while (lo <= hi) {
        int mid = (lo + hi) / 2;
        if (enc->seq[mid].mac == code) return &enc->seq[mid];
        if (enc->seq[mid].mac < code) lo = mid + 1; else hi = mid - 1;
    }
    return NULL;
}

int
macenc_decode(const MacEncoding *enc, const unsigned char *in, size_t len,
              char *out, size_t outsize)
{
    size_t i = 0, pos = 0;

    if (!enc || !out || outsize == 0)
        return -1;
    while (i < len) {
        uint16_t code = in[i];
        const MacEncPair *p;
        const MacEncSeq *s;

        if (is_lead(enc, in[i])) {
            if (i + 1 >= len)
                return -1;              /* lead byte cut off */
            code = (uint16_t)((in[i] << 8) | in[i + 1]);
            i += 2;
        } else {
            i += 1;
        }
        if ((p = find_pair(enc, code)) != NULL) {
            if (put_utf8(p->uni, out, &pos, outsize)) return -1;
        } else if ((s = find_seq(enc, code)) != NULL) {
            int k;
            for (k = 0; k < s->n; k++)
                if (put_utf8(s->cp[k], out, &pos, outsize)) return -1;
        } else if (code < 0x80) {
            if (put_utf8(code, out, &pos, outsize)) return -1;  /* ASCII */
        } else {
            return -1;                  /* unmapped in this encoding */
        }
    }
    out[pos] = '\0';
    return 0;
}
