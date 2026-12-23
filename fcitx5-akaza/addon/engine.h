#ifndef FCITX5_AKAZA_ENGINE_H
#define FCITX5_AKAZA_ENGINE_H

#include <memory>
#include <string>

#include <fcitx-utils/event.h>
#include <fcitx/addonfactory.h>
#include <fcitx/addonmanager.h>
#include <fcitx/inputmethodengine.h>
#include <fcitx/instance.h>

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

    void commitCandidate(fcitx::InputContext *ic, size_t index);

private:
    struct HostDeleter {
        void operator()(AkazaHost *host) const { akaza_free(host); }
    };

    void updateUi(fcitx::InputContext *ic);
    void showStatus(fcitx::InputContext *ic);
    void pollUntilLoaded();

    fcitx::Instance *instance_;
    std::unique_ptr<AkazaHost, HostDeleter> host_;
    AkazaStatus status_ = AKAZA_FAILED;
    std::unique_ptr<fcitx::EventSourceTime> pollTimer_;
};

class AkazaEngineFactory final : public fcitx::AddonFactory {
public:
    fcitx::AddonInstance *create(fcitx::AddonManager *manager) override {
        return new AkazaEngine(manager->instance());
    }
};

#endif
