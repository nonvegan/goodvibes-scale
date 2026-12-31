#!/bin/bash
# Builds dist/Scale.exe and dist/Scale-Setup-<version>.exe from Linux.
# To change the icon first: edit assets/icon.svg and run python assets/make_icons.py
# Needs on PATH: cargo, cargo-zigbuild and python-zig (pip install ziglang cargo-zigbuild), makensis.
set -euo pipefail
cd "$(dirname "$0")/.."
target=x86_64-pc-windows-gnu
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
work=$PWD/target/installer
mkdir -p "$work" dist

cp assets/icon.ico "$work/scale.ico"
cp installer/scale.manifest "$work/"
sed "s/VERSION_COMMAS/${version//./,},0/; s/VERSION_TEXT/\"$version\"/" installer/scale.rc > "$work/scale.rc"
(cd "$work" && python-zig rc /:output-format coff /:target x64 /:auto-includes none /fo scale-res.o scale.rc)

SCALE_RESOURCES=$work/scale-res.o cargo zigbuild --release --target $target
cp target/$target/release/scale-app.exe dist/Scale.exe
makensis -V2 -DVERSION="$version" -DEXE="$PWD/dist/Scale.exe" -DICON="$work/scale.ico" \
  -DOUT="$PWD/dist/Scale-Setup-$version.exe" installer/scale.nsi
ls -l dist
