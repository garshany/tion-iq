#pragma once

#include "esphome/core/defines.h"

#ifdef USE_ESP32
#ifdef USE_FAN

#include "esphome/components/fan/fan.h"
#include "esphome/core/component.h"
#include "tion_iq.h"

namespace esphome {
namespace tion_iq {

class TionIqFan : public fan::Fan, public Component, public Parented<TionIqComponent> {
 public:
  void setup() override {
    this->set_supported_preset_modes({"manual", "auto", "night"});
    this->parent_->add_on_state_callback([this](const proto::IqState &st) {
      bool changed = false;
      if (this->state != st.power) {
        this->state = st.power;
        changed = true;
      }
      if (this->speed != st.fan_speed) {
        this->speed = st.fan_speed;
        changed = true;
      }
      const char *preset = proto::work_mode_str(st.work_mode);
      if (!this->has_preset_mode() || this->get_preset_mode() != preset) {
        this->set_preset_mode_(preset);
        changed = true;
      }
      if (changed || !this->has_state_) {
        this->has_state_ = true;
        this->publish_state();
      }
    });
  }

  fan::FanTraits get_traits() override {
    fan::FanTraits traits;
    traits.set_speed(true);
    traits.set_supported_speed_count(6);
    this->wire_preset_modes_(traits);
    return traits;
  }

  void dump_config() override { LOG_FAN("", "Tion IQ Fan", this); }

 protected:
  void control(const fan::FanCall &call) override {
    proto::ControlPatch patch;
    if (call.get_state().has_value()) {
      patch.power = *call.get_state();
    }
    if (call.get_speed().has_value()) {
      const int sp = *call.get_speed();
      if (sp <= 0) {
        patch.power = false;
      } else {
        patch.power = true;
        patch.fan_speed = static_cast<uint8_t>(std::clamp(sp, 1, 6));
      }
    }
    if (call.has_preset_mode()) {
      const char *p = call.get_preset_mode();
      if (std::strcmp(p, "auto") == 0) {
        patch.mode = proto::WorkMode::AUTO;
      } else if (std::strcmp(p, "night") == 0) {
        patch.mode = proto::WorkMode::NIGHT;
      } else if (std::strcmp(p, "manual") == 0) {
        patch.mode = proto::WorkMode::MANUAL;
      }
    }
    if (!patch.is_empty()) {
      this->parent_->enqueue_control(patch);
    }
  }

  bool has_state_{false};
  static constexpr const char *TAG = "tion_iq.fan";
};

}  // namespace tion_iq
}  // namespace esphome

#endif  // USE_FAN
#endif  // USE_ESP32
