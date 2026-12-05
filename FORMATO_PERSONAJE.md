# Formato de Personajes y Skinning (TASM 2012)

Validado en modo solo lectura sobre `Data/BaseSpiderMan.pkz` y `Data/Manhattan.pkz`.

## 1. Descompresion exacta de contenedores `.pkz`

Cada pagina de `0x8000` bytes (`[78 01][deflate crudo]`) debe descomprimirse **deteniendo el flujo exactamente en `expected = cumulative[i] - cumulative[i - 1]` bytes** (`FlushDecompress::Sync` sobre un buffer de capacidad `expected`).

Si se permite a `zlib`/`flate2` consumir bits sobrantes tras `expected`, se inyectan de `1` a `3` bytes extra en la mayoria de paginas, lo que desalinea los bloques `BC1/DXT1` de las texturas ("estatica arcoiris") y desplaza los buffers de vertices.

## 2. Estructura de un personaje con *skinning*

En `BaseSpiderMan.pkz` se localizaron **33 mallas con skinning** (incluyendo los trajes de Spider-Man, `PeterParkerCasual[Hi]`, `ManSpider[Hi]` y `StanLeeGhostFinalShader[Hi]`). Cada recurso sigue este orden consecutivo:

1. **Cabecera de recurso `0x138E`** (`8E 13 00 00 05 00 00 00 58 00 00 00`):
   * `+36..+100`: nombre ASCII NUL-padded del modelo (p. ej. `SpidermanClassic[Hi]`, `ManSpider[Hi]`, `PeterParkerCasual[Hi]`).
2. **Bloques de material `0x0324`** (`24 03 00 00 02 00 01 00`):
   * Serializados en orden `0, 1, ..., M - 1`.
   * `+60..+124`: nombre del material.
   * Contiene rutas Windows (`Y:\SM2012\...\*.dds`) para los canales difuso (`_D[Hi]`/`_DA[Hi]`), danado (`Damaged_D[Hi]`), normal (`_N[Hi]`) y especular (`_S[Hi]`).
3. **Primer bloque `0x0325`** (`25 03 00 00 03 00 01 00`) — tabla de descriptores `0x0327`:
   * `+16`: `vb_off` (offset en bytes dentro del buffer `0x1388`)
   * `+20`: `stride` (`52` o `56` bytes)
   * `+28`: `vtx_cnt` (numero de vertices de la submalla)
   * `+32`: `idx_start` (indice inicial en `0x1389`)
   * `+36`: `idx_cnt` (numero de indices `u16` del *triangle strip*)
   * `+40`: `bone_cnt` (numero de huesos en la paleta de la submalla)
   * `+60`: `mat_idx` (byte bajo `& 0xFF` = indice al bloque `0x0324`)
4. **Segundo bloque `0x0325`** — buffers de geometria:
   * **`0x1389`**: indices `u16` en formato `D3DPT_TRIANGLESTRIP` con paridad global `k % 2` (sin reiniciar en triangulos degenerados; la orientacion global se valida contra las normales de vertice).
   * **`0x1388`**: vertices empaquetados con `stride = 56` (o `52`):
     * `+0..12`: posicion `[f32; 3]`
     * `+12..24`: normal `[f32; 3]`
     * `+24..40`: tangente `[f32; 4]`
     * `+40..44`: UV0 `[f16; 2]` (IEEE 754 `binary16`, `V` directo sin invertir)
     * `stride == 56`: `+44..48` UV1, `+48..52` `BLENDINDICES` (`[u8; 4]`), `+52..56` `BLENDWEIGHT` (`[u8; 4]` / `255.0`)
     * `stride == 52`: `+44..48` `BLENDINDICES` (`[u8; 4]`), `+48..52` `BLENDWEIGHT` (`[u8; 4]` / `255.0`)

## 3. Esqueleto `Char_Spiderman` (Hito 2)

Los rigs de personaje viven al inicio de `BaseSpiderMan.pkz` dentro de bloques `0x138D` -> `0x0384` (30,704 B):
* `0x038B`: tabla de 100 nombres de hueso (`100 * 64 = 6,400` B).
* `0x0389`: 100 registros de 40 B (`10 * f32`) con poses/escalas base en metros reales.
* `0x0385` y `0x0387`: tablas de jerarquia/hashes de los 100 huesos (pendiente de integrar en Hito 2 junto con `JOINTS_0`/`WEIGHTS_0` y *skinning* en GPU).
