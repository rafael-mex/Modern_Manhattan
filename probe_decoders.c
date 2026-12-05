/* Tester de solo lectura: intenta decodificadores sobre un rango de un .pkz.
 * Uso: probe_decoders <archivo> <offset> <longitud>
 * No escribe nada en el archivo de entrada.
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <lzo/lzo1x.h>
#include <lz4.h>
#include <zstd.h>

static void show(const char *name, int ok, size_t outlen, const unsigned char *out, int cap) {
    if (!ok) { printf("  %-8s : NO\n", name); return; }
    printf("  %-8s : OK out=%zu head=", name, outlen);
    for (int i = 0; i < 24 && i < cap; i++) printf("%02x", out[i]);
    printf(" | ");
    for (int i = 0; i < 24 && i < cap; i++) putchar((out[i]>=32&&out[i]<127)?out[i]:'.');
    printf("\n");
}

int main(int argc, char **argv) {
    if (argc < 4) { fprintf(stderr, "uso: %s archivo offset longitud\n", argv[0]); return 2; }
    const char *path = argv[1];
    long off = strtol(argv[2], NULL, 0);
    long len = strtol(argv[3], NULL, 0);
    FILE *f = fopen(path, "rb");
    if (!f) { perror("fopen"); return 1; }
    fseek(f, 0, SEEK_END); long fsz = ftell(f); fseek(f, off, SEEK_SET);
    if (off < 0 || len <= 0 || off + len > fsz) { fprintf(stderr, "rango invalido (fsz=%ld)\n", fsz); return 1; }
    unsigned char *in = malloc(len);
    if (fread(in, 1, len, f) != (size_t)len) { perror("fread"); return 1; }
    fclose(f);
    printf("archivo=%s off=0x%lx len=%ld head=", path, off, len);
    for (int i = 0; i < 16; i++) printf("%02x", in[i]);
    printf("\n");

    if (lzo_init() != LZO_E_OK) { printf("lzo_init fallo\n"); }
    size_t caps[] = {32768, 65536, 131072, 262144, 524288, 1048576, 2097152};
    for (int c = 0; c < 7; c++) {
        size_t cap = caps[c];
        unsigned char *out = malloc(cap);
        lzo_uint outlen = cap;
        int r = lzo1x_decompress_safe(in, len, out, &outlen, NULL);
        char nm[32]; snprintf(nm, sizeof nm, "lzo/%zu", cap);
        show(nm, r == LZO_E_OK, outlen, out, (int)cap);
        free(out);
    }
    for (int c = 0; c < 7; c++) {
        int cap = (int)caps[c];
        char *out = malloc(cap);
        int r = LZ4_decompress_safe((const char*)in, out, (int)len, cap);
        char nm[32]; snprintf(nm, sizeof nm, "lz4/%d", cap);
        show(nm, r >= 0, (size_t)(r>0?r:0), (unsigned char*)out, cap);
        free(out);
    }
    for (int c = 0; c < 7; c++) {
        size_t cap = caps[c];
        void *out = malloc(cap);
        size_t r = ZSTD_decompress(out, cap, in, len);
        char nm[32]; snprintf(nm, sizeof nm, "zstd/%zu", cap);
        show(nm, !ZSTD_isError(r), r, (unsigned char*)out, (int)cap);
        free(out);
    }
    return 0;
}
