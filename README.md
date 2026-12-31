# unhfs and tohfs

tar -x and tar -c for Classic Macintosh HFS disk images: unhfs
extracts an image, tohfs makes one from a folder.

    unhfs Disk.image             extract into ./Disk
    unhfs -t Disk.image          list
    unhfs -c Disk.image          read every fork, write nothing
    unhfs -C out Disk.image 'System Folder/*'

A file's data fork is extracted as NAME and its resource fork, if not
empty, as %NAME (the hfsutils and Retro68 convention).

No external tools are needed. This repository has two versions that
produce the same output, byte for byte:

- the Rust version (this folder): `cargo build --release`
- the C reference in reference/, on the bundled libhfs:
  `cmake -S reference -B build && make -C build`

`tohfs` (Rust only) does the reverse, in every format unhfs reads:

    tohfs Disk Disk.image                    folder -> DiskCopy 4.2
    unhfs -C x --tjson=t.json Old.toast
    tohfs --tjson t.json x New.toast         same catalog back

See "tohfs" below.

## Images

- raw HFS volumes (.hfs, .dsk, .img)
- DiskCopy 4.2 (.image)
- partitioned images with an Apple partition map: hard disks, Apple
  CDs (.iso, .toast, .cdr), hybrid CDs
- HFS+ and HFSX (Mac OS Extended), also inside an HFS wrapper (Mac OS
  8.1 and later disks). Rust only, read only.

The volume is read in place; nothing is copied to a temporary file.
Compressed images are read too (Rust only, see "Compression").
`--convert` writes the bare volume to IMAGE.hfs (or `-O FILE`). MFS
and compressed Disk Copy 6 (NDIF) images are not supported.

HFS+ notes:

- Names are Unicode and come out as stored (decomposed, NFD).
- Hard links read as the file they point to. The private folders
  (hard link store, journal files) are left out, as NetBSD does.
- The journal is not replayed. A volume that was not unmounted may
  show old data; the same goes for an image of a running emulator,
  where files written since the last flush read as zeros.
- Files compressed by Mac OS X 10.6 and later (decmpfs) are not
  decoded.

To read a running QEMU guest's disk: `qemu-img convert -U -O raw
disk.qcow2 disk.raw`, then unhfs disk.raw.

## Names

Names are decoded the way the Finder shows them: by the script in the
name's Finder info, else by a guess (see docs/NAMES.md).
`--encoding NAME` sets the script for names without one, as a Mac with
that system language would show them.

## Output

- `-t`: one line per entry, in catalog order:
  `d|f TYPE/CRTR data-size rsrc-size YYYY-MM-DD HH:MM path`.
  Dates are the Mac's local time as stored. Control characters are
  shown as `\r`, `\t`, `\n` or `\ooo`.
- `--json[=FILE]`: extraction manifest, one record per entry.
- `--tjson[=FILE]`: the catalog tree with CNIDs, sizes, dates, script,
  the encoding used and the raw name bytes (`name_hex`).

## tohfs

    tohfs [options] DIR [OUTPUT]

Without OUTPUT the image is DIR's name plus .hfs, or the suffix of the
`-f` format.
NAME and %NAME in DIR become one file with a data and a resource
fork. The format comes from OUTPUT's extension (.hfs .dsk raw, .image
.img DiskCopy 4.2, .hda .hdv partitioned hard disk, .cdr .iso .toast
Apple CD) or `-f`; `-` writes to standard output. The volume is the
smallest that fits (at least 800K) unless `--size` or `--free` is given.

- `--tjson FILE`: a tree file from unhfs. Names (raw bytes), scripts,
  types, creators and dates come from it, so unhfs then tohfs gives the
  same catalog back; only the CNIDs and the free space differ.
- Without it, names are encoded in MacRoman, else in the first Mac OS
  script that holds them, with the script flag set. MacRoman variants
  (Turkish, Icelandic, Croatian, Romanian, Farsi) are left unflagged,
  as Mac OS has no script code for them. '∕' (U+2215) becomes '/'.
  Characters no script holds (emoji) become '_'. Names are cut to 31
  bytes (27 for the volume); names Mac OS sees as equal get "~2".
  Types and creators come from a short extension list, dates from the
  mtime or SOURCE_DATE_EPOCH.
- The folder holding System and Finder is blessed. `--boot IMAGE`
  copies boot blocks from an existing disk, for 68k and Old World
  Macs; New World Macs need only the blessed folder.
- The same input gives the same bytes.

Limits: forks over 2 GB are refused (Mac OS cannot open them).
Partitioned images have no driver partition (Apple's drivers cannot be shipped):
SheepShaver and Basilisk II mount them, Mac OS 9 on a real or QEMU IDE
disk does not. Use .cdr/.iso for QEMU, raw or .image for Mini vMac.

## Compression

Rust only; like tar, the work is done by the installed programs.

    tohfs -z Disk                  Disk.hfs.gz   (cat Disk.hfs | gzip)
    tohfs -J -f dc42 Disk          Disk.image.xz
    tohfs -a Disk Disk.image.7z    by suffix: .gz .xz .zip .7z
    unhfs Disk.image.gz            detected by content, any name

- `-z`/`--gzip`, `-J`/`--xz`, `-I PROG`/`--use-compress-program PROG`:
  as tar. tohfs runs `PROG [-N]`, unhfs runs `PROG -d`. `-z` output is
  byte for byte `gzip` reading a pipe (mtime 0), as tar's is.
- `--zip`, `--7z`: the image is one member, named after OUTPUT less the
  suffix, dated by SOURCE_DATE_EPOCH or now; the same input gives the
  same archive. Writing zip needs zip; reading uses unzip, else 7-Zip.
  7z uses 7zz, 7z, 7za or
  7zr. unhfs reads the only member, else the first with an image
  suffix, else `--member NAME`.
- `-0`..`-9`: compression level (tohfs).
- With `-z`, `-J`, `--zip` or `--7z` a missing suffix is added to
  OUTPUT, as gzip and zip do. `-` writes to standard output (not 7z).
- A missing program is reported by name; nothing is written.

Memory: unhfs keeps a decompressed image in memory and tohfs builds an
image in memory while it fits in half of the free memory (or
`UNHFS_MEMORY`, e.g. `64M`). Bigger ones go to disk: unhfs to a deleted
temporary file in TMPDIR (a tmpfs is skipped, as it is memory too),
tohfs straight into OUTPUT. The output is the same either way.

## Tests

tests/disks holds synthetic disks built by tests/mkdisks.c: one volume
as raw HFS, DiskCopy 4.2, a partitioned hard disk and an Apple CD, plus
a volume written as if on a Japanese system. They cover every Mac OS
script, flagged and not, '/' and '.' names, control characters, Icon\r,
31-byte names, %NAME clashes, fragmented files in the extents overflow
file, a 12-level path, a multi-level catalog and 1904/2040 dates.

    tests/run.sh target/release/unhfs
    tests/run.sh build/unhfs

tests/tohfs.sh checks tohfs: every test disk is extracted, rebuilt in
each format and extracted again; files and tree must match, with both
readers when given. It also checks compression for the installed
tools, and that the disk and memory paths give the same bytes:

    tests/tohfs.sh target/release/tohfs target/release/unhfs build/unhfs

tests/expected is the output of the C reference; both builds must match
it. After a deliberate change: `tests/update.sh build/unhfs build/mkdisks`
(`make -C build mkdisks` first), then review the diff.

## Layout

    src/            Rust version: lib (hfs.rs read, hfsplus.rs HFS+
                    read, hfsw.rs write, image.rs, names.rs,
                    macenc.rs), main.rs = unhfs, bin/tohfs.rs
    reference/      C version (libhfs, CMake)
    tests/          disks, generator, expected output, scripts
    tools/          gen_macenc.pl: encoding tables for both versions
    docs/           NAMES.md

## License

GPL version 2 or later (libhfs is GPL). The encoding tables are
generated from Apple's published Mac OS mapping tables.

src/hfsplus.rs is ported from NetBSD's sys/fs/hfs/libhfs.c, under the
2-clause BSD license; its notice is kept in the file.
