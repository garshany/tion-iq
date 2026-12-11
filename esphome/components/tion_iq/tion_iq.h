#pragma once

#include "esphome/core/component.h"
#include "esphome/core/defines.h"

#ifdef USE_ESP32

#include "esphome/components/ble_client/ble_client.h"
#include "esphome/components/esp32_ble_tracker/esp32_ble_tracker.h"

#ifdef USE_FAN
#include "esphome/components/fan/fan.h"
#endif
#ifdef USE_SENSOR
#include "esphome/components/sensor/sensor.h"
#endif
#ifdef USE_BINARY_SENSOR
#include "esphome/components/binary_sensor/binary_sensor.h"
#endif
#ifdef USE_TEXT_SENSOR
#include "esphome/components/text_sensor/text_sensor.h"
#endif
#ifdef USE_SWITCH
#include "esphome/components/switch/switch.h"
#endif
#ifdef USE_SELECT
#include "esphome/components/select/select.h"
#endif
#ifdef USE_NUMBER
#include "esphome/components/number/number.h"
#endif

#include "tion_iq_protocol.h"

namespace esphome {
namespace tion_iq {

class TionIqComponent : public PollingComponent, public ble_client::BLEClientNode {
 public:
  void setup() override;
  void update() override;
  void dump_config() override;
  float get_setup_priority() const override { return setup_priority::DATA; }

  void gattc_event_handler(esp_gattc_cb_event_t event, esp_gatt_if_t gattc_if,
                           esp_ble_gattc_cb_param_t *param) override;

  void set_is_iq400(bool v) { this->is_iq400_ = v; }
  void set_persistent_connection(bool v) { this->persistent_connection_ = v; }
  void set_batch_timeout(uint32_t ms) { this->batch_timeout_ms_ = ms; }
  void set_filter_remind_days(uint32_t days) { this->filter_remind_days_ = days; }

  void enqueue_control(const proto::ControlPatch &patch);

  template<typename F> void add_on_state_callback(F &&cb) { this->state_callbacks_.add(std::forward<F>(cb)); }

#ifdef USE_FAN
  void set_fan(fan::Fan *fan) { this->fan_ = fan; }
#endif
#ifdef USE_SENSOR
  void set_pm25_sensor(sensor::Sensor *s) { this->pm25_sensor_ = s; }
  void set_filter_days_left_sensor(sensor::Sensor *s) { this->filter_days_left_sensor_ = s; }
  void set_filter_percent_sensor(sensor::Sensor *s) { this->filter_percent_sensor_ = s; }
  void set_operating_time_sensor(sensor::Sensor *s) { this->operating_time_sensor_ = s; }
  void set_voc_sensor(sensor::Sensor *s) { this->voc_sensor_ = s; }
#endif
#ifdef USE_BINARY_SENSOR
  void set_filter_replacement_binary_sensor(binary_sensor::BinarySensor *s) {
    this->filter_replacement_binary_sensor_ = s;
  }
  void set_biosafety_binary_sensor(binary_sensor::BinarySensor *s) { this->biosafety_binary_sensor_ = s; }
#endif
#ifdef USE_TEXT_SENSOR
  void set_air_quality_text_sensor(text_sensor::TextSensor *s) { this->air_quality_text_sensor_ = s; }
  void set_firmware_version_text_sensor(text_sensor::TextSensor *s) { this->firmware_version_text_sensor_ = s; }
#endif
#ifdef USE_SWITCH
  void set_child_lock_switch(switch_::Switch *s) { this->child_lock_switch_ = s; }
#endif
#ifdef USE_SELECT
  void set_light_sound_select(select::Select *s) { this->light_sound_select_ = s; }
#endif
#ifdef USE_NUMBER
  void set_off_timer_number(number::Number *n) { this->off_timer_number_ = n; }
#endif

 protected:
  enum class Stage : uint8_t {
    IDLE,
    WAIT_DEV_INFO,
    WAIT_POLL,
    WAIT_POLL_BEFORE_SET,
    SEND_WAKE,
    POLL_AFTER_WAKE,
    WAIT_SET_ACK,
    WAIT_CONFIRM,
  };

  void ensure_connected_();
  void arm_op_timeout_();
  void requeue_active_patch_();
  void retry_pending_();
  void finish_cycle_if_idle_();
  void process_next_action_();
  void flush_control_();
  void begin_control_flow_();
  void send_state_req_(Stage next_stage);
  void send_dev_info_req_();
  void apply_control_against_state_(const proto::IqState &current, const proto::ControlPatch &patch, Stage ack_stage);
  bool send_ble_packets_(const std::vector<proto::BlePacket> &packets, size_t start_idx = 0);
  void next_ids_(uint32_t &req_id, uint32_t &cmd_id, uint8_t &rand_byte);
  void handle_frame_(const proto::DecodedFrame &frame);
  void publish_entities_(const proto::IqState &st);
  void reset_ble_transaction_(bool cancel_batch, bool requeue_active = false);

  bool is_iq400_{false};
  bool persistent_connection_{false};
  uint32_t batch_timeout_ms_{150};
  uint32_t filter_remind_days_{5};

  Stage stage_{Stage::IDLE};
  bool notify_enabled_{false};
  bool dev_info_queried_{false};
  bool poll_requested_{false};
  bool has_pending_patch_{false};
  proto::ControlPatch pending_patch_{};
  proto::ControlPatch active_patch_{};

  uint16_t tx_handle_{0};
  uint16_t rx_handle_{0};
  proto::BlePacketAssembler assembler_{};

  uint32_t seq_counter_{0};
  uint32_t last_cmd_id_{0};

  bool has_state_{false};
  proto::IqState last_state_{};
  std::optional<uint16_t> held_pm25_{};
  CallbackManager<void(const proto::IqState &)> state_callbacks_{};

#ifdef USE_FAN
  fan::Fan *fan_{nullptr};
#endif
#ifdef USE_SENSOR
  sensor::Sensor *pm25_sensor_{nullptr};
  sensor::Sensor *filter_days_left_sensor_{nullptr};
  sensor::Sensor *filter_percent_sensor_{nullptr};
  sensor::Sensor *operating_time_sensor_{nullptr};
  sensor::Sensor *voc_sensor_{nullptr};
#endif
#ifdef USE_BINARY_SENSOR
  binary_sensor::BinarySensor *filter_replacement_binary_sensor_{nullptr};
  binary_sensor::BinarySensor *biosafety_binary_sensor_{nullptr};
#endif
#ifdef USE_TEXT_SENSOR
  text_sensor::TextSensor *air_quality_text_sensor_{nullptr};
  text_sensor::TextSensor *firmware_version_text_sensor_{nullptr};
#endif
#ifdef USE_SWITCH
  switch_::Switch *child_lock_switch_{nullptr};
#endif
#ifdef USE_SELECT
  select::Select *light_sound_select_{nullptr};
#endif
#ifdef USE_NUMBER
  number::Number *off_timer_number_{nullptr};
#endif
};

}  // namespace tion_iq
}  // namespace esphome

#endif  // USE_ESP32
