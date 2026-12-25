#!/bin/sh
# Builds everything into dist/. Needs a Mac with Rust from rustup, the target
# x86_64-pc-windows-gnu and mingw-w64.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH" MACOSX_DEPLOYMENT_TARGET=11.0
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
grep -q "^## $version" CHANGELOG.md || { echo "CHANGELOG.md has no entry for $version"; exit 1; }
windows=target/x86_64-pc-windows-gnu/release
mac=target/release

# Keep the folders of this computer out of the programs. The flags are separated
# by a character that cannot be part of a path.
home=${CARGO_HOME:-$HOME/.cargo}
separator=$(printf '\037')
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/home${separator}--remap-path-prefix=$home=/cargo${separator}--remap-path-prefix=$PWD=/assetscan"

cargo build --release --target x86_64-pc-windows-gnu
cargo build --release

rm -rf dist
mkdir -p dist/AssetScan-windows dist/AssetScan-mac dist/AssetScan-Console-windows dist/AssetScan-Console-mac
cp $windows/AssetScan.exe $windows/assetscan-agent.exe dist/AssetScan-windows/
cp $windows/AssetScan-Console.exe "dist/AssetScan-Console-windows/AssetScan Console.exe"
cp packaging/AssetScan.sample.ini dist/AssetScan-windows/
cp packaging/AssetScan.sample.ini dist/AssetScan-mac/
python3 packaging/licenses.py > target/licenses.txt
for folder in dist/*; do
  cp LICENSE "$folder/LICENSE.txt"
  cp target/licenses.txt "$folder/THIRD-PARTY-LICENSES.txt"
done

# bundle <folder> <name> <program> <identifier> <icon>
bundle() {
  contents="$1/$2.app/Contents"
  mkdir -p "$contents/MacOS" "$contents/Resources"
  cp "$mac/$3" "$contents/MacOS/$3"
  cp "assets/$5.icns" "$contents/Resources/icon.icns"
  cat > "$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>$2</string>
<key>CFBundleDisplayName</key><string>$2</string>
<key>CFBundleIdentifier</key><string>$4</string>
<key>CFBundleExecutable</key><string>$3</string>
<key>CFBundleIconFile</key><string>icon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>LSMinimumSystemVersion</key><string>11.0</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSNetworkVolumesUsageDescription</key><string>The inventory is kept in a shared folder.</string>
<key>NSLocalNetworkUsageDescription</key><string>Finds the shared folder and the computers of your network.</string>
</dict></plist>
PLIST
}
bundle dist/AssetScan-mac AssetScan AssetScan assetscan.agent.window assetscan
cp $mac/assetscan-agent dist/AssetScan-mac/AssetScan.app/Contents/MacOS/
bundle dist/AssetScan-Console-mac "AssetScan Console" AssetScan-Console assetscan.console console

# "-" signs without an identity. SIGN_AS may name a Developer ID certificate.
for file in dist/AssetScan-mac/AssetScan.app/Contents/MacOS/assetscan-agent dist/AssetScan-mac/AssetScan.app "dist/AssetScan-Console-mac/AssetScan Console.app"; do
  codesign --force --sign "${SIGN_AS:--}" "$file"
  codesign --verify --strict "$file"
done
if grep -rlaF -e "$HOME" -e "$home" -e "$PWD" dist; then
  echo "These files contain folders of this computer"
  exit 1
fi
for name in AssetScan-windows AssetScan-mac AssetScan-Console-windows AssetScan-Console-mac; do
  (cd dist && ditto -c -k --norsrc --keepParent $name $name-$version.zip)
done
(cd dist && shasum -a 256 *.zip > SHA256SUMS.txt)
ls -lh dist
