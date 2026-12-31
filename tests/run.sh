#!/bin/sh
# run.sh BIN -- checks an unhfs build against tests/expected (made by
# the C reference with tests/update.sh). Prints the differences; exit
# status 0 only if there are none.
set -u
T=$(cd "$(dirname "$0")" && pwd)
BIN=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
W=$(mktemp -d "${TMPDIR:-/tmp}/unhfs-test.XXXXXX")
for d in "$T"/disks/*; do
	"$T/snapshot.sh" "$BIN" "$d" "$W/$(basename "$d")"
done
"$T/cli.sh" "$BIN" "$T/disks" "$W/cli"
if diff -r "$T/expected" "$W"; then
	echo "unhfs tests: all match"
	rc=0
else
	echo "unhfs tests: FAILED"
	rc=1
fi
rm -rf "$W"
exit $rc
