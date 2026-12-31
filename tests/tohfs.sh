#!/bin/sh
# tohfs.sh TOHFS UNHFS [UNHFS2] -- round trip checks for tohfs.
#
# For each test disk: unhfs extracts it with a tree file, tohfs builds
# it again in every format, and unhfs extracts that. Files and tree
# (less CNIDs, which tohfs numbers afresh) must match. UNHFS2, if
# given (the C reference), must read the same. Also checks that output
# is the same bytes every run, and a folder of 5000 files (B-tree map
# nodes). Exit status 0 only if all pass.
set -u
T=$(cd "$(dirname "$0")" && pwd)
abs() { echo "$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"; }
TOHFS=$(abs "$1")
UNHFS=$(abs "$2")
UNHFS2=${3:+$(abs "$3")}
W=$(mktemp -d "${TMPDIR:-/tmp}/tohfs-test.XXXXXX")
fail=0
bad() { echo "FAIL: $*"; fail=1; }
nocnid() { grep -v '"cnid"\|"parent_cnid"' "$1"; }

cd "$W" || exit 1
for d in edge.hfs edge-ja.hfs; do
	mkdir "$d" && cd "$d" || exit 1
	"$UNHFS" -C x --tjson=t.json "$T/disks/$d" >/dev/null 2>&1 || bad "$d: unhfs"
	nocnid t.json >t0
	for f in hfs image hda cdr; do
		"$TOHFS" --tjson t.json x out.$f >/dev/null 2>&1 || bad "$d: tohfs $f"
		"$TOHFS" --tjson t.json x again.$f >/dev/null 2>&1
		cmp -s out.$f again.$f || bad "$d $f: output differs between runs"
		for u in "$UNHFS" $UNHFS2; do
			rm -rf y; "$u" -C y --tjson=t2.json out.$f >/dev/null 2>&1
			diff -r x y >/dev/null || bad "$d $f: files differ ($u)"
			nocnid t2.json | cmp -s t0 - || bad "$d $f: tree differs ($u)"
			"$u" --check out.$f >/dev/null 2>&1 || bad "$d $f: check failed ($u)"
		done
	done
	cd "$W" || exit 1
done

# Many files: the catalog needs B-tree map nodes.
mkdir -p many/d && (cd many/d && seq 1 5000 | sed 's/$/.txt/' | xargs touch)
"$TOHFS" many many.hfs >/dev/null 2>&1 || bad "many: tohfs"
for u in "$UNHFS" $UNHFS2; do
	rm -rf y; "$u" -C y many.hfs >/dev/null 2>&1
	diff -r many y >/dev/null || bad "many: files differ ($u)"
done

if [ $fail = 0 ]; then echo "tohfs tests: all pass"; else echo "tohfs tests: FAILED"; fi
cd / && rm -rf "$W"
exit $fail
