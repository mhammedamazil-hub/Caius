#!/bin/sh
# Runs inside FreeBSD: builds the terminal version and packs it. Needs VERSION and NAME.
set -eu
root=$(pwd)
(cd rust && cargo build --locked --release -p caius-cli -p caiusd)
mkdir -p out "$NAME" stage/usr/local/bin meta
cp rust/target/release/caius rust/target/release/caiusd rust/README.md "$NAME"/
tar czf "out/$NAME.tar.gz" "$NAME"
install -m 755 rust/target/release/caius rust/target/release/caiusd stage/usr/local/bin/
printf 'bin/caius\nbin/caiusd\n' > meta/plist
cat > meta/+MANIFEST <<EOF
name: caius
version: "$VERSION"
origin: misc/caius
comment: One assistant for chat and code that runs on your own computer
desc: One assistant for chat and code that runs on your own computer (terminal version).
maintainer: caius@users.noreply.github.com
www: https://github.com/mhammedamazil-hub/Try
prefix: /usr/local
licenselogic: or
licenses: [MIT, APACHE20]
EOF
pkg create -M meta/+MANIFEST -p meta/plist -r stage -o meta/out
mv meta/out/*.pkg "$root/out/$NAME.pkg"
rm -rf rust/target
