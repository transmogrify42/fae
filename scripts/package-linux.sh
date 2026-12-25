#!/bin/bash
# Makes packages for Debian, Ubuntu, Red Hat and Fedora from the program that
# scripts/build-release.sh has built, and repositories that keep people up to date. Run it from the
# repository, on Debian or Ubuntu with `apt-utils createrepo-c gpg rpm`,
# `cargo install --locked cargo-deb cargo-generate-rpm` and
# `cargo install --locked cargo-about --features cli`:
#
#   scripts/package-linux.sh dist KEY https://github.com/transmogrify42/fae/releases/download/v1.0.0
#
# KEY is the ID of the GPG key that signs everything, and the address is where the files in
# dist/linux are going to be. Without both, there are only packages without a signature.
set -euo pipefail
cd "$(dirname "$0")/.."
dist=$(realpath "${1:?the folder with the program}")
key=${2:-}
address=${3:-}

export CARGO_TARGET_DIR=$(mktemp -d)
trap 'rm -rf "$CARGO_TARGET_DIR"' EXIT
mkdir -p "$CARGO_TARGET_DIR/release"
cp "$dist/fae" "$CARGO_TARGET_DIR/release/fae"
rm -rf "$dist/linux"
mkdir -p "$dist/linux"

# The licenses of all that is in the program ask for this. It takes minutes, so an existing file is
# used again.
[ -f "$dist/licenses.txt" ] || cargo about generate --locked --fail \
    -m crates/fae-cli/Cargo.toml packaging/licenses.hbs -o "$dist/licenses.txt"
gzip -9nc "$dist/licenses.txt" >"$CARGO_TARGET_DIR/release/licenses.txt.gz"

# scripts/test-packages.sh needs a newer one to update to.
version=${VERSION:-$(cargo pkgid -p fae-cli | sed 's/.*[#@]//')}
cargo deb -p fae-cli --no-build --no-strip --deb-version "$version-1" --output "$dist/linux/fae_amd64.deb"
cargo generate-rpm -p crates/fae-cli --target-dir "$CARGO_TARGET_DIR" \
    --set-metadata "version = \"$version\"" --output "$dist/linux/fae.x86_64.rpm"
[ -n "$key" ] || exit 0

cd "$dist/linux"
rpmsign --define "_gpg_name $key" --addsign fae.x86_64.rpm
gpg --armor --export "$key" >fae.asc

# apt reads its lists next to the package.
apt-ftparchive packages . | sed 's|^Filename: ./|Filename: |' >Packages
gzip -9nk Packages
apt-ftparchive -o APT::FTPArchive::Release::Origin=Fae -o APT::FTPArchive::Release::Label=Fae \
    -o APT::FTPArchive::Release::Suite=stable release . >Release
gpg --local-user "$key" --clearsign --output InRelease Release

# dnf wants a folder for its lists, and releases on GitHub have none. They go with the documentation.
rm -rf "$dist/rpm"
mkdir "$dist/rpm"
createrepo_c --quiet --baseurl "$address" --outputdir "$dist/rpm" .
gpg --local-user "$key" --armor --detach-sign "$dist/rpm/repodata/repomd.xml"
# For people who may not install packages.
cp "$dist/fae" fae
sha256sum fae fae_amd64.deb fae.x86_64.rpm >SHA256SUMS
ls -l "$dist/linux"
