# Project Roadmap

## Development Milestones

### Milestone 0: Foundation (Completed)
- [x] **PKZ Reader:** Implementation of `0xBABEB1B0` container parsing.
- [x] **Texture Support:** `BC1`/`BC3` (DXT1/DXT5) DDS decoding.
- [x] **Asset Catalog:** SQLite `asset_catalog.db` parsing.
- [x] **Static Meshes:** `0x26`/`0x139D` mesh identifier support.
- [x] **Metal Viewer:** Basic `tasm-viewer` for rendering loaded assets.

### Milestone 1: Character Assets (Active)
- [ ] **Skinning & Hierarchy:** Decouple and parse the skeleton-weighted meshes from `BaseSpiderMan.pkz`, `Common.pkz`, and `Game.exe`.
- [ ] **Export Pipeline:** Implement conversion to `spiderman.glb` (glTF binary) to ensure visibility in the viewer with proper texture mapping.

### Milestone 2: Animation & GPU Skinning
- [ ] **Animation Tracks:** Decodification of animation data (`0xC81` / `0x1391`).
- [ ] **GPU Skinning:** Implementation of skinning shaders (`shader.wgsl`) within `tasm-viewer` to handle vertex-heavy meshes.

### Milestone 3: World & Collision
- [ ] **City Blocks:** Reconstruct the Manhattan block assembly from `Manhattan.pkz`.
- [ ] **Physics Integration:** Integrate `rapier3d` for collision detection and physical queries.

### Milestone 4: Vertical Slice (MVP)
- [ ] **3rd Person Camera:** Implementation of a smooth, Spider-Man-style camera system.
**[ ] Web-Swinging:** Prototype the swinging mechanics and and physics.
- [ ] **Wwise Audio:** Basic integration of decoded Wwise events and SFX.
- [ ] **Game Loop:** A playable loop in a controlled environment (Vertical Slice).
