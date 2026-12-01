#!/usr/bin/env bash
# Adds .deb packages to a signed APT repository and regenerates its metadata.
#
#   build-aux/apt-repo/update-repo.sh <repo-dir> <package.deb>...
#
# Layout (served as-is by GitHub Pages):
#   pool/main/m/mimamori/*.deb
#   dists/stable/{Release,InRelease,Release.gpg}
#   dists/stable/main/binary-amd64/{Packages,Packages.gz}
#   mimamori-archive-keyring.gpg   (public key, binary format, for signed-by=)
#
# Signing uses the default secret key in $GNUPGHOME (CI imports it from the
# APT_SIGNING_KEY secret). Requires: apt-ftparchive (apt-utils), gpg, gzip.
set -euo pipefail

REPO=$1
shift
[[ $# -ge 1 ]] || { echo "usage: $0 <repo-dir> <package.deb>..." >&2; exit 2; }

SUITE=stable
COMPONENT=main
ARCH=amd64

mkdir -p "$REPO/pool/$COMPONENT/m/mimamori" "$REPO/dists/$SUITE/$COMPONENT/binary-$ARCH"
for deb in "$@"; do
    cp -f "$deb" "$REPO/pool/$COMPONENT/m/mimamori/"
done

cd "$REPO"
apt-ftparchive packages "pool/$COMPONENT" >"dists/$SUITE/$COMPONENT/binary-$ARCH/Packages"
gzip -9nkf "dists/$SUITE/$COMPONENT/binary-$ARCH/Packages"

apt-ftparchive \
    -o "APT::FTPArchive::Release::Origin=Mimamori" \
    -o "APT::FTPArchive::Release::Label=Mimamori" \
    -o "APT::FTPArchive::Release::Suite=$SUITE" \
    -o "APT::FTPArchive::Release::Codename=$SUITE" \
    -o "APT::FTPArchive::Release::Architectures=$ARCH" \
    -o "APT::FTPArchive::Release::Components=$COMPONENT" \
    -o "APT::FTPArchive::Release::Description=Mimamori task manager for Linux" \
    release "dists/$SUITE" >"dists/$SUITE/Release.tmp"
mv "dists/$SUITE/Release.tmp" "dists/$SUITE/Release"

rm -f "dists/$SUITE/InRelease" "dists/$SUITE/Release.gpg"
gpg --batch --yes --clearsign -o "dists/$SUITE/InRelease" "dists/$SUITE/Release"
gpg --batch --yes --armor --detach-sign -o "dists/$SUITE/Release.gpg" "dists/$SUITE/Release"
gpg --batch --yes --export -o mimamori-archive-keyring.gpg
gpg --batch --yes --armor --export -o mimamori-archive-keyring.asc

# GitHub Pages: serve files as-is (no Jekyll processing).
touch .nojekyll
echo "APT repository updated in $REPO:"
find pool -name '*.deb' -printf '  %p\n'
