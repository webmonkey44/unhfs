/*
 * mkdisks.c -- builds the synthetic test disks in tests/disks/.
 *
 *   mkdisks OUTDIR
 *
 * Writes, all from the same volume:
 *   edge.hfs     raw HFS volume
 *   edge.image   DiskCopy 4.2
 *   edge.hda     partitioned hard disk (Apple partition map, 512)
 *   edge.cdr     Apple CD layout (driver descriptor says 2048, map
 *                counts 512-byte blocks)
 * and edge-ja.hfs, a volume written as if on a Japanese system.
 *
 * Output is byte-identical on every run: time() is pinned below, so
 * libhfs stamps fixed dates.
 *
 * Contents of edge.hfs:
 *   Scripts/flagged    one name per Mac OS script, script set in the
 *                      Finder info (fdScript/frScript)
 *   Scripts/unflagged  the same names with no script (guessed)
 *   Edge               '/', '.', '..', leading dots and spaces, control
 *                      characters, Icon\r, 31-byte names, Apple logo,
 *                      euro, option-space, %NAME clashes, UTF-8 bytes
 *   Forks              data/resource fork mixes, fragmented files (extents
 *                      overflow file), odd type/creator, flags, dates
 *   Deep               12 levels of 31-byte folder names
 *   Many               400 files and 40 folders (multi-level catalog)
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include "hfs.h"
#include "macenc.h"

#define TIMEDIFF 2082844800L
#define FIXED_TIME 946728000L           /* 2000-01-01 12:00 */

/* Pin the clock libhfs reads. */
time_t time(time_t *t)
{
    if (t)
        *t = FIXED_TIME;
    return FIXED_TIME;
}

static hfsvol *vol;

static void die(const char *what)
{
    fprintf(stderr, "mkdisks: %s: %s\n", what, hfs_error ? hfs_error : "?");
    exit(1);
}

/* UTF-8 to bytes in encoding ID, via the decode tables. */
static size_t encode(const char *id, const char *utf8, char *out)
{
    const MacEncoding *e = macenc_by_name(id);
    const unsigned char *u = (const unsigned char *)utf8;
    size_t n = 0;
    int i;

    while (*u) {
        unsigned c;
        int found = 0;

        if (*u < 0x80) { c = *u++; }
        else if (*u < 0xE0) { c = (unsigned)(*u & 0x1F) << 6 | (u[1] & 0x3F); u += 2; }
        else { c = (unsigned)(*u & 0x0F) << 12 | (unsigned)(u[1] & 0x3F) << 6 | (u[2] & 0x3F); u += 3; }
        if (c < 0x80) {
            out[n++] = (char)c;
            continue;
        }
        for (i = 0; i < e->nmap; i++) {
            if (e->map[i].uni == c && e->map[i].mac >= 0x80) {
                if (e->map[i].mac > 0xFF)
                    out[n++] = (char)(e->map[i].mac >> 8);
                out[n++] = (char)e->map[i].mac;
                found = 1;
                break;
            }
        }
        if (!found) {
            fprintf(stderr, "mkdisks: U+%04X not in %s\n", c, id);
            exit(1);
        }
    }
    out[n] = '\0';
    return n;
}

static void fill(char *buf, unsigned long n, unsigned seed)
{
    unsigned long i;

    for (i = 0; i < n; i++)
        buf[i] = (char)((i * 7 + seed * 13 + (i >> 8)) & 0xFF);
}

static void setinfo(const char *path, unsigned char script, short fdflags,
                    int locked, long crdate, long mddate)
{
    hfsdirent ent;

    if (hfs_stat(vol, path, &ent) < 0)
        die(path);
    ent.script = script;
    ent.fdflags = fdflags;
    if (locked)
        ent.flags |= HFS_ISLOCKED;
    ent.crdate = crdate;
    ent.mddate = mddate;
    ent.bkdate = 0 - TIMEDIFF;
    if (hfs_setattr(vol, path, &ent) < 0)
        die(path);
}

static void mkfile(const char *dir, const char *name, unsigned char script,
                   const char *type, const char *creator,
                   unsigned long dsize, unsigned long rsize, unsigned seed)
{
    char path[1024], *buf;
    hfsfile *f;

    snprintf(path, sizeof(path), "%s:%s", dir, name);
    f = hfs_create(vol, path, type, creator);
    if (!f)
        die(path);
    buf = malloc(dsize + rsize + 1);
    fill(buf, dsize, seed);
    if (dsize && hfs_write(f, buf, dsize) != dsize)
        die(path);
    if (rsize) {
        fill(buf, rsize, seed + 1000);
        if (hfs_setfork(f, 1) < 0 || hfs_write(f, buf, rsize) != rsize)
            die(path);
    }
    free(buf);
    if (hfs_close(f) < 0)
        die(path);
    setinfo(path, script, 0, 0, FIXED_TIME, FIXED_TIME);
}

static void mkdir_(const char *path, unsigned char script)
{
    if (hfs_mkdir(vol, path) < 0)
        die(path);
    setinfo(path, script, 0, 0, FIXED_TIME, FIXED_TIME);
}

/* One sample per Mac OS encoding: id, script code (-1: region variant,
 * cannot be flagged), name. */
static const struct { const char *id; int script; const char *text; }
samples[] = {
    {"roman", 0, "Café crème brûlée"},
    {"japanese", 1, "日本語のファイル"},
    {"chinesetrad", 2, "請先閱讀"},
    {"korean", 3, "읽어보기"},
    {"arabic", 4, "اقرأني"},
    {"hebrew", 5, "קרא אותי"},
    {"greek", 6, "Διάβασέ με"},
    {"cyrillic", 7, "Прочтите меня"},
    {"thai", 21, "อ่านก่อน"},
    {"chinesesimp", 25, "请先阅读"},
    {"centeuro", 29, "Kilka słów o pliku"},
    {"icelandic", -1, "Þjóðhátíð"},
    {"turkish", -1, "Dosya Hakkında"},
    {"croatian", -1, "Pročitaj"},
    {"romanian", -1, "Școală"},
    {"farsi", -1, "گزارش"},
};

static void scripts(void)
{
    char name[64];
    size_t i;

    mkdir_(":Scripts", 0);
    mkdir_(":Scripts:flagged", 0);
    mkdir_(":Scripts:unflagged", 0);
    for (i = 0; i < sizeof(samples) / sizeof(samples[0]); i++) {
        if (encode(samples[i].id, samples[i].text, name) > 31) {
            fprintf(stderr, "mkdisks: %s sample too long\n", samples[i].id);
            exit(1);
        }
        if (samples[i].script >= 0)
            mkfile(":Scripts:flagged", name, 0x80 | samples[i].script,
                   "TEXT", "ttxt", 100 + i, 0, (unsigned)i);
        mkfile(":Scripts:unflagged", name, 0, "TEXT", "ttxt",
               100 + i, 0, (unsigned)i);
    }
    /* A flagged folder with a flagged child. */
    encode("japanese", "資料", name);
    {
        char path[64], child[64];
        snprintf(path, sizeof(path), ":Scripts:flagged:%s", name);
        mkdir_(path, 0x81);
        encode("japanese", "説明書", child);
        mkfile(path, child, 0x81, "TEXT", "ttxt", 10, 0, 99);
    }
}

static void edge(void)
{
    static const char *names[] = {
        "A/ROSE", "/", ".", "..", "__", ".hidden", " leading space",
        "trailing space ", "Icon\r", "tab\there", "ctrl\x01\x1f",
        "del\x7f", "-dash first", "star*quest?<pipe|>",
        "ThirtyOneCharacterNameXXXXXXXX1",
        "\x80\x81\x82\x83\x84\x85\x86\x87\x88\x89\x8a\x8b\x8c\x8d\x8e\x8f"
        "\x90\x91\x92\x93\x94\x95\x96\x97\x98\x99\x9a\x9b\x9c\x9d\x9e",
        "\xf0 Apple logo", "Price \xdb" "5", "option\xcaspace",
        "Trade\xaa bullet\xa5 dots\xc9", "\xa5" "Bullet first",
        "Diskettekopie\x91n", "K\xbf" "benhavn", "UTF-8 Caf\xc3\xa9",
        "Mac\xa8 Delta \xc6", "Sm\xf6rg\xc6sbord", "%Resource Name",
    };
    size_t i;

    mkdir_(":Edge", 0);
    for (i = 0; i < sizeof(names) / sizeof(names[0]); i++)
        mkfile(":Edge", names[i], 0, "TEXT", "ttxt", 20 + i, 0, (unsigned)i);
    /* Its resource fork would be "%Resource Name": a clash. */
    mkfile(":Edge", "Resource Name", 0, "rsrc", "RSED", 10, 300, 77);
    mkdir_(":Edge:Folder \xc4", 0);
    mkfile(":Edge:Folder \xc4", "inside", 0, "TEXT", "ttxt", 5, 0, 5);
}

static void forks(void)
{
    char path[64], *buf;
    hfsfile *a, *b;
    int i;

    mkdir_(":Forks", 0);
    mkfile(":Forks", "data only", 0, "TEXT", "ttxt", 1000, 0, 1);
    mkfile(":Forks", "rsrc only", 0, "rsrc", "RSED", 0, 700, 2);
    mkfile(":Forks", "both forks", 0, "APPL", "????", 4096, 2048, 3);
    mkfile(":Forks", "empty", 0, "TEXT", "ttxt", 0, 0, 4);
    mkfile(":Forks", "type EUD\xc6", 0, "EUD\xc6", "\x01\x02\x7f\xff",
           10, 0, 5);

    /* Two files written in turns: many extents, overflow file. */
    a = hfs_create(vol, ":Forks:frag A", "BINA", "????");
    b = hfs_create(vol, ":Forks:frag B", "BINA", "????");
    if (!a || !b)
        die("frag");
    buf = malloc(512);
    for (i = 0; i < 300; i++) {
        fill(buf, 512, 10 + i);
        if (hfs_write(a, buf, 512) != 512 || hfs_write(b, buf, 512) != 512)
            die("frag write");
        if (i % 3 == 0) {
            if (hfs_setfork(a, 1) < 0 || hfs_write(a, buf, 512) != 512 ||
                hfs_setfork(a, 0) < 0 || hfs_seek(a, 0, HFS_SEEK_END) == (unsigned long)-1)
                die("frag rsrc");
        }
    }
    free(buf);
    hfs_close(a);
    hfs_close(b);
    setinfo(":Forks:frag A", 0, 0, 0, FIXED_TIME, FIXED_TIME);
    setinfo(":Forks:frag B", 0, 0, 0, FIXED_TIME, FIXED_TIME);

    mkfile(":Forks", "locked", 0, "TEXT", "ttxt", 10, 0, 6);
    setinfo(":Forks:locked", 0, 0, 1, FIXED_TIME, FIXED_TIME);
    mkfile(":Forks", "invisible", 0, "TEXT", "ttxt", 10, 0, 7);
    setinfo(":Forks:invisible", 0, 0x4000, 0, FIXED_TIME, FIXED_TIME);
    mkfile(":Forks", "date 1904", 0, "TEXT", "ttxt", 10, 0, 8);
    setinfo(":Forks:date 1904", 0, 0, 0, 0 - TIMEDIFF, 0 - TIMEDIFF);
    mkfile(":Forks", "date 2040", 0, "TEXT", "ttxt", 10, 0, 9);
    setinfo(":Forks:date 2040", 0, 0, 0, 0xFFFFFFFFL - TIMEDIFF,
            0xFFFFFFFFL - TIMEDIFF);
    mkfile(":Forks", "date 1970", 0, "TEXT", "ttxt", 10, 0, 10);
    setinfo(":Forks:date 1970", 0, 0, 0, 0, 0);
    (void)path;
}

static void deep(void)
{
    char path[1024] = ":Deep";
    int i;

    mkdir_(path, 0);
    for (i = 1; i <= 12; i++) {
        size_t n = strlen(path);
        snprintf(path + n, sizeof(path) - n,
                 ":Level %02d folder name xxxxxxxxx", i);
        mkdir_(path, 0);
    }
    mkfile(path, "bottom", 0, "TEXT", "ttxt", 6, 0, 11);
}

static void many(void)
{
    char name[32], dir[64];
    int i;

    mkdir_(":Many", 0);
    for (i = 0; i < 400; i++) {
        snprintf(name, sizeof(name), "File %03d", i);
        mkfile(":Many", name, 0, "TEXT", "ttxt", (unsigned long)i, 0,
               (unsigned)i);
    }
    for (i = 0; i < 40; i++) {
        snprintf(dir, sizeof(dir), ":Many:Folder %02d", i);
        mkdir_(dir, 0);
    }
}

static void japanese(void)
{
    static const char *flagged[] = {
        "システム", "書類", "アプリケーション", "初期設定", "読んでください",
    };
    char name[64];
    size_t i;

    for (i = 0; i < sizeof(flagged) / sizeof(flagged[0]); i++) {
        encode("japanese", flagged[i], name);
        mkfile("", name, 0x81, "TEXT", "ttxt", 10 + i, 0, (unsigned)i);
    }
    /* Unflagged, as written on a Japanese system. 子 reads as
     * "éq" in MacRoman. */
    encode("japanese", "子", name);
    mkfile("", name, 0, "TEXT", "ttxt", 7, 0, 20);
    encode("japanese", "Macのファイル", name);
    mkfile("", name, 0, "TEXT", "ttxt", 8, 0, 21);
    mkfile("", "ReadMe", 0, "TEXT", "ttxt", 9, 0, 22);
    /* MacRoman bytes that are not valid Shift-JIS stay MacRoman. */
    mkfile("", "Caf\x8e", 0, "TEXT", "ttxt", 9, 0, 23);
}

/* Directory dates change when children are added: set them last. */
static void fix_dates(const char *path)
{
    hfsdir *d = hfs_opendir(vol, path);
    hfsdirent ent;
    char sub[1024];
    char (*kids)[64] = calloc(512, 64);
    int n = 0, i;

    if (!d)
        die(path);
    while (hfs_readdir(d, &ent) == 0)
        if (ent.flags & HFS_ISDIR && n < 512)
            snprintf(kids[n++], 64, "%s", ent.name);
    hfs_closedir(d);
    for (i = 0; i < n; i++) {
        snprintf(sub, sizeof(sub), "%s:%s", strcmp(path, ":") ? path : "",
                 kids[i]);
        fix_dates(sub);
        if (hfs_stat(vol, sub, &ent) < 0)
            die(sub);
        ent.mddate = FIXED_TIME;
        if (hfs_setattr(vol, sub, &ent) < 0)
            die(sub);
    }
    free(kids);
}

static void make_volume(const char *file, const char *vname,
                        unsigned long kb, void (*fill_fn)(void))
{
    FILE *fp = fopen(file, "wb");
    hfsvolent ve;

    if (!fp || fseek(fp, (long)kb * 1024 - 1, SEEK_SET) || fputc(0, fp) == EOF)
        die(file);
    fclose(fp);
    if (hfs_format(file, 0, 0, vname, 0, NULL) < 0)
        die("format");
    vol = hfs_mount(file, 0, HFS_MODE_RDWR);
    if (!vol)
        die("mount");
    fill_fn();
    fix_dates(":");
    if (hfs_vstat(vol, &ve) < 0)
        die("vstat");
    ve.crdate = ve.mddate = FIXED_TIME;
    ve.bkdate = 0 - TIMEDIFF;
    if (hfs_vsetattr(vol, &ve) < 0 || hfs_umount(vol) < 0)
        die("umount");
}

static void edge_all(void)
{
    scripts();
    edge();
    forks();
    deep();
    many();
}

static unsigned char *slurp(const char *file, unsigned long *n)
{
    FILE *fp = fopen(file, "rb");
    unsigned char *buf;

    if (!fp)
        die(file);
    fseek(fp, 0, SEEK_END);
    *n = (unsigned long)ftell(fp);
    rewind(fp);
    buf = malloc(*n);
    if (fread(buf, 1, *n, fp) != *n)
        die(file);
    fclose(fp);
    return buf;
}

static void put32(unsigned char *p, unsigned long v)
{
    p[0] = (unsigned char)(v >> 24);
    p[1] = (unsigned char)(v >> 16);
    p[2] = (unsigned char)(v >> 8);
    p[3] = (unsigned char)v;
}

static void put16(unsigned char *p, unsigned v)
{
    p[0] = (unsigned char)(v >> 8);
    p[1] = (unsigned char)v;
}

static void write_all(const char *file, const void *a, unsigned long na,
                      const void *b, unsigned long nb, unsigned long pad)
{
    FILE *fp = fopen(file, "wb");
    unsigned long i;

    if (!fp || fwrite(a, 1, na, fp) != na || fwrite(b, 1, nb, fp) != nb)
        die(file);
    for (i = 0; i < pad; i++)
        fputc(0, fp);
    fclose(fp);
}

static void dc42(const char *out, const unsigned char *v, unsigned long n,
                 const char *vname)
{
    unsigned char h[84];
    unsigned long sum = 0, i;

    memset(h, 0, sizeof(h));
    h[0] = (unsigned char)strlen(vname);
    memcpy(h + 1, vname, strlen(vname));
    put32(h + 64, n);
    for (i = 0; i + 1 < n; i += 2) {
        sum += (unsigned long)(v[i] << 8 | v[i + 1]);
        sum = ((sum >> 1) | (sum << 31)) & 0xFFFFFFFFUL;
    }
    put32(h + 72, sum);
    h[80] = 3;                  /* 1440K: the nearest real format */
    h[81] = 0x22;
    put16(h + 82, 0x0100);
    write_all(out, h, sizeof(h), v, n, 0);
}

static void apm(const char *out, const unsigned char *v, unsigned long n,
                unsigned ddr_block)
{
    /* DDR, map entries in 512-byte blocks 1..3, volume at block 64. */
    unsigned long vblocks = n / 512, total = 64 + vblocks + 64;
    unsigned char *h = calloc(64, 512);
    static const char *types[] = {
        "Apple_partition_map", "Apple_HFS", "Apple_Free",
    };
    static const char *pnames[] = { "Apple", "Untitled", "Extra" };
    unsigned long start[] = { 1, 64, 64 + vblocks };
    unsigned long count[] = { 63, vblocks, 64 };
    int i;

    put16(h, 0x4552);
    put16(h + 2, ddr_block);
    put32(h + 4, total * 512 / ddr_block);
    for (i = 0; i < 3; i++) {
        unsigned char *e = h + 512 * (i + 1);
        put16(e, 0x504D);
        put32(e + 4, 3);
        put32(e + 8, start[i]);
        put32(e + 12, count[i]);
        strcpy((char *)e + 16, pnames[i]);
        strcpy((char *)e + 48, types[i]);
        put32(e + 84, count[i]);
        put32(e + 88, i == 1 ? 0x33 : 0x03);
    }
    {
        FILE *fp = fopen(out, "wb");
        unsigned long k;
        if (!fp || fwrite(h, 1, 64 * 512, fp) != 64 * 512 ||
            fwrite(v, 1, n, fp) != n)
            die(out);
        for (k = 0; k < 64 * 512; k++)
            fputc(0, fp);
        fclose(fp);
    }
    free(h);
}

int main(int argc, char **argv)
{
    char raw[1024], out[1024], vname[32], jname[32];
    unsigned char *v;
    unsigned long n;

    if (argc != 2) {
        fprintf(stderr, "usage: mkdisks OUTDIR\n");
        return 2;
    }
    encode("roman", "Edge Cases ƒ", vname);
    snprintf(raw, sizeof(raw), "%s/edge.hfs", argv[1]);
    make_volume(raw, vname, 2048, edge_all);

    v = slurp(raw, &n);
    snprintf(out, sizeof(out), "%s/edge.image", argv[1]);
    dc42(out, v, n, vname);
    snprintf(out, sizeof(out), "%s/edge.hda", argv[1]);
    apm(out, v, n, 512);
    snprintf(out, sizeof(out), "%s/edge.cdr", argv[1]);
    apm(out, v, n, 2048);
    free(v);

    encode("japanese", "日本語ディスク", jname);
    snprintf(raw, sizeof(raw), "%s/edge-ja.hfs", argv[1]);
    make_volume(raw, jname, 800, japanese);
    return 0;
}
