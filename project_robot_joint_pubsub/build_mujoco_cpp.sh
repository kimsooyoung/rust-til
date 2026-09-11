#!/bin/bash
# Build script for MuJoCo with C++ viewer support for mujoco-rs
# This builds the modified MuJoCo library required for cpp-viewer feature

set -euo pipefail

echo "🔨 Building MuJoCo with C++ viewer support for mujoco-rs"
echo "=========================================================="

# Check if mujoco-rs repo exists, if not clone it
# Note:
# - Some environments don't have SSH access to GitHub (or have broken ssh url rewrites).
# - mujoco-rs uses an SSH submodule URL for `mujoco` in `.gitmodules`.
# - To keep this script robust, we force HTTPS just for the submodule commands via `git -c ...`,
#   without requiring any global git config changes.
MUJOCO_RS_REPO_DIR="${MUJOCO_RS_REPO_DIR:-../mujoco-rs}"
MUJOCO_BUILD_DIR="${MUJOCO_BUILD_DIR:-mujoco_build}"

if [ ! -d "$MUJOCO_RS_REPO_DIR" ]; then
    echo "📦 Cloning mujoco-rs repository..."
    git clone https://github.com/davidhozic/mujoco-rs.git "$MUJOCO_RS_REPO_DIR"
else
    echo "✅ mujoco-rs repository found at $MUJOCO_RS_REPO_DIR"
fi

echo "🔄 Initializing / updating submodules (forcing HTTPS)..."
# Force the `mujoco` submodule URL to HTTPS for this command invocation.
# This avoids reliance on any existing (possibly broken) url rewrite rules in user/system git config.
git -C "$MUJOCO_RS_REPO_DIR" \
    -c submodule.mujoco.url=https://github.com/davidhozic/mujoco.git \
    submodule update --init --recursive

# Navigate to mujoco submodule
MUJOCO_DIR="$MUJOCO_RS_REPO_DIR/mujoco"
if [ ! -d "$MUJOCO_DIR" ]; then
    echo "❌ Error: mujoco submodule not found at $MUJOCO_DIR"
    exit 1
fi

echo "📂 Building MuJoCo from $MUJOCO_DIR"

# `--no-as-needed` is GNU ld only; Apple's ld rejects it.
EXTRA_LINKER_FLAGS=""
if [[ "$(uname)" == "Linux" ]]; then
    EXTRA_LINKER_FLAGS="-Wl,--no-as-needed"
fi

# Everything below runs inside the build directory; the subshell keeps the
# caller's cwd intact so anything appended to this script still works.
(
cd "$MUJOCO_DIR"
mkdir -p build
cd build

# Configure CMake for static build with MuJoCo's simulate support library.
# NOTE: the option is MUJOCO_BUILD_EXAMPLES (CMake silently ignores unknown -D,
# so the previous MUJO_BUILD_EXAMPLES typo was building examples anyway).
echo "⚙️  Configuring CMake..."
cmake \
    -DBUILD_SHARED_LIBS=OFF \
    -DMUJOCO_HARDEN=OFF \
    -DCMAKE_BUILD_TYPE=Release \
    -DMUJOCO_BUILD_EXAMPLES=OFF \
    -DCMAKE_EXE_LINKER_FLAGS="$EXTRA_LINKER_FLAGS" \
    ..

# Build the simulate support library target.
# Upstream MuJoCo's CMake uses `libmujoco_simulate` for the static library.
echo "🔨 Building libmujoco_simulate..."
cmake --build . --parallel --target libmujoco_simulate

# Find the built library artifacts.
# Note: `mujoco-rs` expects MUJOCO_STATIC_LINK_DIR to be the *lib/* directory.
LIB_DIR="$(pwd)/lib"
if [ -f "$LIB_DIR/libsimulate.a" ]; then
    echo "✅ Static library built: $LIB_DIR/libsimulate.a"
elif [ -f "$LIB_DIR/libsimulate.so" ]; then
    echo "✅ Shared library built: $LIB_DIR/libsimulate.so"
else
    echo "⚠️  Warning: Could not find simulate library (expected libsimulate.* under $LIB_DIR)"
fi

# Also build the main mujoco library if needed
echo "🔨 Building mujoco library..."
cmake --build . --parallel --target mujoco

# Check for mujoco library
if [ -f "$LIB_DIR/libmujoco.a" ]; then
    echo "✅ Static library built: $LIB_DIR/libmujoco.a"
elif [ -f "$LIB_DIR/libmujoco.so" ]; then
    echo "✅ Shared library built: $LIB_DIR/libmujoco.so"
fi

# Build GLFW (needed by mujoco-rs when `cpp-viewer` feature is enabled).
# mujoco-rs links with `-lglfw3`, so we ensure `libglfw3.*` exists under $LIB_DIR.
echo "🔨 Building glfw (libglfw3)..."
cmake --build . --parallel --target glfw

if [ -f "$LIB_DIR/libglfw3.a" ]; then
    echo "✅ Static library built: $LIB_DIR/libglfw3.a"
elif [ -f "$LIB_DIR/libglfw3.so" ]; then
    echo "✅ Shared library built: $LIB_DIR/libglfw3.so"
else
    echo "⚠️  Warning: Could not find GLFW library (expected libglfw3.* under $LIB_DIR)"
fi

echo ""
echo "✅ Build complete!"
echo ""
echo "📝 Next steps:"
echo "1. Set MUJOCO_STATIC_LINK_DIR environment variable:"
echo "   export MUJOCO_STATIC_LINK_DIR=\"$LIB_DIR\""
echo ""
echo "2. Update your Cargo.toml to use cpp-viewer feature:"
echo "   mujoco-rs = { version = \"2.2.2\", features = [\"cpp-viewer\", ...] }"
echo ""
echo "3. Remove auto-download-mujoco feature (not compatible with static linking)"
echo ""
echo "Library directory: $LIB_DIR"
)
