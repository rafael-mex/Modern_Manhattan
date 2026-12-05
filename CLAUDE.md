# Project Context & Rules

## Core Environment
- **Game Directory (READ-ONLY):**
  `GAME_DIR="$HOME/Applications/Sikarugir/The Amazing Spiderman.app/Contents/SharedSupport/prefix/drive_c/Program Files (x86)/Copia de The-Amazing-Spider-man-SteamRIP.com/The Amazing Spider-Man"`

## Critical Rules
- **Security:** NEVER write, rename, or modify any files within `$GAME_DIR` or the `.app` bundle.
- **Asset Analysis:** `Streams2.dat` contains only audio (Wwise). Do not search for 3D meshes or geometry within it.
- **Anti-Stub Rule:** Never consider a binary extraction complete with empty results (e.g., "0 meshes" or files < 10 KB without valid geometry). Every extraction must be validated with real vertex/triangle counts and non-trivial file sizes.

## Architecture
The project is organized into a Cargo Workspace:
- `tasm-asset`: Pure parsing and extraction of game assets (PKZ, DDS, WEM, etc.).
- `tasm-tools`: Command-line tools for inspection, verification, and batch processing.
- `tasm-viewer`: Native renderer (Metal) using `wgpu` + `winit` + `glam` for visualizing assets.

## Development Workflow
Before closing any task or submitting a PR, the following checks are mandatory:
1. `cargo fmt --all --check`
2. `cargo clippy --workspace --all-targets -- -D warnings`
3. `cargo build --release`

## Development Context
- **Project:** The Amazing Spider-Man (2012) Port/Remaster.
- **Platform:** macOS (Apple Silicon) / Metal.
- **Technical Focus:** Decoupling the `GameLogic.dll` from the engine, reconstructing the rendered-deferred pipeline, and identifying the specific format of meshes/skeletons/animations.
