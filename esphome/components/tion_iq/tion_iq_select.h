#pragma once

#include "esphome/core/defines.h"

#ifdef USE_ESP32
#ifdef USE_SELECT

#include "esphome/components/select/select.h"
#include "esphome/core/component.h"
#include "tion_iq.h"

namespace esphome {
namespace tion_iq {

class TionIqLightSoundSelect : public select::Select, public Parented<TionIqComponent> {
 protected:
  void control(size_t index) override {
    const char *opt = this->option_at(index);
    if (opt == nullptr)
      return;
    auto mode = proto::LightAndSoundMode::from_label(opt);
    if (!mode.has_value())
      return;
    proto::ControlPatch patch;
    patch.light_and_sound = *mode;
    this->parent_->enqueue_control(patch);
  }
};

}  // namespace tion_iq
}  // namespace esphome

#endif  // USE_SELECT
#endif  // USE_ESP32
