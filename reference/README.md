# unhfs C reference

The C version of unhfs, on the bundled libhfs (src/libhfs, from
hfsutils). Its output is the specification: tests/expected is made with
it, and the Rust version must match it byte for byte.

    cmake -S reference -B build -DCMAKE_BUILD_TYPE=Release
    make -C build unhfs          # the tool
    make -C build mkdisks        # the test-disk generator

libhfs changes, all marked "unhfs:":

- data.c: dates are kept as the Mac's wall clock (no host time zone);
- os.c: a byte window, so a volume inside a larger file (DiskCopy
  header, partition map) is read in place;
- record.c: fdScript/frScript are read into hfsdirent.script, and
  written back (used only by the generator).

docs/ holds the original design notes. They predate the switch from
calling hfsutils (hmount, hcopy, hls) to using libhfs directly.
