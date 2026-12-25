/* Alstroemeria native extension ABI, version 1 (SPEC §18.1). MIT licence.
 *
 * A native extension is a normal JS extension plus a dynamic library exporting the five `alst_native_*`
 * functions below. All text is UTF-8 JSON. A buffer is freed by the side that made it: free what the host
 * returned with host->free, and let the host free what you returned through alst_native_free. */
#ifndef ALSTROEMERIA_H
#define ALSTROEMERIA_H
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct { uint8_t *ptr; size_t len; size_t cap; } AlstBuf;

typedef struct {
  uint32_t abi;                                   /* 1 */
  void *ctx;                                      /* pass back to every callback */
  /* An alst.* host-API method; returns {"result": ...} or {"error": {"code", "message"}}. Checked against
   * the extension's permissions. UI methods (ui.*) and native.* are refused. */
  AlstBuf (*call)(void *ctx, const uint8_t *method, size_t mlen, const uint8_t *json, size_t jlen);
  /* Decode media to mono f32 little-endian samples at `rate` Hz. Needs media:read. ptr == NULL on failure
   * (the reason is logged). At most 15 minutes per call. */
  AlstBuf (*pcm)(void *ctx, const uint8_t *hash, size_t hlen, uint64_t from_ms, uint64_t to_ms, uint32_t rate);
  void (*progress)(void *ctx, uint64_t job, float fraction, const uint8_t *msg, size_t mlen);
  void (*log)(void *ctx, uint32_t level, const uint8_t *msg, size_t mlen);  /* 0 debug .. 3 error */
  void (*free)(void *ctx, AlstBuf buf);
} AlstHost;

uint32_t alst_native_abi(void);                   /* returns 1 */
/* cfg: {"id", "version", "dataDir", "extDir", "platform"}; return 0 for ok. `host` stays valid until shutdown. */
int32_t  alst_native_init(const AlstHost *host, const uint8_t *cfg, size_t len);
/* Returns {"result": ...} or {"error": {"code", "message"}}. May run on a thread of the host's choosing. */
AlstBuf  alst_native_call(uint64_t job, const uint8_t *method, size_t mlen, const uint8_t *input, size_t ilen);
void     alst_native_cancel(uint64_t job);        /* ask a running call to stop soon */
void     alst_native_free(AlstBuf buf);           /* free a buffer returned by alst_native_call */
void     alst_native_shutdown(void);

#ifdef __cplusplus
}
#endif
#endif
