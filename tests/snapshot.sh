#!/bin/sh
# snapshot.sh BIN IMAGE OUTDIR -- everything unhfs says about IMAGE, as
# plain files in OUTDIR: list.txt, check.txt, extract.txt, the two JSON
# files, files.txt (sha256 of every extracted file) and dirs.txt. Two
# builds agree when their snapshots are identical (diff -r). IMAGE is
# reached through a link named after it, so no paths leak in.
set -u
BIN=$1 IMG=$2 OUT=$3
case $IMG in /*) ;; *) IMG=$PWD/$IMG ;; esac
mkdir -p "$OUT"
cd "$OUT" || exit 1
NAME=$(basename "$IMG")
ln -sf "$IMG" "$NAME"
"$BIN" -t "$NAME" > list.txt 2>&1; echo "exit $?" >> list.txt
"$BIN" -c "$NAME" > check.txt 2>&1; echo "exit $?" >> check.txt
"$BIN" -C tree --json=manifest.json --tjson=tree.json "$NAME" > extract.txt 2>&1
echo "exit $?" >> extract.txt
rm -f "$NAME"
if [ -d tree ]; then
	(cd tree && find . -type f -print0 | LC_ALL=C sort -z | xargs -0 -r sha256sum) > files.txt
	(cd tree && find . -type d | LC_ALL=C sort) > dirs.txt
	rm -rf tree
fi
