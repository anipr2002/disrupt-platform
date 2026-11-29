#!/bin/sh
# Writes the XCDR1 messages `fastcdr.cpp` makes with Fast-CDR 2.3.8, Fast DDS's serializer,
# into the folder given (this one by default). Needs a C++ compiler, CMake and curl; Fast-CDR
# is downloaded, checked against its hash and built in a temporary folder, which is removed.
#
#   ./fastcdr.sh [folder]
set -eu
VERSION=2.3.8
SHA256=408620ee49c76350b1c5808698fb5925b9d4bb97e7bf26eca3bb3e12bd7b7bde
HERE=$(cd "$(dirname "$0")" && pwd)
OUT=$(cd "${1:-$HERE}" && pwd)
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

curl -sfL -o "$WORK/fastcdr.tgz" \
  "https://github.com/eProsima/Fast-CDR/archive/refs/tags/v$VERSION.tar.gz"
echo "$SHA256  $WORK/fastcdr.tgz" | shasum -a 256 -c -
tar -xzf "$WORK/fastcdr.tgz" -C "$WORK"
cmake -S "$WORK/Fast-CDR-$VERSION" -B "$WORK/build" -DBUILD_SHARED_LIBS=OFF \
  -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$WORK/install" >/dev/null
cmake --build "$WORK/build" -j 2 >/dev/null
cmake --install "$WORK/build" >/dev/null
c++ -std=c++11 -I"$WORK/install/include" "$HERE/fastcdr.cpp" \
  "$WORK/install/lib/libfastcdr.a" -o "$WORK/fastcdr"
"$WORK/fastcdr" "$OUT"
