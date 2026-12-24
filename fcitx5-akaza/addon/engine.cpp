#include "engine.h"

#include <fcitx-utils/capabilityflags.h>
#include <fcitx-utils/key.h>
#include <fcitx-utils/fs.h>
#include <fcitx-utils/log.h>
#include <fcitx-utils/misc.h>
#include <fcitx/candidatelist.h>
#include <fcitx/inputcontext.h>
#include <fcitx/inputcontextmanager.h>
#include <fcitx/inputpanel.h>
#include <fcitx/statusarea.h>
#include <fcitx/text.h>
#include <fcitx/userinterface.h>

namespace {

constexpr uint64_t POLL_INTERVAL_USEC = 100000;

struct InputMode {
    AkazaInputMode mode;
    const char *symbol;
    const char *label;
};

// メニューに並べる順
constexpr InputMode INPUT_MODES[] = {
    {AKAZA_MODE_HIRAGANA, "あ", "ひらがな"},
    {AKAZA_MODE_KATAKANA, "ア", "カタカナ"},
    {AKAZA_MODE_HALFWIDTH_KATAKANA, "ｱ", "半角カタカナ"},
    {AKAZA_MODE_FULLWIDTH_ALNUM, "Ａ", "全角英数"},
    {AKAZA_MODE_ALNUM, "A", "半角英数"},
};

// 読み込みが終わるまでは nullptr
const InputMode *currentInputMode(AkazaHost *host) {
    if (host) {
        const auto current = akaza_input_mode(host);
        for (const auto &it : INPUT_MODES) {
            if (it.mode == current) {
                return &it;
            }
        }
    }
    return nullptr;
}

uint32_t keysymFromName(const char *name) {
    // 知らない名前には FcitxKey_None (0) が返る
    return fcitx::Key::keySymFromString(name);
}

class AkazaCandidate final : public fcitx::CandidateWord {
public:
    AkazaCandidate(AkazaEngine *engine, const char *text, size_t index)
        : fcitx::CandidateWord(fcitx::Text(text)), engine_(engine),
          index_(index) {}

    void select(fcitx::InputContext *ic) const override {
        // 確定すると候補の一覧ごとこのオブジェクトが消えるので、ここから先で
        // メンバーに触らないこと
        engine_->commitCandidate(ic, index_);
    }

private:
    AkazaEngine *engine_;
    size_t index_;
};

// Rust からの出力を InputContext に反映する。Rust を呼び出す間だけ使う。
class Ui {
public:
    Ui(AkazaEngine *engine, fcitx::InputContext *ic)
        : engine_(engine), ic_(ic) {
        ui_.context = this;
        // パスワード欄でも、利用者の設定によっては入力メソッドが有効になる
        ui_.isPrivate = ic->capabilityFlags().testAny(
            fcitx::CapabilityFlag::PasswordOrSensitive);
        ui_.commitText = [](void *context, const char *text) {
            self(context)->ic_->commitString(text);
        };
        ui_.updatePreedit = [](void *context, const char *text) {
            self(context)->updatePreedit(text);
        };
        ui_.updateAuxiliaryText = [](void *context, const char *text) {
            self(context)->ic_->inputPanel().setAuxUp(fcitx::Text(text));
        };
        ui_.updateCandidates = [](void *context, const char *const *candidates,
                                  size_t size, size_t pageSize, size_t cursor) {
            self(context)->updateCandidates(candidates, size, pageSize, cursor);
        };
        ui_.updateInputMode = [](void *context) {
            self(context)->modeChanged_ = true;
        };
    }
    Ui(const Ui &) = delete;

    // 切り替えは Rust から戻ったあとに反映されるので、最後に表示を更新する
    ~Ui() {
        if (modeChanged_) {
            engine_->updateInputMode(ic_);
        }
    }

    const AkazaUi *get() const { return &ui_; }

private:
    static Ui *self(void *context) { return static_cast<Ui *>(context); }

    void updatePreedit(const char *text) {
        fcitx::Text preedit(text, fcitx::TextFormatFlag::Underline);
        preedit.setCursor(preedit.textLength());
        if (ic_->capabilityFlags().test(fcitx::CapabilityFlag::Preedit)) {
            ic_->inputPanel().setClientPreedit(preedit);
        } else {
            ic_->inputPanel().setPreedit(preedit);
        }
    }

    void updateCandidates(const char *const *candidates, size_t size,
                          size_t pageSize, size_t cursor) {
        if (size == 0) {
            ic_->inputPanel().setCandidateList(nullptr);
            return;
        }
        auto list = std::make_unique<fcitx::CommonCandidateList>();
        list->setPageSize(static_cast<int>(pageSize));
        // 候補を選ぶキーはキーマップの数字キーと同じ
        list->setLabels({"1 ", "2 ", "3 ", "4 ", "5 ", "6 ", "7 ", "8 ", "9 ",
                         "0 "});
        list->setLayoutHint(fcitx::CandidateLayoutHint::Vertical);
        for (size_t i = 0; i < size; i++) {
            list->append<AkazaCandidate>(engine_, candidates[i], i);
        }
        list->setPage(static_cast<int>(cursor / pageSize));
        list->setGlobalCursorIndex(static_cast<int>(cursor));
        ic_->inputPanel().setCandidateList(std::move(list));
    }

    AkazaEngine *engine_;
    fcitx::InputContext *ic_;
    AkazaUi ui_;
    bool modeChanged_ = false;
};

} // namespace

AkazaEngine::AkazaEngine(fcitx::Instance *instance) : instance_(instance) {
    setupMenu();
    load();
}

void AkazaEngine::load() {
    // 古い方が学習データを保存し終えてから、新しい方で読む
    host_.reset();
    host_.reset(akaza_new(keysymFromName, AKAZA_CACHE_BUILDER));
    status_ = host_ ? akaza_poll(host_.get()) : AKAZA_FAILED;
    pollTimer_.reset();
    if (status_ == AKAZA_LOADING) {
        pollUntilLoaded();
    }
    setupUserDictMenu();
}

void AkazaEngine::reloadConfig() {
    auto *ic = instance_->inputContextManager().lastFocusedInputContext();
    const bool active =
        ic && ic->hasFocus() && instance_->inputMethodEngine(ic) == this;
    if (active) {
        ic->inputPanel().reset();
    }
    load();
    if (active) {
        showStatus(ic);
        updateInputMode(ic);
    }
}

void AkazaEngine::setupMenu() {
    auto &ui = instance_->userInterfaceManager();

    inputModeAction_.setLongText("入力モード");
    inputModeAction_.registerAction("akaza-input-mode", &ui);
    for (const auto &it : INPUT_MODES) {
        auto action = std::make_unique<fcitx::SimpleAction>();
        action->setShortText(it.label);
        action->setCheckable(true);
        action->connect<fcitx::SimpleAction::Activated>(
            [this, mode = it.mode](fcitx::InputContext *ic) {
                setInputMode(ic, mode);
            });
        action->registerAction("akaza-input-mode-" + std::to_string(it.mode),
                               &ui);
        inputModeMenu_.addAction(action.get());
        inputModeActions_.push_back(std::move(action));
    }
    inputModeAction_.setMenu(&inputModeMenu_);

    userDictAction_.setShortText("ユーザー辞書");
    userDictAction_.registerAction("akaza-user-dict", &ui);
    userDictAction_.setMenu(&userDictMenu_);

    settingsAction_.setShortText("Akaza の設定");
    settingsAction_.connect<fcitx::SimpleAction::Activated>(
        [](fcitx::InputContext *) {
            fcitx::startProcess({"akaza-conf", "--fcitx5"});
        });
    settingsAction_.registerAction("akaza-settings", &ui);
}

void AkazaEngine::setupUserDictMenu() {
    for (const auto &action : userDictActions_) {
        userDictMenu_.removeAction(action.get());
    }
    userDictActions_.clear();
    if (!host_) {
        return;
    }
    std::vector<std::string> paths;
    akaza_user_dicts(host_.get(), &paths, [](void *context, const char *path) {
        static_cast<std::vector<std::string> *>(context)->emplace_back(path);
    });
    for (const auto &path : paths) {
        auto action = std::make_unique<fcitx::SimpleAction>();
        action->setShortText(fcitx::fs::baseName(path));
        action->connect<fcitx::SimpleAction::Activated>(
            [path](fcitx::InputContext *) {
                // 辞書の編集画面に不具合があっても、fcitx5 を巻き込まない
                fcitx::startProcess({"akaza-dict", path});
            });
        action->registerAction(
            "akaza-user-dict-" + std::to_string(userDictActions_.size()),
            &instance_->userInterfaceManager());
        userDictMenu_.addAction(action.get());
        userDictActions_.push_back(std::move(action));
    }
}

void AkazaEngine::setInputMode(fcitx::InputContext *ic, int mode) {
    if (status_ != AKAZA_READY) {
        return;
    }
    {
        const Ui ui(this, ic);
        akaza_set_input_mode(host_.get(), ui.get(), mode);
    }
    updateUi(ic);
}

// メニューと、パネルに出る入力モードの表示を今の状態に合わせる
void AkazaEngine::updateInputMode(fcitx::InputContext *ic) {
    const auto *current = currentInputMode(host_.get());
    inputModeAction_.setShortText(
        current ? std::string(current->symbol) + " " + current->label
                : "入力モード");
    for (size_t i = 0; i < inputModeActions_.size(); i++) {
        inputModeActions_[i]->setChecked(&INPUT_MODES[i] == current);
        inputModeActions_[i]->update(ic);
    }
    inputModeAction_.update(ic);
    ic->updateUserInterface(fcitx::UserInterfaceComponent::StatusArea);
}

// 辞書キャッシュができるまで待つ間も、fcitx5 のイベントループは止めない
void AkazaEngine::pollUntilLoaded() {
    pollTimer_ = instance_->eventLoop().addTimeEvent(
        CLOCK_MONOTONIC, fcitx::now(CLOCK_MONOTONIC) + POLL_INTERVAL_USEC, 0,
        [this](fcitx::EventSourceTime *source, uint64_t) {
            status_ = akaza_poll(host_.get());
            if (status_ == AKAZA_LOADING) {
                source->setNextInterval(POLL_INTERVAL_USEC);
                source->setOneShot();
                return true;
            }
            auto *ic = instance_->inputContextManager().lastFocusedInputContext();
            if (ic && ic->hasFocus() && instance_->inputMethodEngine(ic) == this) {
                showStatus(ic);
                updateInputMode(ic);
            }
            return true;
        });
}

void AkazaEngine::keyEvent(const fcitx::InputMethodEntry &,
                           fcitx::KeyEvent &event) {
    if (event.isRelease()) {
        return;
    }
    auto *ic = event.inputContext();
    if (status_ != AKAZA_READY) {
        // 切り替えた直後の表示は、fcitx5 が出す入力メソッド名で上書きされる
        if (status_ == AKAZA_LOADING) {
            showStatus(ic);
        }
        return;
    }
    const auto key = event.rawKey();
    const Ui ui(this, ic);
    if (akaza_press_key(host_.get(), ui.get(), key.sym(), key.states())) {
        event.filterAndAccept();
    }
    updateUi(ic);
}

void AkazaEngine::activate(const fcitx::InputMethodEntry &,
                           fcitx::InputContextEvent &event) {
    auto *ic = event.inputContext();
    // この欄は、activate の前に fcitx5 が空にする
    for (auto *action :
         {&inputModeAction_, &userDictAction_, &settingsAction_}) {
        ic->statusArea().addAction(fcitx::StatusGroup::InputMethod, action);
    }
    updateInputMode(ic);
    // 入力中にアプリケーションが終わると deactivate が呼ばれないので、前の入力欄の
    // 内容が残っていることがある
    if (status_ == AKAZA_READY) {
        const Ui ui(this, ic);
        akaza_reset(host_.get(), ui.get());
    }
    showStatus(ic);
}

void AkazaEngine::deactivate(const fcitx::InputMethodEntry &entry,
                             fcitx::InputContextEvent &event) {
    // ほかの入力メソッドに切り替えたときは、入力中の内容を残す。
    // フォーカスが外れたときの扱いは、アプリケーションに応じて fcitx5 が決める。
    if (status_ == AKAZA_READY &&
        event.type() == fcitx::EventType::InputContextSwitchInputMethod) {
        const Ui ui(this, event.inputContext());
        akaza_commit(host_.get(), ui.get());
    }
    reset(entry, event);
}

void AkazaEngine::reset(const fcitx::InputMethodEntry &,
                        fcitx::InputContextEvent &event) {
    auto *ic = event.inputContext();
    if (status_ == AKAZA_READY) {
        const Ui ui(this, ic);
        akaza_reset(host_.get(), ui.get());
    }
    ic->inputPanel().reset();
    updateUi(ic);
}

std::string AkazaEngine::subModeLabelImpl(const fcitx::InputMethodEntry &,
                                          fcitx::InputContext &) {
    const auto *current = currentInputMode(host_.get());
    return current ? current->symbol : "";
}

void AkazaEngine::commitCandidate(fcitx::InputContext *ic, size_t index) {
    const Ui ui(this, ic);
    akaza_commit_candidate(host_.get(), ui.get(), index);
    updateUi(ic);
}

void AkazaEngine::updateUi(fcitx::InputContext *ic) {
    ic->updatePreedit();
    ic->updateUserInterface(fcitx::UserInterfaceComponent::InputPanel);
}

// 変換を始められないときに、その理由を示す
void AkazaEngine::showStatus(fcitx::InputContext *ic) {
    const char *message = "";
    if (status_ == AKAZA_LOADING) {
        message = "Akaza: 辞書を準備中…";
    } else if (status_ == AKAZA_FAILED) {
        message = "Akaza: 起動できませんでした（詳細は fcitx5 のログ）";
    }
    ic->inputPanel().setAuxUp(fcitx::Text(message));
    updateUi(ic);
}

FCITX_ADDON_FACTORY(AkazaEngineFactory);
