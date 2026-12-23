#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

bool kx_composition_key(uint32_t vk, bool ctrl, bool alt);
bool kx_temporary_english(uint32_t vk, bool shift, bool caps, bool shift_symbols);

// Generic borrowed callback sinks (memory is valid only during the callback).
typedef void (*KxUtf16Sink)(void* ctx, const uint16_t* data, size_t len);
typedef void (*KxBytesSink)(void* ctx, const uint8_t* data, size_t len);
typedef void (*KxU32SliceSink)(void* ctx, const uint32_t* data, size_t len);

typedef struct KxUtf16Slice {
  const uint16_t* data;
  size_t len;
} KxUtf16Slice;

// ---------------------------------------------------------------------------
// 1. Candidate style rules (replaces candidate_style_ffi.rs)
// ---------------------------------------------------------------------------
uint32_t srf_candidate_page_size(const uint8_t* data, size_t len);
bool srf_candidate_horizontal(const uint8_t* data, size_t len);

// ---------------------------------------------------------------------------
// 2. INI document parser (UTF-8 / UTF-16LE / UTF-16BE / GBK fallback)
// ---------------------------------------------------------------------------
typedef struct KxIniDoc KxIniDoc;

KxIniDoc* kx_tip_ini_load(const uint16_t* path, size_t path_len);
KxIniDoc* kx_tip_ini_parse_bytes(const uint8_t* bytes, size_t len);
void kx_tip_ini_free(KxIniDoc* doc);

bool kx_tip_ini_get(const KxIniDoc* doc, const uint16_t* section, size_t section_len,
                    const uint16_t* key, size_t key_len, KxUtf16Sink sink, void* ctx);
size_t kx_tip_ini_section_count(const KxIniDoc* doc);
bool kx_tip_ini_section_name(const KxIniDoc* doc, size_t index, KxUtf16Sink sink, void* ctx);
bool kx_tip_ini_read_value_from_file(const uint16_t* path, size_t path_len, const uint16_t* section,
                                     size_t section_len, const uint16_t* key, size_t key_len,
                                     KxUtf16Sink sink, void* ctx);

// ---------------------------------------------------------------------------
// 3. Skin path validation & JSON / YAML loader
// ---------------------------------------------------------------------------
// Color sentinel: 0xFFFFFFFFu == CLR_INVALID (unset).
// Int sentinel: -1 (unset).
// Tri-state bool: -1 = unset, 0 = false, 1 = true.
// Material enum: -1 = unset, 0 = Auto, 1 = Solid, 2 = Gradient, 3 = Mist.
// Layout enum: -1 = unset, 0 = Classic, 1 = Compact, 2 = Card.
// Selected indicator enum: -1 = unset, 0 = left_bar, 1 = bottom_bar, 2 = outline, 3 = none.
typedef struct KxSkinData {
  // Colors (RGB packed as Windows COLORREF 0x00BBGGRR, or 0xFFFFFFFFu when unset)
  uint32_t window_bg;
  uint32_t window_bg_to;
  uint32_t header_bg;
  uint32_t header_bg_to;
  uint32_t border;
  uint32_t divider;
  uint32_t text;
  uint32_t muted_text;
  uint32_t badge_bg;
  uint32_t badge_border;
  uint32_t badge_text;
  uint32_t hover_bg;
  uint32_t hover_text;
  uint32_t hover_border;
  uint32_t item_bg;
  uint32_t item_border;
  uint32_t selected_bg;
  uint32_t selected_border;
  uint32_t pressed_bg;
  uint32_t pressed_border;
  uint32_t selected_text;
  uint32_t selected_muted_text;
  uint32_t chip_bg;
  uint32_t chip_border;
  uint32_t chip_text;
  uint32_t chip_active_bg;
  uint32_t chip_active_border;
  uint32_t chip_active_text;
  uint32_t selected_outline;

  // High-level style overrides
  int32_t material;
  int32_t layout;
  int32_t font_size;

  // Selection accent / opacity / shadow / animation
  int32_t selected_accent_width;
  float selected_ring_opacity;
  uint8_t has_selected_ring_opacity;
  int8_t selected_indicator;
  float border_opacity;
  uint8_t has_border_opacity;
  float divider_opacity;
  uint8_t has_divider_opacity;
  float shadow_opacity;
  uint8_t has_shadow_opacity;
  int32_t shadow_size;
  int8_t shadow_enabled;
  int8_t animations_enabled;

  int32_t show_animation_ms;
  int32_t selection_animation_ms;
  int32_t hover_animation_ms;
  int32_t press_animation_ms;
  int32_t page_animation_ms;

  // Font weights & corner radii
  int32_t font_weight;
  int32_t selected_font_weight;
  int32_t label_font_weight;
  int32_t chip_font_weight;
  int32_t corner_radius;
  int32_t header_corner_radius;
  int32_t row_corner_radius;
  int32_t badge_corner_radius;

  // Layout metrics
  int32_t outer_pad_x;
  int32_t outer_pad_y;
  int32_t header_pad_x;
  int32_t header_pad_y;
  int32_t header_gap;
  int32_t item_gap;
  int32_t item_pad_x;
  int32_t item_pad_y;
  int32_t label_width;
  int32_t label_gap;
  int32_t comment_gap;
  int32_t min_width;
  int32_t preferred_width;
  int32_t max_width;
  int32_t min_horizontal_card_width;
  int32_t max_horizontal_card_width;

  // Optional font_file (UTF-16 units without trailing NUL)
  uint16_t font_file[128];
  uint32_t font_file_len;
} KxSkinData;

bool kx_tip_is_allowed_local_skin_path(const uint16_t* path, size_t path_len);
bool kx_tip_load_skin(const uint16_t* skin_spec, size_t skin_spec_len, const uint16_t* config_dir,
                      size_t config_dir_len, const uint16_t* module_dir, size_t module_dir_len,
                      KxSkinData* out_skin);

// ---------------------------------------------------------------------------
// 4. Translation JSON codec (replaces translation_response.h & manual escaping)
// ---------------------------------------------------------------------------
typedef struct KxTranslationRequestParams {
  const uint16_t* request_id;
  size_t request_id_len;
  const uint16_t* text;
  size_t text_len;
  const uint16_t* target;
  size_t target_len;
  const uint16_t* origin;
  size_t origin_len;
  const uint16_t* result_action;
  size_t result_action_len;
  uint64_t target_hwnd;
  uint32_t target_process_id;
  uint64_t focus_generation;
  bool ephemeral;
  bool has_caret_rect;
  int32_t caret_left;
  int32_t caret_top;
  int32_t caret_right;
  int32_t caret_bottom;
} KxTranslationRequestParams;

bool kx_tip_translation_response_accepted(const uint8_t* resp, size_t resp_len,
                                          const uint8_t* expected_id, size_t expected_id_len,
                                          bool require_hy_mt);
void* kx_inline_new();
void kx_inline_cancel(const void* token);
void kx_inline_free(void* token);
void kx_inline_translate(const void* token, const uint16_t* text, size_t len, intptr_t hwnd,
                         const uint16_t* lang, size_t lang_len, KxUtf16Sink sink, void* ctx);
bool kx_tip_build_translation_request_json(const KxTranslationRequestParams* params,
                                           KxBytesSink sink, void* ctx);

// ---------------------------------------------------------------------------
// 5. Shared naming, SHA-256, capability token, and IPC v6 wire codec
// ---------------------------------------------------------------------------
uint64_t kx_tip_stable_path_hash(const uint16_t* path, size_t path_len);
bool kx_tip_engine_pipe_name(const uint16_t* install_root, size_t install_root_len,
                             bool is_app_container, KxUtf16Sink sink, void* ctx);
bool kx_tip_engine_mutex_name(const uint16_t* install_root, size_t install_root_len,
                              KxUtf16Sink sink, void* ctx);
bool kx_tip_sha256_file_hex(const uint16_t* path, size_t path_len, KxUtf16Sink sink, void* ctx,
                            KxUtf16Sink err_sink, void* err_ctx);

// Capability token helper (reads/creates DPAPI-protected engine_capability.dat).
bool kx_tip_capability_load_or_create(const uint16_t* local_app_data, size_t local_app_data_len,
                                      KxUtf16Sink sink, void* ctx, KxUtf16Sink err_sink,
                                      void* err_ctx);

// Wire framing header helpers (little-endian v6).
void kx_tip_wire_encode_request_header(uint16_t command, uint32_t payload_len,
                                       uint8_t out_header[12]);
bool kx_tip_wire_decode_response_header(const uint8_t header[16], uint16_t expected_command,
                                        uint32_t max_payload_bytes, int32_t* out_status,
                                        uint32_t* out_payload_len, KxUtf16Sink err_sink,
                                        void* err_ctx);
bool kx_tip_wire_decode_error_payload(const uint8_t* payload, size_t payload_len, KxUtf16Sink sink,
                                      void* ctx);

// Wire request payload encoders (capability-bearing commands read/zeroize token internally).
bool kx_tip_wire_encode_init(const uint16_t* lexicon_dir, size_t lexicon_dir_len, KxBytesSink sink,
                             void* ctx);
bool kx_tip_wire_encode_lookup(bool is_app_container, uint32_t mode_flags, const uint16_t* reading,
                               size_t reading_len, uint64_t request_id, bool full_result,
                               KxBytesSink sink, void* ctx, KxUtf16Sink err_sink, void* err_ctx);
bool kx_tip_wire_encode_learn(bool is_app_container, const uint16_t* reading, size_t reading_len,
                              const uint16_t* committed, size_t committed_len, uint32_t flags,
                              KxBytesSink sink, void* ctx, KxUtf16Sink err_sink, void* err_ctx);
bool kx_tip_wire_encode_syllable_bounds(const uint16_t* text, size_t text_len, KxBytesSink sink,
                                        void* ctx);
bool kx_tip_wire_encode_record_clipboard(bool is_app_container, const uint16_t* text,
                                         size_t text_len, KxBytesSink sink, void* ctx,
                                         KxUtf16Sink err_sink, void* err_ctx);
bool kx_tip_wire_encode_set_pin(bool is_app_container, bool pinned, const uint16_t* reading,
                                size_t reading_len, const uint16_t* committed, size_t committed_len,
                                KxBytesSink sink, void* ctx, KxUtf16Sink err_sink, void* err_ctx);
bool kx_tip_wire_encode_resolve_clipboard(bool is_app_container, const uint16_t* id, size_t id_len,
                                          KxBytesSink sink, void* ctx, KxUtf16Sink err_sink,
                                          void* err_ctx);
bool kx_tip_wire_encode_cap_only(bool is_app_container, KxBytesSink sink, void* ctx,
                                 KxUtf16Sink err_sink, void* err_ctx);
bool kx_tip_wire_encode_learn_correction(bool is_app_container, const uint16_t* raw, size_t raw_len,
                                         const uint16_t* corrected, size_t corrected_len,
                                         const uint16_t* committed, size_t committed_len,
                                         KxBytesSink sink, void* ctx, KxUtf16Sink err_sink,
                                         void* err_ctx);
bool kx_tip_wire_encode_learn_selection_feedback(bool is_app_container, const uint16_t* reading,
                                                 size_t reading_len, const uint16_t* committed,
                                                 size_t committed_len, uint32_t selected_idx,
                                                 uint32_t page, const KxUtf16Slice* skipped,
                                                 size_t skipped_count, KxBytesSink sink, void* ctx,
                                                 KxUtf16Sink err_sink, void* err_ctx);
bool kx_tip_wire_encode_candidate_action(bool is_app_container, uint32_t action,
                                         const uint16_t* reading, size_t reading_len,
                                         const uint16_t* phrase, size_t phrase_len,
                                         KxBytesSink sink, void* ctx, KxUtf16Sink err_sink,
                                         void* err_ctx);
bool kx_tip_wire_encode_cancel_lookup(uint64_t request_id, KxBytesSink sink, void* ctx);
bool kx_tip_wire_encode_learn_status(bool is_app_container, uint64_t completion_id,
                                     KxBytesSink sink, void* ctx, KxUtf16Sink err_sink,
                                     void* err_ctx);

// Compact lookup candidate row view bitflags (in KxCandidateRowView.meta_flags).
enum KxCandidateMetaBit {
  KX_META_NO_LEARN = 1u << 0,
  KX_META_CLIPBOARD_QUICK = 1u << 1,
  KX_META_PARTIAL_RESULT = 1u << 2,
  KX_META_CORRECTION = 1u << 3,
  KX_META_PINNED_EXACT = 1u << 4,
  KX_META_EXT_CANDIDATE = 1u << 5,
  KX_META_FORCE_VERTICAL = 1u << 6,
  KX_META_CLIPBOARD_PINNED = 1u << 7,
  KX_META_PREFIX_PLACEHOLDER = 1u << 8,
  KX_META_USER_CANDIDATE = 1u << 9,
};

typedef struct KxCandidateRowView {
  KxUtf16Slice text;
  KxUtf16Slice score;
  KxUtf16Slice display;
  KxUtf16Slice annotation;
  KxUtf16Slice corrected_reading;
  KxUtf16Slice user_source_label;
  KxUtf16Slice clipboard_id;
  KxUtf16Slice clipboard_source;
  KxUtf16Slice clipboard_time;
  KxUtf16Slice clipboard_type;
  KxUtf16Slice clipboard_filter;
  uint32_t clipboard_page;
  uint32_t clipboard_pages;
  uint32_t meta_flags;
} KxCandidateRowView;

typedef void (*KxCandidateRowSink)(void* ctx, const KxCandidateRowView* row);

typedef struct KxHealthView {
  uint32_t proto_ver;
  uint32_t loaded;
  uint32_t full_in_flight;
  KxUtf16Slice build_id;
  KxUtf16Slice helper_exe;
  KxUtf16Slice install_root;
  KxUtf16Slice loaded_lexicon;
  KxUtf16Slice pipe_name;
  KxUtf16Slice mutex_name;
  KxUtf16Slice lexicon_state;
  KxUtf16Slice target_lexicon;
  KxUtf16Slice model_hash;
  KxUtf16Slice cache_signature;
} KxHealthView;

typedef void (*KxHealthSink)(void* ctx, const KxHealthView* health);

bool kx_tip_wire_decode_lookup_response(const uint8_t* payload, size_t payload_len,
                                        bool* out_has_more, uint32_t* out_count,
                                        KxCandidateRowSink row_sink, void* row_ctx,
                                        KxUtf16Sink err_sink, void* err_ctx);
bool kx_tip_wire_decode_health_response(const uint8_t* payload, size_t payload_len,
                                        KxHealthSink sink, void* ctx);
bool kx_tip_wire_decode_syllable_bounds(const uint8_t* payload, size_t payload_len,
                                        KxU32SliceSink sink, void* ctx);
bool kx_tip_wire_decode_u64(const uint8_t* payload, size_t payload_len, uint64_t* out_value);
bool kx_tip_wire_decode_string(const uint8_t* payload, size_t payload_len, KxUtf16Sink sink,
                               void* ctx);

// ---------------------------------------------------------------------------
// 6. Local lookup cache (stores validated compact v6 frames)
// ---------------------------------------------------------------------------
void kx_tip_cache_set_expected_build_prefix(const uint16_t* prefix, size_t prefix_len);
void kx_tip_cache_clear(void);
void kx_tip_cache_prune_preserving_hot(void);
void kx_tip_cache_invalidate_reading(const uint16_t* reading, size_t reading_len);
void kx_tip_cache_set_signature(const uint16_t* signature, size_t signature_len);
bool kx_tip_cache_is_cacheable(const uint16_t* reading, size_t reading_len);
bool kx_tip_cache_put_frame(const uint16_t* reading, size_t reading_len, uint32_t mode_flags,
                            bool full_result, uint64_t now_ms, const uint8_t* frame,
                            size_t frame_len);
bool kx_tip_cache_get(const uint16_t* reading, size_t reading_len, uint32_t mode_flags,
                      bool full_result, bool allow_expired, uint64_t now_ms, bool* out_has_more,
                      uint32_t* out_count, KxCandidateRowSink row_sink, void* row_ctx);
void kx_tip_cache_hot_prewarm_readings(KxUtf16Sink sink, void* ctx);

#ifdef __cplusplus
}
#endif
