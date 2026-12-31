#!/bin/sh
# update.sh CBIN MKDISKS -- regenerates tests/disks with the generator
# and tests/expected with the C reference build. Review the diff before
# committing: the expected files are the specification.
set -eu
T=$(cd "$(dirname "$0")" && pwd)
"$2" "$T/disks"
rm -rf "$T/expected"
mkdir -p "$T/expected"
for d in "$T"/disks/*; do
	"$T/snapshot.sh" "$1" "$d" "$T/expected/$(basename "$d")"
done
"$T/cli.sh" "$1" "$T/disks" "$T/expected/cli"
