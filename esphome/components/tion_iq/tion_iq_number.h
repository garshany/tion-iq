#pragma once

#include "esphome/core/defines.h"

#ifdef USE_ESP32
#ifdef USE_NUMBER

#include <cmath>
#include "esphome/components/number/number.h"
#include "esphome/core/component.h"
#include "tion_iq.h"

namespace esphome {
namespace tion_iq {

class TionIqOffTimerNumber : public number::Number, public Parented<TionIqComponent> {
 protected:
  void control(float value) override {
    if (!std::isfinite(value))
      return;
    const long rounded = std::lround(value);
    if (rounded < 0 || rounded > 24)
      return;
    proto::ControlPatch patch;
    patch.timer_hours = static_cast<uint8_t>(rounded);
    this->parent_->enqueue_control(patch);
  }
};

}  // namespace tion_iq
}  // namespace esphome

#endif  // USE_NUMBER
#endif  // USE_ESP32
