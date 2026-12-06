#pragma once

#include "esphome/core/defines.h"

#ifdef USE_ESP32
#ifdef USE_SWITCH

#include "esphome/components/switch/switch.h"
#include "esphome/core/component.h"
#include "tion_iq.h"

namespace esphome {
namespace tion_iq {

class TionIqChildLockSwitch : public switch_::Switch, public Parented<TionIqComponent> {
 protected:
  void write_state(bool state) override {
    proto::ControlPatch patch;
    patch.locked = state;
    this->parent_->enqueue_control(patch);
  }
};

}  // namespace tion_iq
}  // namespace esphome

#endif  // USE_SWITCH
#endif  // USE_ESP32
