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

The volume is read in place; nothing is copied to a temporary file.
`--convert` writes the bare volume to IMAGE.hfs (or `-O FILE`). MFS,
HFS+ and compressed Disk Copy 6 (NDIF) images are not supported.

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

    tohfs [options] DIR OUTPUT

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

Limits: forks over 2 GB are refused (Mac OS cannot open them). The
image is built in memory, so a volume needs that much RAM.
Partitioned images
have no driver partition (Apple's drivers cannot be shipped):
SheepShaver and Basilisk II mount them, Mac OS 9 on a real or QEMU IDE
disk does not. Use .cdr/.iso for QEMU, raw or .image for Mini vMac.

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
readers when given:

    tests/tohfs.sh target/release/tohfs target/release/unhfs build/unhfs

tests/expected is the output of the C reference; both builds must match
it. After a deliberate change: `tests/update.sh build/unhfs build/mkdisks`
(`make -C build mkdisks` first), then review the diff.

## Layout

    src/            Rust version: lib (hfs.rs read, hfsw.rs write,
                    image.rs, names.rs, macenc.rs), main.rs = unhfs,
                    bin/tohfs.rs
    reference/      C version (libhfs, CMake)
    tests/          disks, generator, expected output, scripts
    tools/          gen_macenc.pl: encoding tables for both versions
    docs/           NAMES.md

## License

GPL version 2 or later (libhfs is GPL). The encoding tables are
generated from Apple's published Mac OS mapping tables.
