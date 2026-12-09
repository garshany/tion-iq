#pragma once

#include "esphome/core/defines.h"

#ifdef USE_ESP32
#ifdef USE_BUTTON

#include "esphome/components/button/button.h"
#include "esphome/core/component.h"
#include "tion_iq.h"

namespace esphome {
namespace tion_iq {

class TionIqResetFilterButton : public button::Button, public Parented<TionIqComponent> {
 protected:
  void press_action() override {
    proto::ControlPatch patch;
    patch.reset_filter = true;
    this->parent_->enqueue_control(patch);
  }
};

}  // namespace tion_iq
}  // namespace esphome

#endif  // USE_BUTTON
#endif  // USE_ESP32
