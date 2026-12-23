#ifndef FCITX5_AKAZA_ENGINE_H
#define FCITX5_AKAZA_ENGINE_H

#include <memory>
#include <string>
#include <vector>

#include <fcitx-utils/event.h>
#include <fcitx/action.h>
#include <fcitx/addonfactory.h>
#include <fcitx/addonmanager.h>
#include <fcitx/inputmethodengine.h>
#include <fcitx/instance.h>
#include <fcitx/menu.h>

#include "akaza.h"

class AkazaEngine final : public fcitx::InputMethodEngineV2 {
public:
    explicit AkazaEngine(fcitx::Instance *instance);

    void keyEvent(const fcitx::InputMethodEntry &entry,
                  fcitx::KeyEvent &event) override;
    void activate(const fcitx::InputMethodEntry &entry,
                  fcitx::InputContextEvent &event) override;
    void deactivate(const fcitx::InputMethodEntry &entry,
                    fcitx::InputContextEvent &event) override;
    void reset(const fcitx::InputMethodEntry &entry,
               fcitx::InputContextEvent &event) override;
    std::string subModeLabelImpl(const fcitx::InputMethodEntry &entry,
                                 fcitx::InputContext &ic) override;

    // 設定を保存したあとに akaza-conf が呼ぶ。`fcitx5-remote -r` では呼ばれない
    void reloadConfig() override;

    void commitCandidate(fcitx::InputContext *ic, size_t index);
    void updateInputMode(fcitx::InputContext *ic);

private:
    struct HostDeleter {
        void operator()(AkazaHost *host) const { akaza_free(host); }
    };

    void load();
    void setupMenu();
    void setupUserDictMenu();
    void setInputMode(fcitx::InputContext *ic, int mode);
    void updateUi(fcitx::InputContext *ic);
    void showStatus(fcitx::InputContext *ic);
    void pollUntilLoaded();

    fcitx::Instance *instance_;
    std::unique_ptr<AkazaHost, HostDeleter> host_;
    AkazaStatus status_ = AKAZA_FAILED;
    std::unique_ptr<fcitx::EventSourceTime> pollTimer_;

    fcitx::SimpleAction inputModeAction_;
    fcitx::Menu inputModeMenu_;
    std::vector<std::unique_ptr<fcitx::SimpleAction>> inputModeActions_;
    fcitx::SimpleAction userDictAction_;
    fcitx::Menu userDictMenu_;
    std::vector<std::unique_ptr<fcitx::SimpleAction>> userDictActions_;
    fcitx::SimpleAction settingsAction_;
};

class AkazaEngineFactory final : public fcitx::AddonFactory {
public:
    fcitx::AddonInstance *create(fcitx::AddonManager *manager) override {
        return new AkazaEngine(manager->instance());
    }
};

#endif
