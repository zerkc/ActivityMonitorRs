#!/bin/bash
# Builds a release binary and packages it as target/release/ActivityMonitorRs.app.
#
# Runs from any directory. It deletes only its own output bundle, and it installs nothing: copy
# the bundle to /Applications yourself. The bundle is signed ad hoc, which is enough to run it on
# this Mac; it is not notarized.
#
# Requires the Xcode command line tools (vtool, plutil, codesign) and assets/icon/AppIcon.icns.
set -euo pipefail

APP_NAME="ActivityMonitorRs"
BUNDLE_ID="com.gustavog.activitymonitorrs"

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

ICON="$ROOT/assets/icon/AppIcon.icns"
if [ ! -f "$ICON" ]; then
  echo "missing $ICON: generate it with assets/icon/make_icon.swift and iconutil" >&2
  exit 1
fi

# The workspace version: the first `version = "..."` in the root Cargo.toml.
VERSION="$(sed -n 's/^version = "\([^"]*\)"$/\1/p' "$ROOT/Cargo.toml" | head -n 1)"
if [ -z "$VERSION" ]; then
  echo "cannot read the version from $ROOT/Cargo.toml" >&2
  exit 1
fi

cargo build --release -p activity-monitor

BIN="$ROOT/target/release/$APP_NAME"
APP="$ROOT/target/release/$APP_NAME.app"

# The oldest macOS the binary runs on (its deployment target, LC_BUILD_VERSION minos).
MINOS="$(vtool -show-build "$BIN" | awk '$1 == "minos" { print $2; exit }')"
if [ -z "$MINOS" ]; then
  echo "cannot read minos from $BIN" >&2
  exit 1
fi

# Only our own previous output is removed.
if [ "$APP" != "$ROOT/target/release/$APP_NAME.app" ]; then
  echo "refusing to remove $APP" >&2
  exit 1
fi
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/$APP_NAME"
cp "$ICON" "$APP/Contents/Resources/AppIcon.icns"

cat > "$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleExecutable</key>
    <string>$APP_NAME</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundleIdentifier</key>
    <string>$BUNDLE_ID</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>$APP_NAME</string>
    <key>CFBundleDisplayName</key>
    <string>$APP_NAME</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>$VERSION</string>
    <key>CFBundleVersion</key>
    <string>$VERSION</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.utilities</string>
    <key>LSMinimumSystemVersion</key>
    <string>$MINOS</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSPrincipalClass</key>
    <string>NSApplication</string>
</dict>
</plist>
EOF

plutil -lint "$APP/Contents/Info.plist"
codesign --force --sign - "$APP"
codesign --verify --strict --verbose=2 "$APP"

echo "built $APP ($APP_NAME $VERSION, minimum macOS $MINOS)"
