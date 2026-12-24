// src/ffi.rs の C API。変更するときは両方を合わせること。
#ifndef FCITX5_AKAZA_AKAZA_H
#define FCITX5_AKAZA_AKAZA_H

#include <cstddef>
#include <cstdint>

extern "C" {

struct AkazaHost;

enum AkazaStatus { AKAZA_LOADING = 0, AKAZA_READY = 1, AKAZA_FAILED = 2 };

enum AkazaInputMode {
    AKAZA_MODE_NONE = -1,
    AKAZA_MODE_ALNUM = 0,
    AKAZA_MODE_HIRAGANA = 1,
    AKAZA_MODE_KATAKANA = 2,
    AKAZA_MODE_HALFWIDTH_KATAKANA = 3,
    AKAZA_MODE_FULLWIDTH_ALNUM = 4,
};

// 文字列は UTF-8 で、関数から戻るまで有効。空なら表示しない。
struct AkazaUi {
    void *context;
    // 確定した内容を学習してほしくない入力欄か
    bool isPrivate;
    void (*commitText)(void *context, const char *text);
    void (*updatePreedit)(void *context, const char *text);
    void (*updateAuxiliaryText)(void *context, const char *text);
    void (*updateCandidates)(void *context, const char *const *candidates,
                             size_t size, size_t pageSize, size_t cursor);
    void (*updateInputMode)(void *context);
};

AkazaHost *akaza_new(uint32_t (*keysymFromName)(const char *name),
                     const char *cacheBuilder);
void akaza_free(AkazaHost *host);
AkazaStatus akaza_poll(AkazaHost *host);
bool akaza_press_key(AkazaHost *host, const AkazaUi *ui, uint32_t keysym,
                     uint32_t states);
void akaza_commit_candidate(AkazaHost *host, const AkazaUi *ui, size_t index);
void akaza_commit(AkazaHost *host, const AkazaUi *ui);
void akaza_reset(AkazaHost *host, const AkazaUi *ui);
int32_t akaza_input_mode(AkazaHost *host);
void akaza_set_input_mode(AkazaHost *host, const AkazaUi *ui, int32_t mode);
void akaza_user_dicts(const AkazaHost *host, void *context,
                      void (*callback)(void *context, const char *path));
}

#endif
