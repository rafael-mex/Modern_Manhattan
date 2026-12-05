# Diagnóstico técnico y viabilidad de port/remaster nativo
## *The Amazing Spider-Man* (2012, Beenox) — instalación local bajo Sikarugir

**Fecha:** 2026-12-03  
**Ámbito:** auditoría de solo lectura de una instalación legalmente adquirida, dentro de un wrapper Sikarugir.  
**Objetivo:** inventariar el contenido, identificar binarios/middleware, analizar los contenedores y formatos principales, y evaluar la viabilidad de un port/remaster nativo en Rust + Metal para macOS Apple Silicon.  
**Restricciones respetadas:** no se ha modificado, renombrado, parcheado ni borrado nada dentro del `.app` ni del prefix de Wine. No se ha intentado eludir DRM. Los artefactos auxiliares se han creado únicamente en el directorio de trabajo.

---

## 0. Resumen ejecutivo

La instalación es un build **Windows PE32 x86** del motor propietario **Goliath** de Beenox, renderizado con **Direct3D 9 / Shader Model 3.0**, audio **Audiokinetic Wwise** y vídeo **CRI USM/Sofdec**. Se ejecuta mediante un wrapper Sikarugir/Wine configurado con **DXMT** (traducción D3D9→Metal), no con DXVK.

Los assets **sí son accesibles**. El contenedor `.pkz` se ha reversado y validado: cabecera de 28 bytes, tabla de offsets acumulados, tabla secundaria y páginas de 32 KB comprimidas con zlib/deflate crudo. Se ha implementado un lector funcional y se han extraído muestras de texto, recursos y texturas **DDS BC1/BC3 (DXT1/DXT5)**.

El port nativo completo **no es una recompilación**: no hay código fuente, el binario es x86 de 32 bits y el juego depende de un motor, middleware y contenido propietarios. Un **vertical slice** (un bloque de Manhattan, Spider-Man, balanceo, un combate y HUD mínimo) es técnicamente viable con un equipo pequeño. Un **remaster completo** es un proyecto de reescritura de motor y gameplay, de muchos meses-persona y con licencias de por medio.

| Área | Estado de la auditoría | Dificultad para el port |
|---|---|---|
| Inventario y estructura | Completo | — |
| Binarios y middleware | Completo | — |
| Contenedor `.pkz` | Reversado y validado | Media |
| Texturas DDS | Formato y muestras confirmados | Baja-media |
| Audio Wwise | Identificado; decodificación pendiente | Media |
| Vídeo CRI USM | Identificado; demux/transcodificación pendiente | Media |
| Mallas, esqueletos y animación | **No decodificado** | Alta |
| Renderer deferred + shaders | Diseño posible; 37.244 CTAB | Alta |
| Gameplay y física | Clases identificadas; reimplementación | Muy alta |
| Vertical slice | Viable | Media-alta |
| Remaster completo | Viable con equipo y licencias | Muy alta |

**Conclusión corta:** los datos son la parte fácil; el código es la parte difícil. La prioridad técnica inmediata no es el renderer, sino **decodificar mallas/esqueletos/animación** y **mapear la API `GLAPI*`** que separa `Game.exe` de `GameLogic.dll`.

---

## 1. Entorno y metodología

- **Sistema:** macOS 27.2.1 (build 26B131), arm64.
- **Wrapper:** `~/Applications/Sikarugir/The Amazing Spiderman.app` (~9,3 GB).
- **Prefix de Wine:** `Contents/SharedSupport/prefix`.
- **Raíz del juego:**
  `.../drive_c/Program Files (x86)/Copia de The-Amazing-Spider-man-SteamRIP.com/The Amazing Spider-Man`
- **Configuración del wrapper (Info.plist):** `DXMT=1`, `DXVK=0`, `MOLTENVKCX=1`, `WINEMSYNC=1`, `WINEESYNC=1`.
- **Bundle ID:** `com.sikarugir.TheAmazingSpiderman87863313`.
- **Método:** inventario con `find`/`du`/estadísticas de extensión; análisis PE con `objdump` y `strings`; lectura de cabeceras y payloads con Python; pruebas de compresión con `zlib`, LZO, LZ4 y Zstandard; validación cruzada con documentación comunitaria del formato PKZ; extracción de muestras a `./extracted` y `./extracted_cli`.

No se ha ejecutado el juego para esta auditoría; el análisis es estático y de solo lectura.

---

## 2. Fase 1 — Localización e inventario

### 2.1. Ruta y estructura

La única instalación encontrada es la del wrapper. No hay una ruta `steamapps/common` separada. La raíz del juego contiene:

| Directorio / grupo | Peso aproximado |
|---|---:|
| `Data` | 7,27 GB |
| `Video` | 414,30 MB |
| `redist` | 333,91 MB |
| Raíz del juego | ~24 MB |

### 2.2. Inventario global

- **753 archivos**
- **8.621.067.469 bytes** ≈ **8,03 GiB** / **8,62 GB** decimales.

Distribución por extensión (según el inventario local):

| Extensión | Archivos | Peso aprox. |
|---|---:|---:|
| `.pkz` | 438 | 5,25 GiB |
| `.dat` | 53 | 1,98 GiB |
| `.usm` | 21 | 442,49 MiB |
| `.exe` | 5 | 243,88 MiB |
| `.cab` | 154 | 96,08 MiB |
| `.dll` | 12 | 16,45 MiB |
| `.idx` | 1 | 7,57 MiB |
| `.asi` | 1 | 141 KiB |
| `.bnx` | 9 | 40,33 KiB |
| `.jpg` | 47 | 133,30 KiB |

Los `.pkz` son el grueso del contenido. Los `.dat` incluyen el audio intercalado de cutscenes (`Streams2.dat`) y la caché de shaders. Los `.usm` son las cinemáticas. Los `.cab` y `.exe` de `redist` son instaladores/redistribuibles, no contenido del juego.

### 2.3. Archivos más pesados

| Archivo | Bytes | Comentario |
|---|---:|---|
| `Data/Streams2.dat` | 1.911.096.104 | Audio Wwise intercalado de cutscenes |
| `Data/Manhattan.pkz` | 220.954.624 | Mundo/ciudad |
| `Data/ExtraScreen.pkz` | 190.480.384 | Pantallas/recursos extra |
| `Data/01_Tower_030_BiodomeRoom.pkz` | 165.969.920 | Nivel/interior |
| `Data/Common.pkz` | 104.431.616 | Recursos comunes, textos y UI |
| `Data/BaseEnemies.pkz` | 80.347.136 | Enemigos base |

### 2.4. Contenedores `.pkz`: visión global

Se localizaron **438 archivos `.pkz`**:

- **388** usan el formato estándar con magic `0xBABEB1B0`.
- **50** son fragmentos pequeños (1 KB–54 KB) con magic `0x00000001`, concentrados en `Data` y relacionados con overrides/eventos (p. ej. `Manhattan_NoEvent.pkz`, `03_Manhattan_010_Destroyer01.pkz`, `XTremeReporter_RaceIntro09.pkz`). No son archivos masivos; parecen recursos serializados/overrides, no contenedores completos.

Agregado de los 388 estándar:

| Métrica | Valor |
|---|---:|
| Tamaño en disco | 5.640.454.144 bytes |
| Entradas declaradas | 171.739 |
| Páginas de 32 KB | 171.739 |
| Total comprimido declarado | 5.621.362.491 bytes |
| Total lógico declarado | **9.608.841.496 bytes** |
| Layout `data_offset + páginas*0x8000 == tamaño` | Correcto en los 388 |

Los 50 fragmentos con magic `0x1` se documentan como **formato secundario** y quedan fuera del lector principal. Su contenido parece un recurso serializado con cabecera propia y datos de override; no son necesarios para el vertical slice inicial.

---

## 3. Fase 2 — Binarios, motor y middleware

### 3.1. `Game.exe`

- **Tipo:** PE32 GUI Intel 80386 (32 bits).
- **Tamaño:** 6.895.912 bytes.
- **Timestamp:** 15 de agosto de 2012, 14:09:24.
- **ImageBase:** `0x400000`.
- **Nombre interno/PDB:** `EngineSteamFinalWw.exe_mingled`, `y:\Goliath\Engine\Build\Win\Steam CEG ww\EngineSteamFinalWw.pdb`.

Importaciones relevantes:

| DLL | Funciones clave |
|---|---|
| `d3d9.dll` | `Direct3DCreate9`, `D3DPERF_SetMarker` |
| `d3dx9_43.dll` | `D3DXCompileShader`, `D3DXCreateCubeTextureFromFileInMemoryEx`, `D3DXCreateVolumeTextureFromFileInMemoryEx`, `D3DXSaveTextureToFileA`, `D3DXGetImageInfoFromFileInMemory`, `D3DXMatrix*`, `D3DXVec*` |
| `DINPUT8.dll` | `DirectInput8Create` |
| `steam_api.dll` | `SteamAPI_Init`, `SteamAPI_RunCallbacks`, `SteamUser`, `SteamFriends`, `SteamApps`, `SteamRemoteStorage`, etc. |
| `WINMM.dll` | `timeBeginPeriod`, `timeGetDevCaps`, `timeEndPeriod` |
| `WS2_32.dll` | Red |
| `KERNEL32/USER32/GDI32/ADVAPI32/SHELL32/ole32/OLEAUT32/IPHLPAPI` | Soporte Windows |

**Hallazgo clave:** `Game.exe` importa `D3DXCompileShader` y contiene plantillas HLSL embebidas. No es solo una caché de shaders precompilados: el juego genera/compila shaders en runtime. Se han encontrado **190 rutas únicas de `.hlsl`** y cadenas como:

- `Vertex Shader (ShaderLib2 version %d)`
- `struct VS_INPUT`, `struct VS_OUTPUT`, `struct PS_OUTPUT`
- `cbuffer ViewProjCB : register(b%i)`
- `cbuffer WorldCB`, `LightingCB`, `MaterialCB`, `SkinningCB`, `FogCB`
- `const float4 kf4Bones[%d] : register(c%d);`
- `const bool kbShadowEnable%d : register(b%d);`
- `vs_3_0`, `ps_3_0`
- Rutas como `y:\Goliath\Engine\Graphics\win\Shaders\PostFXHeatBlur5x5_Pass1.hlsl`, `CityBaseShader_LPP.hlsl`, `DeferredLighting_DirLight_1.hlsl`, `DeferredShadowmapDir_Fetch4.hlsl`, `PostFXSSAO.hlsl`, `PostFXFXAA.hlsl`.

Esto confirma un renderer **deferred** con:

- G-buffer y pases de iluminación diferida.
- Luces direccionales, puntuales, spot y de área.
- Shadow maps, cascadas (`kbShadowCSM0..3`), filtros y fetch 4.
- SSAO, FXAA, DOF, motion blur, postFX.
- Skinning con huesos en constant buffers.
- Shaders de ciudad (`CityBaseShader_*`), LPP/ZNPP, decals y máscaras.

### 3.2. `Data/GameLogic.dll`

- **Tipo:** PE32, 5.173.248 bytes.
- **Importaciones visibles:** solo `KERNEL32.dll` (hilos, TLS, memoria, proceso).
- **No importa D3D9/D3DX**: la lógica habla con el motor a través de una API interna (`GLAPI*`), probablemente resuelta con `GetProcAddress`/`GLGetLogicFn`.

Clases y símbolos de gameplay encontrados (muestra representativa):

- `SpiderMan`, `BaseSpiderManControl`
- `SwingControlZone`, `WebRushControlZone`, `CameraWebSwing`, `CameraWebRush*`
- `CameraCrawl`, `CameraWallCrawlSpline`, `CameraWallRun`, `CameraWallIdle`, `CameraPerch`, `CameraGround`, `CameraJump`, `CameraFall`
- `CutscenePlayer`, `CutsceneTestControl`, `MoviePlayer`
- `BulletManager`, `CollisionTester`, `FXPhysicObjectSpawner`
- `PlayerManager`, `SpiderTracker`
- `HUDWebTech` y una familia extensa de clases `HUD*` (combate, collectibles, cellphone, gallery, bestiary, DLC, etc.)

La superficie de gameplay es enorme: cámaras, traversal, combate, cutscenes, HUD, coleccionables, DLC y desafíos. Esto es lo que hace que un remaster completo sea muy costoso.

### 3.3. API motor ↔ lógica

Símbolos de frontera:

- `GLAPI3dObj`, `GLAPIAnimation`, `GLAPICutscene`, `GLAPIGraphics`, `GLAPILight`, `GLAPILogic`, `GLAPINavMesh`, `GLAPIResource`
- `GLGetLogicFn`, `GLInitAPIFn`
- `GLLogicInstance`, `GLLogicThread`, `GLParam`

Esto sugiere una arquitectura de dos capas: el motor expone servicios gráficos/lógicos y `GameLogic.dll` implementa el juego. Para un port nativo, esa frontera es útil para saber **qué debe ofrecer el nuevo motor** (recursos, animación, cámara, física, navmesh, cutscenes) y **qué lógica hay que reimplementar**.

### 3.4. Render

- **API:** Direct3D 9 + D3DX9 43.
- **Shader Model:** 3.0 (`vs_3_0`, `ps_3_0`).
- **Caché:** `Data/Shaders/3.0/Shaders.idx` (7.936.520 bytes) + `Shaders0.dat` … `Shaders51.dat` (52 archivos, 215,68 MB, **37.244 bloques `CTAB`**).
- **Shaders en runtime:** `D3DXCompileShader` + plantillas HLSL embebidas + `GRShaderCompilerMgr`/`GRShaderCompilerWorker`/`GRShaderCache`.
- **Formatos de textura observados:** DDS con `DXT1` (BC1) y `DXT5` (BC3), con mipmaps.
- **Presets:** `GraphicsPreset.xml` define `Very Low`, `Low`, `Medium`, `High`, `Amazing`, con vsync, anisotropía, DOF, AA, FX, lightning, shadows, city life density, draw distance y motion blur.

### 3.5. Audio

- **Middleware:** Audiokinetic Wwise. Se han encontrado `AKRESULT`, `SoundEngine`, `ADAudioBankMgr`, `ADAudioMgr`, `ADWwiseFileReaderStreamingThread`, `GEWwiseLoadSingleMedia`, `ADStreamingSamplesParsingThread`.
- **No se detectaron** FMOD, XAudio2, OpenAL ni Bink.
- **`Data/Streams2.dat`:** 1.911.096.104 bytes; cabecera con 4.600 entradas; bloques `RIFF/WAVE` alineados a 0x8000; `fmt` con tag `0xFFFF` (Wwise), 1 canal, 44.100 Hz, block align 0; etiquetas `LIST/adtl/labl` con nombres como `VO_80075_ALISTAIRSMYTHE_CUTSE_We_dont_have_the_time`.
- En los primeros 64 MB se han contado **1.137 bloques RIFF/WAVE** y **192 etiquetas `VO_*` únicas**.

El códec exacto del WEM debe confirmarse con Wwise SDK o vgmstream. El tag `0xFFFF` es propio de Wwise y no es un formato que AVFoundation pueda abrir directamente.

### 3.6. Vídeo

- **Formato:** CRI USM (Sofdec), no Bink.
- **Archivos:** 21 `.usm`, 442,49 MiB.
- **Cabecera observada:** `CRID`, `@UTF`, `@SFV`, `@SFA`; cadenas `CRIUSF_DIR_STREAM`, `filename`, `filesize`, `datasize`, `stmid`, `chno`, `minchk`, `minbuf`, `avbps`, y nombres como `IntroTower.usm`, `IntroTower.avi`, `IntroTower_SFX.wav`, `IntroTower_[EN].wav`.
- **Códecs candidatos vistos en cadenas:** `AVC` (H.264), `HCA`, `ADX`, `AC3`. Hay que confirmarlo con demuxer/ffmpeg/vgmstream.

### 3.7. Steam, DRM y proxies

- `steam_appid.txt`: **212580**.
- `steam_interfaces.txt`: `SteamClient012`, `SteamUser016`, `SteamFriends011`, `SteamUtils005`, `SteamApps005`, `SteamRemoteStorage006`, `SteamScreenshots001`, `SteamHTTP001`, etc.
- `steam_api.dll` (2.347.008 bytes) es un proxy/emulador; `steam_api_o.dll` sería el original.
- `dinput8.dll` (2.158.592 bytes) es un loader/proxy.
- `plugins/LumaCEG_Plugin_x86.asi` (144.384 bytes) es un plugin CEG/DRM.

**Nota legal/técnica:** el port nativo no debe reutilizar estos proxies ni intentar eludir CEG. La ruta limpia es Steamworks SDK en macOS (si se licencia) o una reimplementación de la capa de logros/guardado, sin distribuir binarios modificados.

### 3.8. Física, animación y UI

- **No se detectaron** Havok, PhysX, Bullet, ODE, Scaleform, Bink ni Lua.
- La física parece propia: `CollisionTester`, `FXPhysicObjectSpawner`, `BulletManager`, `GROctree`, `GRClipTreeBroadPhase`, `GRClipTreeBC`.
- La animación parece propia: `GLAPIAnimation`, `SkinningCB`, `kf4Bones`, `GRSkeleton`/`GRAnimation` (a confirmar en Ghidra).
- La UI es propia: familias `HUD*`, textos `.bnx` y recursos UTF-16 en `Common.pkz`.

---

## 4. Fase 3 — Contenedores y formatos principales

### 4.1. `.pkz`: formato reversado y validado

El formato estándar (magic `0xBABEB1B0`) es un archivo paginado:

#### Cabecera (28 bytes, little-endian)

| Offset | Tamaño | Campo | Interpretación |
|---:|---:|---|---|
| `0x00` | 4 | `magic` | `0xBABEB1B0` |
| `0x04` | 4 | `page_size` | `0x8000` (32 KB) |
| `0x08` | 4 | `data_offset` | Inicio de las páginas (`0x8000`, `0x10000` o `0x20000`) |
| `0x0C` | 4 | `max_uncompressed` | Tamaño máximo de una entrada (p. ej. `0x40000`) |
| `0x10` | 4 | `file_count` | Número de entradas/páginas |
| `0x14` | 4 | `total_compressed` | Payload comprimido declarado |
| `0x18` | 4 | `total_uncompressed` | Flujo lógico total |

#### Tablas

Inmediatamente después de la cabecera:

1. **Tabla acumulada** de `file_count` uint32:
   - `cum[0]` = tamaño de la entrada 0.
   - `cum[i]` = offset acumulado de la entrada `i`.
   - `cum[file_count-1] == total_uncompressed`.
   - Tamaño de la entrada `i`: `cum[i] - (i ? cum[i-1] : 0)`.
2. **Tabla secundaria** de `file_count` uint32, no decreciente:
   - Valores pequeños (`0..N`), probablemente índice de grupo/cluster o de streaming.
   - No es necesaria para extraer; se conserva para análisis.

Después, relleno hasta `data_offset`.

#### Páginas comprimidas

- Número de páginas: `(tamaño_archivo - data_offset) / page_size`.
- Cada página ocupa exactamente `0x8000` bytes.
- En las páginas validadas, todas empiezan por **`78 01`** (cabecera zlib), seguidas de **deflate crudo**.
- **No llevan Adler32 final** (o no se usa): `zlib.decompress(página)` falla con “incomplete or truncated stream”; hay que usar `zlib.decompressobj(-15)` sobre `página[2:]`.
- La concatenación de las páginas descomprimidas es el flujo lógico del archivo.
- Cada entrada es una rebanada de ese flujo según la tabla acumulada.
- La última página puede llevar relleno; se debe truncar el flujo a `total_uncompressed`.

#### Pseudocódigo de extracción

```text
header = read(28)
assert header.magic == 0xBABEB1B0
cum = read_u32[header.file_count]
groups = read_u32[header.file_count]
pages = (file_size - header.data_offset) / header.page_size

stream = bytearray()
for i in 0..pages-1:
    page = read_at(header.data_offset + i*header.page_size, header.page_size)
    if page starts with valid zlib header:
        out = raw_inflate(page[2:])     # wbits = -15
    else:
        out = zlib_inflate(page)        # fallback
    stream += out
    if len(stream) >= header.total_uncompressed: break

stream = stream[:header.total_uncompressed]
file_i = stream[ (i ? cum[i-1] : 0) : cum[i] ]
```

#### Validación local

- **388** contenedores estándar con layout `data_offset + páginas*0x8000 == tamaño`.
- **171.739** páginas declaradas.
- **9.608.841.496 bytes** lógicos declarados.
- Descompresión validada en `Common.pkz`, `Manhattan.pkz` y `01_Tower_030_BiodomeRoom.pkz`: **0 fallos de página**.
- La suma de páginas puede exceder el total lógico en unos pocos KB por el relleno de la última página; el lector trunca a `total_uncompressed`.
- Se ha implementado un CLI de referencia: `pkz_extract.py` (`info`, `list`, `verify`, `extract`).

#### Cabeceras de ejemplo

| Archivo | Tamaño | Entradas | `data_offset` | `max_uncompressed` | Lógico | Ratio |
|---|---:|---:|---:|---:|---:|---:|
| `Manhattan.pkz` | 220.954.624 | 6.739 | `0x20000` | 262.144 | 647.260.524 | 2,93× |
| `ExtraScreen.pkz` | 190.480.384 | 5.811 | `0x10000` | 262.144 | 307.877.000 | 1,62× |
| `01_Tower_030_BiodomeRoom.pkz` | 165.969.920 | 5.063 | `0x10000` | 262.144 | 237.658.960 | 1,43× |
| `Common.pkz` | 104.431.616 | 3.185 | `0x10000` | 259.792 | 243.841.596 | 2,34× |
| `BaseEnemies.pkz` | 80.347.136 | 2.451 | `0x8000` | 262.144 | 117.540.716 | 1,46× |

#### Contenido observado

- La entrada 0 de cada archivo es un **recurso de cabecera** con texto de build:
  - `Common.pkz`: `buildman - Mon Jul 23 17:05:26 2012`, `GS version 6.66.5646`, `Common_PC`.
  - `Manhattan.pkz`: `buildman - Tue Jul 17 12:20:21 2012`.
  - `Tower`: `buildman - Tue Jul 17 12:25:41 2012`.
- En `Common.pkz`, las entradas 1–7 y 9 contienen **texto UTF-16LE** (diálogos/localización). Ejemplo: “Save data is corrupt. To Save data, please delete the corrupt…”.
- En `Manhattan.pkz` y `Tower` aparecen recursos con nombres embebidos como:
  - `CivilHair_D[Hi]`
  - `SBox_SideWalkBorderA_S[Hi]`
  - `SBox_RooftopVentC_S[Hi]`
  - `Com_DirtGenericH_MK[Hi]`
  - `Tower_Biodom_Mask_B_MK[Hi]`
  - `Cryo_Container_EM[Hi]`
- La tabla del PKZ **no contiene nombres**; los nombres observados están embebidos en la cabecera de cada recurso. Esto permite catalogar assets escaneando las primeras decenas/cientos de bytes de cada entrada.

### 4.2. Texturas DDS (BC1/BC3)

Se han extraído y validado dos muestras:

| Muestra | Entrada | Tamaño recurso | Offset DDS | Dimensiones | Formato | Mips |
|---|---:|---:|---:|---|---:|
| `CivilHair_D[Hi]` | Tower #365 | 52.064 | 131 | 128×512 | `DXT5` (BC3) | 6 |
| `SBox_SideWalkBorderA_S[Hi]` | Manhattan #5927 | 37.460 | 5 | 64×64 | `DXT1` (BC1) | 5 |

Cada recurso tiene una cabecera propietaria (nombre, hashes/offsets y metadatos) y después el payload DDS. El offset del magic `DDS ` es variable (5, 131, 493, 1.765…), por lo que un extractor debe **buscar `DDS `** en los primeros KB, no asumir offset 0.

Implicación para el port:

- Apple Silicon/Metal: comprobar `supportsBCTextureCompression`. Si el dispositivo soporta BC1/BC3, se pueden subir directamente; si no, transcodificar a ASTC/BC7 o descomprimir a RGBA8.
- Los mipmaps ya vienen en el DDS; respetarlos.
- Hay que reconstruir el material (mapas difuso/normal/especular/etc.) a partir de los nombres y de los parámetros del recurso; el DDS por sí solo no describe el material.

### 4.3. `Streams2.dat` y Wwise

- Archivo de **1,91 GB**, el más grande de la instalación.
- Cabecera con **4.600 entradas**; a partir de `0x158000` aparecen bloques `RIFF/WAVE` alineados a `0x8000`.
- `fmt ` con tag `0xFFFF` (Wwise), 1 canal, 44.100 Hz, block align 0, bits 0, datos extra de códec.
- `LIST/adtl/labl` con etiquetas de voz (`VO_...`) y nombres de cutscene.
- Se han visto 1.137 bloques RIFF/WAVE y 192 etiquetas `VO_*` únicas en los primeros 64 MB.

Para el port:

- **Opción A (fiel):** Wwise SDK para macOS, reconstruyendo bancos/eventos. Requiere licencia y workload de integración.
- **Opción B (pragmática):** decodificar WEM a PCM/OGG con vgmstream o Wwise SDK offline, y reproducir con `cpal`/`symphonia`/`kira`. Se pierde la mezcla dinámica de Wwise, pero sirve para un vertical slice.
- **Opción C (slice):** extraer solo los WEM necesarios (ambiente, una VO, SFX de combate) y cocinarlos a OGG/Opus.

### 4.4. Shaders DX9

- `Shaders.idx`: 7.936.520 bytes; primeras palabras `0x4C`, `0x917C`, offsets cerca de `0x3FFFFF` (compatible con bloques de 4 MB). No se ha decodificado por completo.
- `Shaders0.dat` … `Shaders51.dat`: 52 archivos, 215,68 MB, **37.244 `CTAB`**.
- El primer `CTAB` aparece en `0x20`; alrededor hay constantes y bytecode DX9.
- `Game.exe` contiene plantillas HLSL y usa `D3DXCompileShader`, así que la caché no es la única fuente: hay generación/compilación en runtime.

Para el port:

- **No** se puede reutilizar DX9 bytecode directamente en Metal.
- Hay que traducir HLSL/DXBC a MSL/WGSL, o reimplementar los shaders desde las plantillas embebidas.
- La cantidad de permutaciones (37.244 CTAB) y la iluminación deferred hacen que este sea uno de los mayores costes.

### 4.5. Vídeo CRI USM

- 21 archivos, 442,49 MiB.
- Contenedor `CRID` con `@UTF`, `@SFV` (vídeo) y `@SFA` (audio).
- Cadenas `CRIUSF_DIR_STREAM`, `IntroTower.usm`, `.avi`, `_SFX.wav`, `_[EN].wav`.
- Códecs candidatos: AVC/H.264, HCA, ADX, AC3 (confirmar con demuxer).

Para el port:

- Demux con vgmstream/FFmpeg/CRI SDK.
- Transcodificar a HEVC/AV1 + AAC/Opus para reproducir con AVFoundation/VideoToolbox.
- Mantener sincronía de audio/vídeo y subtítulos/localización.

### 4.6. Textos y localización

- 9 archivos `.bnx` con texto UTF-16LE “Beenox PC-specific strings file”.
- `Common.pkz` contiene recursos de texto UTF-16LE.
- La UI y los diálogos están repartidos entre `.bnx`, `.pkz` y vídeo.
- Para el port: pipeline de localización (UTF-16 → UTF-8), fuentes, layout y fallback.

### 4.7. Formatos pendientes

Todavía **no** se han decodificado:

- Mallas, vértices, índices, materiales y esqueletos.
- Animaciones y eventos.
- Colisión/navmesh.
- Sistemas de partículas.
- Gráficos de material/shader por recurso.
- Formato exacto de los 50 `.pkz` con magic `0x1`.
- Estructura completa de `Shaders.idx` y de los recursos de shader.

La prioridad para el vertical slice es **mallas/esqueletos/animación**. Sin eso no se puede renderizar a Spider-Man ni validar el traversal.

---

## 5. Fase 4 — Viabilidad de un port/remaster en Rust + Metal

### 5.1. Veredicto

| Escenario | Viabilidad | Comentario |
|---|---|---|
| **Jugar en macOS hoy** | Alta | El wrapper ya usa DXMT; el juego funciona por traducción, no es nativo. |
| **Extraer y catalogar assets** | Alta | PKZ y DDS resueltos; Wwise/CRI necesitan herramientas. |
| **Viewer de assets en Rust/Metal** | Alta | Primer entregable realista. |
| **Vertical slice jugable** | Media-alta | Requiere decodificar mallas/animación y reimplementar traversal/combate básico. |
| **Remaster completo nativo** | Baja a corto plazo; media con equipo | Reescritura de motor, gameplay, renderer, audio, UI, cutscenes y QA. |
| **Recompilar el binario** | No | Es PE32 x86, sin fuente, con CEG/Steam y middleware propietario. |

**Dificultad global estimada: 8,5/10.** Los assets son la parte fácil; el renderer deferred con 37.244 permutaciones de shader y el gameplay con cientos de clases son la parte difícil.

### 5.2. Arquitectura recomendada

```text
┌──────────────────────────────────────────────────────────────┐
│                        tasm-tools (CLI)                      │
│  pkz.rs   dds.rs   wem.rs   usm.rs   cook.rs   inspect.rs    │
└──────────────────────────────┬───────────────────────────────┘
                               │ assets cocinados (rkyv/bincode)
┌──────────────────────────────▼───────────────────────────────┐
│                        tasm-runtime                          │
│  winit (ventana/input)   wgpu/Metal (render)   hecs (ECS)    │
│  rapier3d/parry3d (colisión)   cpal/symphonia (audio)        │
│  AVFoundation/VideoToolbox (vídeo)   glyphon/cosmic-text (UI)│
└──────────────────────────────────────────────────────────────┘
```

Separación recomendada:

1. **`tasm-asset`**: parsers de PKZ, DDS, WEM, USM y formatos propios; sin dependencias gráficas.
2. **`tasm-cook`**: convierte assets extraídos a un formato intermedio (texturas GPU, mallas, animaciones, audio, vídeo).
3. **`tasm-render`**: renderer deferred en `wgpu`/Metal.
4. **`tasm-game`**: ECS, player, cámara, traversal, combate, HUD.
5. **`tasm-tools`**: CLI de inspección/extracción/validación.

### 5.3. Stack Rust recomendado

| Necesidad | Crates / tecnología | Notas |
|---|---|---|
| Ventana/input | `winit`, `gilrs` | Teclado/ratón/mando; mapear DirectInput a eventos. |
| Render | `wgpu` (backend Metal) o `metal` | `wgpu` acelera el prototipo; `metal` da control total. |
| Shaders | `naga`, `spirv-cross`, `dxc`, `fxc` bajo Wine | Traducir DXBC/HLSL a MSL/WGSL; híbrido por fases. |
| Matemáticas | `glam` | Matrices/vectores; cuidado con convenciones D3D9. |
| ECS | `hecs` o `bevy_ecs` | `hecs` es ligero y suficiente para un slice. |
| Física/colisión | `rapier3d`, `parry3d` | Capsules, raycasts, character controller; el web-swing se hace a medida. |
| Animación | propia + `glam`; `ozz-animation` como referencia | Skinning en compute shader; eventos de animación. |
| Texturas | `image`, `ddsfile`, `intel_tex_2`/`texpresso` | BC1/BC3; comprobar BC en Metal; si no, ASTC/RGBA8. |
| Audio | `cpal`, `symphonia`, `kira` | WEM→PCM/OGG offline; Wwise SDK si hay licencia. |
| Vídeo | `ffmpeg-next`/`video-rs` o `objc2` + AVFoundation | Transcodificar USM a HEVC/AV1. |
| Serialización | `serde`, `bincode`, `rkyv` | Cache de assets cocinados. |
| CLI | `clap`, `anyhow`, `thiserror`, `tracing`, `indicatif` | Herramientas de extracción/validación. |
| Compresión | `flate2`, `zstd`, `lz4_flex` | PKZ usa deflate crudo; `flate2::Decompress::new(false)`. |
| Memoria | `memmap2`, `bytemuck` | Mapear PKZ grandes; vistas zero-copy. |
| Hash | `tiger` (Tiger192), `md-5`, `sha1` | Si se confirma el uso de Tiger192 en recursos. |

### 5.4. Estrategia de shaders

Hay tres caminos, y conviene combinarlos por fases:

**A. Puente DXMT/DXVK/MoltenVK (prototipo rápido).**  
Mantener el renderer D3D9 original bajo traducción para validar assets, cámara, traversal y combate. No es un port nativo, pero reduce el riesgo de gameplay.

**B. Traducción DXBC → SPIR-V → MSL (vertical slice).**  
Compilar los shaders DX9 a DXBC con `fxc`/D3DX, traducir con DXVK/spirv-cross a SPIR-V y luego a MSL, o usar `naga` para WGSL. Es la vía más rápida para reutilizar los shaders existentes, pero D3D9 tiene semántica especial (constantes, samplers, alpha test, half-pixel).

**C. Reimplementación desde las plantillas HLSL (remaster).**  
`Game.exe` contiene plantillas y nombres de shaders. Se pueden reconstruir los materiales y escribir WGSL/MSL limpios. Es más trabajo, pero da un renderer mantenible y aprovecha Metal.

Recomendación: **A para validar el juego, B para el vertical slice, C para el remaster**.

### 5.5. Diferencias D3D9 → Metal a tener en cuenta

- **Espacio de clip:** D3D9 usa Z en `[0, w]`; Metal/wgpu usan `[0, 1]`. Ajustar la proyección.
- **Y flip:** D3D9 y Metal difieren en la orientación de la pantalla/texturas; corregir en la matriz de vista o en el viewport.
- **Half-pixel offset:** D3D9 lo aplica en algunos casos; Metal no. Puede desplazar postFX y UI.
- **Alpha test:** D3D9 lo hace en unidad de textura/fixed function; en Metal hay que emularlo en el shader (discard).
- **Render targets y MRT:** el G-buffer deferred necesita múltiples targets; Metal lo soporta, pero hay que mapear formatos y resoluciones.
- **Stencil:** usado en shadow maps (`DeferredShadowmapDir_Stencil`); configurar `MTLStencilDescriptor`.
- **MSAA:** D3D9 y Metal difieren en resolve; planificar.
- **Point sprites:** D3D9 los soporta de forma nativa; Metal no; usar geometry shader emulado o quads.
- **Texture formats:** comprobar BC1/BC3; si no hay soporte, transcodificar a ASTC/BC7/RGBA8.
- **Constantes:** los `cbuffer`/registros `c%d`/`b%d` de D3D9 no coinciden con Metal; hay que reconstruir el layout.
- **Estado fijo:** D3D9 tiene estados que Metal no; hay que convertirlos a pipelines.

### 5.6. Vertical slice: alcance recomendado

**Objetivo:** un bloque de Manhattan al atardecer, con Spider-Man jugable, web-swing, wall-crawl, tres enemigos, un combate y HUD mínimo, a 60 fps en un M1 Pro/Max.

**Contenido mínimo:**

- `Manhattan.pkz` + `Common.pkz` + `BaseSpiderMan.pkz`.
- Un tramo de calle/tejados de ~200 m.
- Texturas DDS BC1/BC3 y materiales básicos.
- Malla/esqueleto/animaciones de Spider-Man (requiere decodificar el formato).
- Cámara en tercera persona y cámara de balanceo.
- Web-swing con raycast/anclaje y muelle amortiguado.
- Wall-crawl con detección de superficie.
- Combate cuerpo a cuerpo con cápsulas y 3 enemigos simples.
- HUD: vida, combo, indicador de objetivo.
- Audio: ambiente + una VO + SFX de combate.
- Carga/streaming de páginas PKZ alrededor del jugador.

**Hitos:**

1. **Visor de assets** (2–3 semanas): PKZ + DDS + cámara libre + inspector.
2. **Ciudad estática** (3–4 semanas): geometría, materiales, luces, sombras, postFX.
3. **Spider-Man** (4–6 semanas): malla, esqueleto, skinning, animaciones, cámara.
4. **Traversal** (3–4 semanas): web-swing, wall-crawl, salto, caída.
5. **Combate + HUD** (3–4 semanas): enemigos, colisión, daño, UI.
6. **Audio/vídeo/streaming** (2–3 semanas): WEM, USM, carga dinámica.
7. **Pulido y rendimiento** (3–4 semanas): 60 fps, memoria, carga.

**Criterio de aceptación:** 60 fps estables en M1 Pro, < 8 GB de RAM, carga inicial < 10 s, sin errores de asset, traversal fluido y combate básico.

### 5.7. Estimación de esfuerzo

| Bloque | Persona-meses (aprox.) |
|---|---:|
| Pipeline de assets (PKZ, DDS, WEM, USM, cocina) | 1–2 |
| Renderer deferred + shaders (vertical slice) | 3–5 |
| Mallas/esqueletos/animación | 2–4 |
| Gameplay slice (traversal, cámara, combate) | 4–6 |
| HUD/UI/localización | 1–2 |
| Audio/vídeo | 1–2 |
| Herramientas/QA/rendimiento | 2–3 |
| **Vertical slice total** | **14–24** |
| **Remaster completo** | **24–36+** (equipo de 6–12 personas, 18–30 meses) |

Son estimaciones de orden de magnitud, no un presupuesto.

### 5.8. Riesgos principales

1. **Formato de mallas/esqueletos/animación desconocido.** Es el bloqueante técnico más inmediato.
2. **37.244 CTAB / permutaciones de shader.** El renderer deferred es complejo; la traducción de shaders puede ser un sumidero de tiempo.
3. **Gameplay propietario.** Cientos de clases, cámaras, traversal, combate, cutscenes, HUD y DLC.
4. **Wwise.** Licencia y integración; decodificar WEM no es trivial.
5. **Steam/CEG.** No reutilizar proxies; resolver la ruta legal.
6. **Rendimiento en Apple Silicon.** BC textures, ancho de banda, deferred + sombras + postFX.
7. **Legal.** Assets, música, voces, marcas y middleware siguen siendo propietarios; un remaster distribuible requiere licencias.
8. **Expectativa.** Un “port” no es recompilar: es reescribir el motor y el juego.

---

## 6. Objetivos concretos para Ghidra

### 6.1. `Game.exe`

| Cadena/símbolo | Objetivo |
|---|---|
| `%sData\Main.pkz`, `.pkz`, `StreamManager - Decompression`, `Decompressing`, `inflate 1.2.3` | Localizar el lector PKZ y la rutina de inflado. |
| `STFileImp`, `STWorkerThread`, `STFile`, `STWork` | Streaming de archivos; buscar la función que abre `.pkz` y lee páginas. |
| `GRImageCodecMgr`, `GRShaderCache`, `GRShaderCompilerMgr`, `GRShaderCompilerWorker` | Carga de texturas y compilación/caché de shaders. |
| `GRGraphicsMgr`, `GRGraphicsMgrImp`, `GRGraphicsMgrThread` | Renderer y command buffers. |
| `GROctree`, `GRClipTreeBC`, `GRClipTreeBroadPhase` | Visibilidad, colisión y broadphase. |
| `GRCameraMgr`, `GRLightsMgrBC` | Cámaras y luces. |
| `GLAPIResource`, `GLAPIGraphics`, `GLAPILogic`, `GLAPIAnimation`, `GLAPICutscene`, `GLAPINavMesh` | Frontera motor ↔ gameplay. |
| `GLGetLogicFn`, `GLInitAPIFn` | Resolución de la API interna. |
| `ADAudioBankMgr`, `ADWwiseFileReaderStreamingThread`, `GEWwiseLoadSingleMedia` | Audio Wwise. |
| `GRShaderCompilerMgr` + `D3DXCompileShader` (import) | Punto de intercepción para traducir shaders. |
| `bd*` (`bdContainers`, `bdHashTiger192`, `bdCypher3Des`) | **DemonWare** (redes), no el contenedor de assets; no confundir. |

### 6.2. `Data/GameLogic.dll`

| Símbolo/clase | Objetivo |
|---|---|
| `SpiderMan`, `BaseSpiderManControl` | Controller del jugador. |
| `SwingControlZone`, `WebRushControlZone`, `CameraWebSwing` | Web-swing y cámara. |
| `CameraCrawl`, `CameraWallCrawlSpline`, `CameraWallRun`, `CameraWallIdle` | Wall-crawl. |
| `CutscenePlayer`, `MoviePlayer` | Cutscenes y vídeo. |
| `BulletManager`, `CollisionTester`, `FXPhysicObjectSpawner` | Combate, colisión y física. |
| `PlayerManager`, `SpiderTracker` | Gestión de jugador/estado. |
| `HUDWebTech` y familia `HUD*` | HUD/UI. |
| `GLAPI*` | Llamadas al motor. |

**Método:** buscar RTTI (`.?AV...`), xrefs a vtables, `GLGetLogicFn`, y las cadenas de clase; crear estructuras para la cabecera PKZ; decompilar las funciones de `ST*`/`GR*` que leen páginas y llaman a `inflate`. En `GameLogic.dll`, empezar por `SpiderMan`/`BaseSpiderManControl` y `SwingControlZone`.

### 6.3. Herramientas públicas

La documentación comunitaria de Xentax/ResHax sobre PKZ y los proyectos tipo “BeenoxGoliath” son útiles como pistas, pero el formato se ha validado localmente. Para mallas/animación, conviene revisar importadores de Noesis/Goliath y scripts de la comunidad, siempre respetando la legalidad y sin distribuir assets.

---

## 7. Primer módulo CLI en Rust

### 7.1. Objetivo

Crear `tasm-asset`, una herramienta de inspección/extracción que sea la base del pipeline:

```bash
tasm-asset info    Data/Common.pkz
tasm-asset list    Data/Common.pkz --limit 20 --names
tasm-asset verify  Data/Manhattan.pkz
tasm-asset extract Data/01_Tower_030_BiodomeRoom.pkz 365 --out out/
tasm-asset dds     out/01_Tower_030_BiodomeRoom_00365.bin --out out/
```

### 7.2. Estructura de crate

```text
tasm-asset/
├── Cargo.toml
└── src/
    ├── main.rs          # clap
    ├── pkz.rs           # cabecera, tablas, páginas, extracción
    ├── dds.rs           # cabecera DDS, BC1/BC3, export PNG
    ├── strings.rs       # escaneo de nombres embebidos
    └── error.rs
```

### 7.3. Esqueleto de `pkz.rs`

```rust
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use flate2::{Decompress, FlushDecompress, Status};

#[derive(Debug)]
pub struct PkzHeader {
    pub page_size: u32,
    pub data_offset: u32,
    pub max_uncompressed: u32,
    pub file_count: u32,
    pub total_compressed: u32,
    pub total_uncompressed: u32,
}

pub struct PkzArchive {
    pub file: File,
    pub header: PkzHeader,
    pub cumulative: Vec<u32>,
    pub groups: Vec<u32>,
}

impl PkzArchive {
    pub fn open(path: &str) -> anyhow::Result<Self> {
        let mut file = File::open(path)?;
        let mut raw = [0u8; 28];
        file.read_exact(&mut raw)?;
        let magic = u32::from_le_bytes(raw[0..4].try_into()?);
        anyhow::ensure!(magic == 0xBABE_B1B0, "no es PKZ estándar");
        let header = PkzHeader {
            page_size: u32::from_le_bytes(raw[4..8].try_into()?),
            data_offset: u32::from_le_bytes(raw[8..12].try_into()?),
            max_uncompressed: u32::from_le_bytes(raw[12..16].try_into()?),
            file_count: u32::from_le_bytes(raw[16..20].try_into()?),
            total_compressed: u32::from_le_bytes(raw[20..24].try_into()?),
            total_uncompressed: u32::from_le_bytes(raw[24..28].try_into()?),
        };
        let mut cumulative = vec![0u32; header.file_count as usize];
        let mut groups = vec![0u32; header.file_count as usize];
        read_u32_table(&mut file, &mut cumulative)?;
        read_u32_table(&mut file, &mut groups)?;
        Ok(Self { file, header, cumulative, groups })
    }

    pub fn read_page(&mut self, index: u32) -> anyhow::Result<Vec<u8>> {
        let size = self.header.page_size as usize;
        let offset = self.header.data_offset as u64 + index as u64 * size as u64;
        self.file.seek(SeekFrom::Start(offset))?;
        let mut page = vec![0u8; size];
        self.file.read_exact(&mut page)?;
        // Cabecera zlib 78 01 + deflate crudo; sin Adler.
        let mut out = Vec::with_capacity(size * 4);
        let mut dec = Decompress::new(false);
        let status = dec.decompress_vec(&page[2..], &mut out, FlushDecompress::Finish)?;
        anyhow::ensure!(matches!(status, Status::Ok | Status::StreamEnd), "inflate falló");
        Ok(out)
    }

    pub fn read_entry(&mut self, index: usize) -> anyhow::Result<Vec<u8>> {
        let end = self.cumulative[index] as usize;
        let start = if index == 0 { 0 } else { self.cumulative[index - 1] as usize };
        let mut stream = Vec::with_capacity(end);
        for page in 0..self.header.file_count {
            if stream.len() >= end { break; }
            stream.extend_from_slice(&self.read_page(page)?);
        }
        anyhow::ensure!(stream.len() >= end, "flujo truncado");
        Ok(stream[start..end].to_vec())
    }
}
```

Notas de implementación:

- `flate2::Decompress::new(false)` = deflate crudo (sin cabecera zlib). Si se usa `new(true)`, fallará por el Adler ausente.
- Para la última página, manejar `Status::BufError`/error y conservar la salida parcial; truncar a `total_uncompressed`.
- Usar `memmap2` para no cargar 1,9 GB en memoria; `rayon` para extraer en paralelo.
- `verify` debe comprobar `cumulative.last() == total_uncompressed` y que `data_offset + páginas*page_size == tamaño`.
- `dds` debe buscar `DDS ` en los primeros 8 KB y parsear `DDS_HEADER` (height, width, mipmaps, pixel format, FourCC).

### 7.4. Validación

El CLI Python `pkz_extract.py` ya implementa el algoritmo y sirve de referencia:

```bash
python3 pkz_extract.py info   ".../Data/Common.pkz"
python3 pkz_extract.py list   ".../Data/Common.pkz" --limit 6 --names
python3 pkz_extract.py verify ".../Data/Common.pkz"
python3 pkz_extract.py extract ".../Data/01_Tower_030_BiodomeRoom.pkz" 365 --out extracted
```

Salida esperada de `info` para `Common.pkz`:

```text
page_size     : 0x8000
data_offset   : 0x10000
entradas      : 3,185
paginas       : 3,185
total uncomp. : 243,841,596 bytes
layout ok     : True
tabla ok      : True
```

La extracción de la entrada 365 de Tower produce un recurso con `DDS ` en el offset 131 y cabecera DXT5 128×512, coherente con el análisis manual.

---

## 8. Roadmap recomendado

### Fase 0 — Herramientas (2–3 semanas)

- `tasm-asset` en Rust: PKZ, DDS, strings.
- Catálogo de assets por nombre embebido y tamaño.
- Visor de texturas y volcado a PNG.
- Validación automática de los 388 PKZ.

### Fase 1 — Renderer de assets (3–4 semanas)

- `wgpu`/Metal: cámara libre, DDS BC1/BC3, iluminación simple.
- Carga de un bloque de Manhattan (geometría pendiente).
- Inspector de materiales y recursos.

### Fase 2 — Personaje (4–6 semanas)

- Decodificar malla/esqueleto/animación (Ghidra + herramientas comunitarias).
- Skinning en compute shader.
- State machine de animaciones y cámara.

### Fase 3 — Traversal y combate (6–10 semanas)

- Web-swing, wall-crawl, salto, caída.
- Colisión con `rapier3d`/`parry3d`.
- Enemigos, daño, combo, HUD.

### Fase 4 — Audio/vídeo/streaming (3–4 semanas)

- WEM→PCM/OGG; ambiente, VO y SFX.
- USM→HEVC/AV1; AVFoundation.
- Streaming de páginas PKZ y memoria.

### Fase 5 — Remaster (18–30 meses)

- Renderer deferred completo, shaders, sombras, SSAO, FXAA, DOF, motion blur.
- Todo el gameplay, cutscenes, UI, localización, DLC.
- QA, rendimiento, accesibilidad, licencias.

---

## 9. Conclusiones

1. **La instalación es un build Windows x86 de 2012 del motor Goliath**, con D3D9/SM3.0, Wwise y CRI USM. No hay código fuente ni una versión macOS.
2. **Los assets son accesibles**: el formato PKZ está reversado y validado; las texturas son DDS BC1/BC3; el audio y el vídeo están identificados. Esto hace viable un pipeline de extracción/cocina.
3. **El port nativo completo es una reescritura**, no una recompilación. El mayor coste está en el renderer deferred (37.244 CTAB, shaders HLSL generados en runtime) y en el gameplay (cientos de clases, traversal, cámara, combate, HUD, cutscenes).
4. **El vertical slice es viable** si se limita a un bloque de Manhattan, Spider-Man, web-swing, wall-crawl, tres enemigos y HUD mínimo. El bloqueante inmediato es el formato de mallas/esqueletos/animación.
5. **La ruta recomendada** es: CLI de assets en Rust → visor `wgpu`/Metal → decodificar personaje → traversal/combate → audio/vídeo → renderer completo. Para el prototipo, usar DXMT/DXVK como red de seguridad; para el remaster, reimplementar en Metal.
6. **Legalmente**, un remaster distribuible requiere licencias de contenido, música, voces, marcas y middleware (Wwise/Steam/CRI). La auditoría se ha limitado a interoperabilidad y análisis local, sin eludir DRM ni redistribuir assets.

**Recomendación final:** no empezar por un “port completo”. Empezar por `tasm-asset` + visor de texturas, y en paralelo atacar en Ghidra el formato de mallas/esqueletos/animación y la API `GLAPI*`. Si en 6–8 semanas se puede renderizar un bloque de Manhattan con Spider-Man y web-swing, el vertical slice es realista. Si el formato de personaje no se decodifica, el proyecto debe replantearse como “remaster de escenarios” o “experiencia no jugable”.

---

## Apéndice A — Layout PKZ exacto

```text
0x00  u32  magic                0xBABEB1B0
0x04  u32  page_size            0x8000
0x08  u32  data_offset          0x8000 | 0x10000 | 0x20000
0x0C  u32  max_uncompressed     p.ej. 0x40000
0x10  u32  file_count
0x14  u32  total_compressed
0x18  u32  total_uncompressed
0x1C  u32[file_count]  cumulative_uncompressed_offsets
...   u32[file_count]  groups (no decreciente)
...   padding hasta data_offset
data_offset:
      page[0]   0x8000 bytes  (78 01 + deflate crudo)
      page[1]   0x8000 bytes
      ...
      page[n-1] 0x8000 bytes
```

- `cumulative[i]` = offset acumulado de la entrada `i`.
- `entry_size(i) = cumulative[i] - (i ? cumulative[i-1] : 0)`.
- `entry(i) = concat(páginas)[start..end]`, truncado a `total_uncompressed`.
- Si una página no empieza por cabecera zlib válida, probar zlib completo y deflate crudo como fallback.
- La última página puede tener relleno; ignorar el exceso.

## Apéndice B — Comandos reproducibles

```bash
# Inventario
find "$GAME" -type f | wc -l
du -sh "$GAME"

# Binarios
file "$GAME/Game.exe" "$GAME/Data/GameLogic.dll"
objdump -p "$GAME/Game.exe" | grep -A40 'DLL Name: d3d9.dll'
strings -a "$GAME/Game.exe" | grep -iE 'hlsl|vs_3_0|ps_3_0|D3DXCompileShader'

# PKZ
python3 pkz_extract.py info   "$GAME/Data/Common.pkz"
python3 pkz_extract.py list   "$GAME/Data/Common.pkz" --limit 20 --names
python3 pkz_extract.py verify "$GAME/Data/Manhattan.pkz"
python3 pkz_extract.py extract "$GAME/Data/01_Tower_030_BiodomeRoom.pkz" 365 --out extracted

# Texturas
file extracted/*.dds
xxd -l 256 extracted/01_Tower_030_BiodomeRoom_00365.bin

# Audio/vídeo
xxd -l 256 "$GAME/Data/Streams2.dat"
strings -a "$GAME/Video/IntroTower.usm" | grep -iE 'CRI|SFA|SFV|HCA|ADX|AC3|AVC'
```

Sustituir `$GAME` por:

```bash
GAME="$HOME/Applications/Sikarugir/The Amazing Spiderman.app/Contents/SharedSupport/prefix/drive_c/Program Files (x86)/Copia de The-Amazing-Spider-man-SteamRIP.com/The Amazing Spider-Man"
```

## Apéndice C — Scripts auxiliares creados

| Script | Función |
|---|---|
| `audit_inventory.py` | Inventario de archivos/extensiones. |
| `pkz_probe.py` | Primeras cabeceras y offsets PKZ. |
| `pkz_deep_probe.py` | Análisis profundo de tablas/zonas. |
| `pkz_payload_probe.py` | Entropía y firmas del payload. |
| `pkz_meta_probe.py` | Estructura de la zona de metadatos. |
| `pkz_signature_probe.py` | Búsqueda de firmas de compresión. |
| `pkz_names_extract.py` | Intento inicial de tabla de nombres. |
| `pkz_entry_headers.py` | Cabeceras repetidas por entrada. |
| `pkz_chunk_probe.py` | Validación de páginas/tablas. |
| `probe_decoders.c` | Pruebas LZO/LZ4/Zstd (descartadas para PKZ). |
| **`pkz_extract.py`** | **Lector CLI final: `info`, `list`, `verify`, `extract`.** |

## Apéndice D — Glosario

- **PKZ:** contenedor paginado de Goliath/Beenox; páginas de 32 KB con deflate crudo.
- **DDS:** DirectDraw Surface; aquí BC1/DXT1 y BC3/DXT5 con mipmaps.
- **WEM:** Wwise Encoded Media; bloques RIFF/WAVE con tag `0xFFFF`.
- **USM:** contenedor CRI/Sofdec para vídeo y audio de cutscene.
- **CTAB:** tabla de constantes de un shader DX9.
- **DXMT:** traducción D3D9→Metal usada por el wrapper.
- **GLAPI:** API interna que conecta `GameLogic.dll` con el motor.
- **Goliath:** nombre del motor de Beenox (rutas `y:\Goliath\...`).

---

*Informe generado en modo solo lectura. Las muestras extraídas se conservan localmente con fines de análisis e interoperabilidad; no deben redistribuirse.*
