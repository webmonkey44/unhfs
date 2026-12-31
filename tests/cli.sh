#!/bin/sh
# cli.sh BIN DISKDIR OUTDIR -- option cases on the synthetic disks; each
# case's output (stdout+stderr, exit code, files written) goes to
# OUTDIR/NN.txt. Two builds agree when the directories are identical.
# Each case runs in a fresh work folder with its own copy of the disks
# (as d/), so defaults that write next to the image stay in there.
set -u
BIN=$1 SRC=$2 OUT=$3
D=d
mkdir -p "$OUT"
cd "$OUT" || exit 1
n=0
run() {
	n=$((n + 1)); f=$(printf "%02d.txt" $n)
	rm -rf work; mkdir work; cp -r "$SRC" work/d
	(cd work && "$BIN" "$@") > "$f" 2>&1; echo "exit $?" >> "$f"
	(cd work && find . -type f -print0 | LC_ALL=C sort -z | xargs -0 -r sha256sum) >> "$f"
	rm -rf work
}
run -t "$D/edge.hfs" --encoding roman
run -t "$D/edge.hfs" --encoding=japanese
run -t "$D/edge.hfs" --encoding cyrillic
run -t "$D/edge.hfs" --encoding 7
run -t "$D/edge.hfs" --encoding MacKorean
run -t "$D/edge.hfs" --encoding nosuch
run -t "$D/edge.hfs" --encoding
run -t "$D/edge-ja.hfs" --encoding roman
run -t "$D/edge.hfs" 'Edge/*'
run -t "$D/edge.hfs" 'Scripts/*/[A-Z]*' 'Forks'
run -t "$D/edge.hfs" '*[!a-z]' 'nomatch'
run -t "$D/edge.hfs" '*\?*'
run -v "$D/edge.hfs" Forks
run -v -C out "$D/edge.hfs" 'Edge'
run -k -v -C out "$D/edge-ja.hfs"
run --convert "$D/edge.image"
run --convert -O plain.hfs "$D/edge.cdr"
run --convert "$D/edge.hfs" -O "$D/edge.hfs"
run --json "$D/edge-ja.hfs" -C x
run --tjson "$D/edge-ja.hfs" -C x
run --json= "$D/edge.hfs"
run --tjson= "$D/edge.hfs"
run -C
run -O
run --bogus
run
run -c
run -t
run -t "$D/edge.hfs" --nonenglish --debug -o
