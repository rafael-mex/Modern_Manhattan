# Formato de mallas de *The Amazing Spider-Man* (2012, Beenox)

Documento de ingeniería inversa del almacenamiento de geometría estática dentro de
los archivos `Data/*.pkz`. Describe el contenedor, la cabecera de recurso, los
bloques de geometría, los *layouts* de vértice, la topología y el algoritmo de
reconstrucción implementado en `crates/tasm-asset/src/mesh.rs`.

> Todo el análisis se hizo en **solo lectura** sobre la instalación del juego.
> Ningún archivo del `.app`, del prefix de Wine ni de `Data/` se modificó.

---

## 1. Resumen rápido

```
PKZ (0xBABEB1B0)
 └── flujo lógico descomprimido (stream)
      └── recurso serializado   26 00 00 00 01 00 01 00   (class 0x26)
           ├── cabecera exterior de 12 bytes
           ├── datos del recurso: cabecera común de 128 bytes + payload
           │    └── payload
           │         └── bloque de geometría   9D 13 00 00 01 00 01 00  (class 0x139D)
           │              ├── subcabecera de 36 bytes
           │              ├── índices u16 (triangle strip)
           │              ├── descriptor de stream (8 bytes)
           │              └── buffer de vértices (vertex_count * stride, con inserciones)
```

* La geometría se localiza **escaneando** el payload cada 4 bytes buscando el par
  `class = 0x139D` + `marker = 0x00010001`; no hay una tabla central de mallas.
* Los índices son `u16` y forman un **triangle strip** continuo.
* El buffer de vértices **no es un array rígido**: en las costuras aparecen bytes
  duplicados y el último vértice queda recortado. Ver §7.
* En `Manhattan.pkz` hay **2.025 bloques** de geometría en **362 recursos**; el
  filtro de validez deja **1.533 mallas** exportables.

---

## 2. Localización: PKZ → recurso → payload

### 2.1 Flujo lógico

El parser PKZ (`crates/tasm-asset/src/pkz.rs`) reconstruye el flujo lógico completo
del archivo. Los offsets que aparecen en este documento son **offsets dentro de ese
stream**, no offsets del archivo comprimido.

### 2.2 Recurso serializado (`class 0x26`)

El motor usa un formato genérico de objeto serializado:

```text
offset  tamaño  campo
+0      u32     class_id = 0x00000026
+4      u32     versión/marcador = 0x00010001
+8      u32     size  (bytes que siguen a esta cabecera)
+12     ...     datos del recurso (size bytes)
```

Por tanto:

```text
data    = stream[recurso + 12 .. recurso + 12 + size]
payload = data[128 ..]           # tras la cabecera común de 128 bytes
```

### 2.3 Cabecera común de 128 bytes

Ejemplo real (`Sbox_WaterTowerA`, offset lógico `547580605`, `size = 281896`):

```text
+0   u32  0x00000026           class_id
+4   u32  0x00010001           marcador
+8   u32  281896               tamaño del cuerpo
+12  u32  0x0000139D           clase del objeto contenido (geometría)
+16  u32  5
+20  u32  88
+24  u32  0x5B09AC84           CRC/hash
+28  u32  29
+32  u32  63
+36  u32  547575420            offset relacionado (¿padre/stream?)
+40  u32  0
+44  u32  0xB0208C43           CRC/hash
+48  char[64] "Sbox_WaterTowerA\0..."   nombre del recurso
+112 u32  3887
+116 u32  1
+120 u32  8
+124 u32  267872
```

* El **nombre** ocupa 64 bytes en `+48`; se corta en el primer `\0`.
* En `data[0..128]` los mismos campos se ven desplazados 12 bytes.
* El payload empieza en `data[128]` y a su vez arranca con un descriptor propio
  (`u32` con la longitud de la subcabecera; en `WaterTowerA` es `112`). Después
  vienen los bloques de geometría, que se localizan por firma.

> El nombre es el identificador útil del recurso (`Sbox_*`, `SBox_*`, `Blk_*`…).
> No es el nombre del material ni el de la malla individual: un recurso puede
> contener varias mallas (hasta 8+ en los casos observados).

---

## 3. Bloque de geometría (`class 0x139D`)

### 3.1 Cabecera

En un offset `st` del payload:

```text
st+0   u32   0x0000139D        class_id
st+4   u32   0x00010001        marcador
st+8   u32   size              bytes desde st+12 hasta el final del bloque
st+12  u32   0x0000139E        subclase/tipo
st+16  u32   flags             (4 en el ejemplo)
st+20  u32   ¿?                (8 en el ejemplo)
st+24  u32   (stride << 16) | idx_count
st+28  u32   (vertex_count << 16) | extra
st+32  u32   0x00001389
st+36  u32   1
st+40  u32   idx_bytes
st+44  u32   2
st+48  u16[idx_bytes/2]        índices
st+48+idx_bytes      u32       stream_count (=1)
st+52+idx_bytes      u32       vertex_bytes
st+56+idx_bytes      ...       buffer de vértices
```

En notación del parser (`d = st + 12`):

| Campo | Offset | Significado |
|---|---|---|
| stride | `d+12` (hi16) | bytes por vértice |
| idx_count | `d+12` (lo16) | nº de índices **declarado** |
| vertex_count | `d+16` (hi16) | nº de vértices **declarado** |
| extra | `d+16` (lo16) | flags auxiliares |
| idx_bytes | `d+28` | bytes del array de índices |
| índices | `d+36` | `u16[idx_bytes/2]` |
| stream_count | `d+36+idx_bytes` | normalmente `1` |
| vertex_bytes | `d+36+idx_bytes+4` | tamaño del buffer de vértices |
| vértices | `d+36+idx_bytes+8` | buffer |

**Regla importante:** el número real de índices es `idx_bytes / 2`.
`idx_count` puede quedarse corto en 1 (el motor tolera el desajuste); por eso el
parser usa `idx_bytes / 2`.

### 3.2 Validación de un bloque

Un bloque se acepta si:

* `stride` está en `[8, 256]` y es múltiplo de 4;
* `vertex_count >= 3` e `idx_bytes` es par;
* el buffer de vértices ocupa prácticamente todo el bloque:
  `end - (vertex_offset + vertex_count * stride) < stride`;
* los primeros vértices (hasta 64) se pueden recorrer con el *walker* de §7.

Esto descarta falsos positivos de la firma y bloques de otros tipos.

### 3.3 Ejemplo (`Sbox_WaterTowerA`, bloque en payload `+2048`)

```text
stride        44
vertex_count  3762
idx_count     3444   (= idx_bytes 6888 / 2)
extra         3
vbytes        165528 (= 3762 * 44)
vértices      payload + 8992
fin bloque    payload + 174520
```

---

## 4. Topología

* Los índices son `u16` y describen un **triangle strip continuo**:
  cada triángulo comparte una arista con el anterior.
* Para que el *winding* sea consistente, los triángulos impares del strip
  intercambian sus dos últimos índices:

```text
para i en 0..n-2:
    a, b, c = idx[i], idx[i+1], idx[i+2]
    si i es impar: (b, c) = (c, b)
    emitir (a, b, c)
```

* Se descartan:
  * índices fuera del rango `positions.len()` (el último vértice puede faltar);
  * triángulos con índices repetidos;
  * triángulos de área prácticamente nula (conectores/degenerados del strip).
* En los datos reales hay muchos triángulos degenerados de costura; filtrarlos
  reduce el área cero de ~16 % a ~0,1 % de las caras exportadas.
* La comprobación con las normales da ~50/50 de acuerdo/desacuerdo: la geometría
  parece de doble cara (o el signo de las normales no sigue el *winding*). No se
  usa para invertir caras.

---

## 5. Layouts de vértice

`stride` determina los atributos. Offsets relativos al inicio del vértice:

| stride | pos | normal | color | uv0 | tangent | tanw | uv1/uv2 |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 24 | 0 | 12 | — | — | — | — | — |
| 28 | 0 | 12 | — | 24 | — | — | — |
| 32 | 0 | 12 | 24 | 28 | — | — | — |
| 36 | 0 | 12 | 24 | 28 | — | — | 32 |
| 44 | 0 | 12 | — | 40 | 24 | 36 | — |
| 48 | 0 | 12 | — | 40 | 24 | 36 | 44 |
| 52 | 0 | 12 | — | 40 | 24 | 36 | 44, 48 |

Notas:

* `pos`, `normal` y `tangent` son `f32[3]`; `tanw` es un `f32`.
* Las UV son `u16` normalizadas: `u = raw / 65535.0`, `v = raw / 65535.0`.
  Al exportar a OBJ se invierte `v` (`1 - v`).
* Para strides 48/52 se usa la **primera** UV (`+40`); las siguientes suelen ser
  UVs de *lightmap* o de detalles.
* El color (`+24`) es un `u32` empaquetado; no se exporta.

Distribución de strides en los 2.025 bloques de `Manhattan.pkz`:

| stride | bloques |
|---:|---:|
| 28 | 930 |
| 44 | 658 |
| 48 | 273 |
| 32 | 97 |
| 24 | 40 |
| 52 | 21 |
| 36 | 6 |

---

## 6. Índices y recuento de triángulos

* `idx_bytes / 2` índices → como máximo `idx_bytes/2 - 2` triángulos.
* Tras filtrar índices inválidos y degenerados, el número exportado suele ser algo
  menor. Ejemplo `Sbox_WaterTowerA`: 3.444 índices → 3.442 máximos → **2.874**
  triángulos tras el filtrado.
* Los índices con valor `>= positions.len()` se descartan. En las mallas con el
  último vértice truncado, `positions.len()` puede ser `vertex_count - 1` (o algo
  menor), y hay índices que apuntan al vértice que falta.

---

## 7. El buffer de vértices no es un array rígido

Este es el punto más delicado del formato.

### 7.1 Síntoma

El bloque declara `vertex_bytes = vertex_count * stride`. Sin embargo, al recorrer
el buffer con paso `stride` y validar la estructura de cada vértice, se observa que:

* entre algunos vértices hay **bytes insertados** (normalmente 1–5, a veces más);
* como el tamaño total sigue siendo `vertex_count * stride`, esas inserciones
  **recortan el último vértice**;
* una lectura rígida a partir de la primera inserción produce posiciones basura
  (denormales, valores enormes o `NaN`) y arruina la caja envolvente.

Ejemplos medidos:

| malla | inserciones (offset relativo, bytes) |
|---|---|
| `Sbox_WaterTowerA` | `(1779, 2)`, `(3487, 3)` |
| `SBox_ParkStatueA` | `(681, 2)`, `(2219, 3)` |
| `Sbox_ParkStatueB` | varias de 1–3 bytes |
| `SBox_SkylightD` | `(14, 14)`, `(30, 4)` |

### 7.2 Validez estructural de un vértice

No se puede validar solo por la posición: hay posiciones denormales o extremas
pero finitas que pasan un simple `|x| < 1e5` y desvían el recorrido.

El criterio implementado combina:

1. **Posición plausible:** los tres `f32` son finitos y `|coord| < 1e5`.
2. **Orientación coherente:** al menos uno de estos vectores es unitario
   (`0.9 < |v| < 1.1`):
   * normal en `+12` (stride ≥ 24);
   * tangente en `+24` (stride ≥ 44);
   * `tanw` en `+36` con `|w|` en `(0.9, 1.1)` (stride ≥ 44).

Un vértice es **aceptable** si cumple ambas cosas, o si es un vértice neutro
(posición plausible pero sin atributo direccional) seguido de uno que sí cumple.

### 7.3 Re-sincronización con *lookahead*

Cuando el vértice en la posición actual no es aceptable:

1. Se escanean hasta 256 bytes hacia delante.
2. Para cada candidato se calcula una puntuación mirando 8 vértices consecutivos:
   * vértice estructuralmente válido → `+1.0`;
   * posición plausible pero sin orientación → `+0.25`;
   * el resto → `0`.
3. Se toma la puntuación máxima; si es `< 0.75`, el bloque se considera agotado.
4. Entre los candidatos que **empatan** con la mejor puntuación se elige el salto
   más corto (una inserción real mide pocos bytes).
5. **Excepción:** si el salto corto lleva a una posición más de **16×** más lejos
   que la alternativa más cercana (con un mínimo absoluto de 1 unidad), se elige
   la alternativa cercana. Esto corrige desalineamientos que, por casualidad,
   también puntúan 1.0 pero saltan cientos de unidades (p. ej. `SBox_SkylightD`,
   `Blk_ShopModernCleanA_BaseDoor8x8`, `Sbox_GiantCrane`).

### 7.4 Último vértice truncado

Al terminar el recorrido, si faltan vértices y quedan al menos 12 bytes, se añade
un último vértice parcial con los bytes disponibles. Por eso el número de
posiciones puede ser `vertex_count - 1` o algo menor. `parse_mesh` lo acepta y
filtra los índices contra el número real de posiciones.

### 7.5 Resultado

Sobre las **1.002 mallas grandes** de `Manhattan.pkz`:

* 985 recuperan exactamente el número declarado de vértices;
* 17 quedan a 1–5 vértices del recuento (último truncado o ambigüedad local);
* **ninguna** produce coordenadas fuera de escala (máx. absoluto ≈ 64,7;
  dimensión máxima ≈ 54,6, el `GiantCrane`, que es realmente grande).

Antes de este criterio aparecían vértices basura con `x ≈ -584` o `x ≈ -2034`.

---

## 8. Mallas de ejemplo en `Manhattan.pkz`

| recurso | offset lógico | stride | vtx | tri exportados | bbox (m) |
|---|---:|---:|---:|---:|---|
| `Sbox_WaterTowerA` | 547580605 | 44 | 3762 | 2874 | 5,02 × 13,05 × 5,02 |
| `Sbox_WaterTowerB` | 547407936 | 44 | 996 / 54 / 860 / 403 | 685 / 38 / 613 / 303 | ~5 × 11 × 5 |
| `SBox_DockLogsWater` | 554260590 | 48 | 607 | 474 | 16,5 × 5,0 × 1,7 |
| `SBox_ParkStatueA` | 552076351 | 44 | 5349 | 4128 | 2,06 × 2,28 × 1,77 |
| `Sbox_ParkStatueB` | 551520479 | 44 | 460 / 6897 | 367 / 5324 | 1,16 × 3,85 × 1,07 |
| `Sbox_GiantCrane` | 552653868 | 44/28 | 1243 / 2524 / 437 / 42 / 120 | 922 / 1974 / 362 / 32 / 97 | hasta 54,6 m |
| `SBox_SkylightD` | 549327132 | 44/48/28 | 283 / 24 / 50 / … | 216 / 7 / 36 / … | ~3,45 × 0,2 × 2,07 |

Los offsets de bloque son relativos al **payload**; para obtener el offset dentro
del stream hay que sumar `payload_base = recurso + 12 + 128`.

---

## 9. Exportación a OBJ

`mesh-to-obj` escribe:

* comentarios con recurso, offsets, stride, recuentos y bbox;
* `v` para posiciones;
* `vt` para UV (con `v` invertida);
* `vn` para normales normalizadas;
* `f` con índices 1-based y el *winding* del strip ya corregido.

Comandos:

```bash
# listar mallas de un PKZ (filtro opcional por nombre)
tasm-tools list-meshes "<...>/Data/Manhattan.pkz" --name WaterTower

# exportar mallas a OBJ
tasm-tools mesh-to-obj "<...>/Data/Manhattan.pkz" \
    --out sprint_out/meshes --name WaterTower --limit 10

# recurso concreto por offset lógico
tasm-tools mesh-to-obj "<...>/Data/Manhattan.pkz" \
    --out sprint_out/meshes --offset 547580605
```

---

## 10. Cross-reference con el motor

En `Game.exe` aparecen las clases que confirman la lectura:

```text
GLAPI3dObj::SetGeometryStaticMorph
GLAPI3dObj::Shadow3dObjParamsSet
GLAPIAnimation::UpdateFrequencyGetParams
GO3dObj::AllocateGeometryHierarchy
GO3dObj::CreateDynamicMesh
GO3dObjBC::UpdateAnims / UpdateHierarchy
ANAnimationMgr::*
```

y variantes de shader que revelan soporte de *skinning* y *morph targets*:

```text
kCMShaderSet_NoSkin_NoMorph
kCMShaderSet_Skin_NoMorph
kCMShaderSet_NoSkin_Morph
kCMShaderSet_Skin_Morph
float3 f3MorphPos0..3 : POSITION1..4;
```

Interpretación:

* Los bloques `0x139D` son la geometría estática de objetos `GLAPI3dObj`.
* El motor soporta vértices con skinning (índices/pesos) y morphs, pero **este
  formato de bloque no los incluye**: al menos las mallas analizadas son rígidas.
  La animación esqueletal vive en otros recursos (clases de animación/esqueleto)
  que no se decodificaron en este trabajo.
* No se encontraron cadenas `GRSkeleton`/`GRAnimation` literales en el binario; sí
  `GLAPIAnimation`, `GO3dObj` y `ANAnimationMgr`.

---

## 11. Limitaciones y trabajo futuro

* **Solo geometría estática.** No se extraen huesos, pesos, morphs ni animaciones.
* **Sin materiales ni texturas asociadas.** El nombre del recurso no basta para
  emparejar cada malla con su DDS; haría falta cruzar el bloque con los
  descriptores de material del payload.
* **Winding ambiguo.** El acuerdo con las normales es ~50 %; conviene confirmar
  con render si algunas caras necesitan inversión.
* **Inserciones no documentadas.** Se detectan y se saltan, pero no se conoce su
  origen exacto (¿alineación, CRC, duplicados de costura?). Un volcado byte a byte
  de un bloque con inserción ayudaría a confirmarlo.
* **Strides no vistos.** El parser acepta hasta 256 bytes; solo se validaron
  empíricamente 24, 28, 32, 36, 44, 48 y 52.
* **Otras clases de geometría.** Recursos con clases distintas de `0x139D` (p. ej.
  geometría dinámica, HUD o *skinned*) no se procesan.
* **Escala global.** La regla de plausibilidad usa `|coord| < 1e5`; niveles con
  geometría de escala muy distinta (cielos, terreno lejano) podrían necesitar un
  límite relativo.

---

## 12. Referencias en el código

| Archivo | Contenido |
|---|---|
| `crates/tasm-asset/src/pkz.rs` | Lector PKZ, páginas, zlib |
| `crates/tasm-asset/src/mesh.rs` | Recurso `0x26`, bloques `0x139D`, walker, strip, OBJ |
| `crates/tasm-asset/src/material.rs` | Prefijos/subcabeceras, slots de textura, draw calls |
| `crates/tasm-tools/src/mesh_cmd.rs` | Comandos `list-meshes` y `mesh-to-obj` |
| `analyze_mesh.py` | Prototipo Python de parseo y volcado de bloques |
| `sprint_out/meshes_manhattan3.txt` | Listado completo de mallas de `Manhattan.pkz` |
| `sprint_out/meshes/` | OBJ exportados para inspección |

---

## 13. Draw calls y materiales (`list-materials`)

### 13.1 Subcabecera de objeto con lista de draw calls

El resource header del bloque de objeto (subcabecera) contiene, además de la
geometría, la asociación **draw list ↔ material ↔ geometría**:

```text
+28  u32  mat_count, mid, geom_count, 0x00
+32.. cabecera de materiales (mat_count * 152 B + 36 B prefijo)
+48  nombre del material (64 B)
+56  inicio de la lista de draw calls: 56 + 4 * (mid / 2)
+56+4*(mid/2)  cola: 4 * ((geom_count - 1) / 2) bytes de u32
```

Ejemplo real (`Sbox_WaterTowerA`, offset lógico `547580605`):

```text
mat_count=3  mid=3  geom_count=7
draw list: g2:m0 g0:m1 g1:m2 g3:m0 g2:m1 g3:m2 g4:m0 g2:m1 g5:m2 g6:m0
```

Donde `g<geom>` es el índice de geometría y `m<material>` el índice de material
(0-based dentro del resource).

### 13.2 Interpretación del valor de la draw call

La entrada `u32` se lee como:

```text
(material_explicito << 16) | geom
```

Ejemplo: `0x00010003` = material 1 explícito para la geometría 3.

Si los 16 bits altos son `0`, el material se resuelve por índice cíclico:
`material = draw_index % material_count`.

### 13.3 Evidencia y estado

* `list-materials --name WaterTower` sobre `Manhattan.pkz` parsea correctamente
  la subcabecera, los materiales y las texturas (`Diffuse hash … -> SBox_…_D[Hi]`,
  `Normal hash … -> SBox_…_N[Hi]`, con DDS BC1/DXT1 y BC3/DXT5).
* Los ejemplos de draw lists muestran asignaciones explícitas mixtas
  (`g2:m0 g0:m1 …`) que el motor resuelve contra los materiales del resource.
* **Heurística provisional:** la asignación puede reducirse a
  `material = draw_index % material_count` cuando los bits altos son 0; **requiere
  confirmación adicional con más recursos** antes de considerarse cerrada.

### 13.4 Limitaciones

* Recursos con `mid` absurdos (≥ 8) aparecen en clips de audio/ambiente (falsos
  positivos detectados en el análisis).
* Los materiales pueden referenciarse entre resources (`Sbox_WaterTowerB_Metal_clean`
  usa textura declarada en otro resource).

---
