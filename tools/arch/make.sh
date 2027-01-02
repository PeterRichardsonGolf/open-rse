#!/bin/sh
# Makes the Arch package of a release: tools/arch/make.sh TAG ARCHIVE OUT
#   TAG: v0.1.0-pre.1; ARCHIVE: that release's open-rse-TAG-linux-x64.tar.gz; OUT: a new folder for the
#   PKGBUILD and the package. GITHUB_REPOSITORY names the repository (OWNER/NAME). Needs makepkg, and makepkg does not run as root.
set -eu
tag=$1 archive=$2 out=$3
here=$(dirname "$0")
sha=$(sha256sum "$archive" | cut -d' ' -f1)
# A package's version has no dash: v0.1.0-pre.1 is 0.1.0pre.1, which is older than 0.1.0
version=$(printf '%s' "${tag#v}" | tr -d '-')
mkdir "$out"
sed -e "s|@REPO@|$GITHUB_REPOSITORY|" -e "s/@TAG@/$tag/" -e "s/@PKGVER@/$version/" -e "s/@SHA@/$sha/" "$here/PKGBUILD" > "$out/PKGBUILD"
cp "$archive" "$out/"
cd "$out"
makepkg --nodeps --force
