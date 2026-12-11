#include "tion_iq.h"

#ifdef USE_ESP32

#include <cmath>
#include "esphome/core/application.h"
#include "esphome/core/hal.h"
#include "esphome/core/log.h"
#include "esphome/core/version.h"

namespace esphome {
namespace tion_iq {

static const char *const TAG = "tion_iq";
static constexpr uint32_t BLE_OPERATION_TIMEOUT_MS = 25000;

#if ESPHOME_VERSION_CODE < VERSION_CODE(2025, 12, 0)
#define TION_ADDR_STR(client) (client)->address_str().c_str()
#else
#define TION_ADDR_STR(client) (client)->address_str()
#endif

void TionIqComponent::setup() {
  this->poll_requested_ = true;
  if (this->parent_ != nullptr) {
    this->parent_->set_enabled(true);
    this->arm_op_timeout_();
  }
}

void TionIqComponent::dump_config() {
  ESP_LOGCONFIG(TAG,
                "Tion IQ:\n"
                "  Model: %s\n"
                "  Persistent connection: %s\n"
                "  Batch timeout: %u ms\n"
                "  Filter replacement threshold: %u days",
                this->is_iq400_ ? "IQ 400" : "IQ 200", YESNO(this->persistent_connection_),
                this->batch_timeout_ms_, this->filter_remind_days_);
  LOG_UPDATE_INTERVAL(this);
}

void TionIqComponent::update() {
  this->poll_requested_ = true;
  if (this->notify_enabled_ && this->stage_ == Stage::IDLE) {
    this->arm_op_timeout_();
    this->process_next_action_();
  } else {
    this->ensure_connected_();
  }
}

void TionIqComponent::enqueue_control(const proto::ControlPatch &patch) {
  this->pending_patch_.merge(patch);
  this->has_pending_patch_ = true;
  this->cancel_timeout("batch");
  this->set_timeout("batch", this->batch_timeout_ms_, [this]() { this->flush_control_(); });
}

void TionIqComponent::flush_control_() {
  if (!this->has_pending_patch_)
    return;
  if (this->notify_enabled_ && this->stage_ == Stage::IDLE) {
    this->arm_op_timeout_();
    this->process_next_action_();
  } else {
    this->ensure_connected_();
  }
}

void TionIqComponent::ensure_connected_() {
  if (this->parent_ == nullptr)
    return;
  this->parent_->set_enabled(true);
  this->arm_op_timeout_();
}

void TionIqComponent::arm_op_timeout_() {
  if (this->parent_ == nullptr)
    return;
  this->cancel_timeout("op_timeout");
  this->set_timeout("op_timeout", BLE_OPERATION_TIMEOUT_MS, [this]() {
    if (!this->active_patch_.empty() || this->has_pending_patch_) {
      ESP_LOGW(TAG, "[%s] BLE operation timed out (stage=%u); dropping pending control command",
               TION_ADDR_STR(this->parent_), static_cast<unsigned>(this->stage_));
    } else {
      ESP_LOGW(TAG, "[%s] BLE operation timed out (stage=%u)", TION_ADDR_STR(this->parent_),
               static_cast<unsigned>(this->stage_));
    }
    this->poll_requested_ = false;
    this->has_pending_patch_ = false;
    this->pending_patch_.clear();
    this->active_patch_.clear();
    this->reset_ble_transaction_(false, false);
    this->finish_cycle_if_idle_();
  });
}

void TionIqComponent::requeue_active_patch_() {
  if (this->active_patch_.empty())
    return;
  auto merged = this->active_patch_;
  merged.merge(this->pending_patch_);
  this->pending_patch_ = merged;
  this->has_pending_patch_ = true;
  this->active_patch_.clear();
}

void TionIqComponent::retry_pending_() {
  if (this->has_pending_patch_ && this->notify_enabled_ && this->stage_ == Stage::IDLE) {
    this->process_next_action_();
  }
}

void TionIqComponent::finish_cycle_if_idle_() {
  if (this->stage_ != Stage::IDLE)
    return;
  if (this->has_pending_patch_ || this->poll_requested_)
    return;
  this->cancel_timeout("op_timeout");
  if (!this->persistent_connection_ && this->parent_ != nullptr) {
    ESP_LOGD(TAG, "[%s] Releasing BLE connection", TION_ADDR_STR(this->parent_));
    this->notify_enabled_ = false;
    this->parent_->set_enabled(false);
  }
}

void TionIqComponent::reset_ble_transaction_(bool cancel_batch, bool requeue_active) {
  this->cancel_timeout("wake");
  this->cancel_timeout("confirm");
  this->cancel_timeout("chunk");
  if (cancel_batch) {
    this->cancel_timeout("batch");
  }
  if (requeue_active) {
    this->requeue_active_patch_();
  }
  this->stage_ = Stage::IDLE;
  this->assembler_.reset();
}

void TionIqComponent::process_next_action_() {
  if (!this->notify_enabled_ || this->stage_ != Stage::IDLE)
    return;
  if (!this->dev_info_queried_) {
    this->send_dev_info_req_();
    return;
  }
  if (this->has_pending_patch_) {
    this->begin_control_flow_();
    return;
  }
  if (this->poll_requested_) {
    this->poll_requested_ = false;
    this->send_state_req_(Stage::WAIT_POLL);
    return;
  }
  this->finish_cycle_if_idle_();
}

void TionIqComponent::begin_control_flow_() {
  this->active_patch_ = this->pending_patch_;
  this->pending_patch_.clear();
  this->has_pending_patch_ = false;
  // Always read fresh state first before applying SET_PARAMS.
  this->send_state_req_(Stage::WAIT_POLL_BEFORE_SET);
}

void TionIqComponent::next_ids_(uint32_t &req_id, uint32_t &cmd_id, uint8_t &rand_byte) {
  const uint32_t seq = ++this->seq_counter_;
  uint64_t x = (static_cast<uint64_t>(millis()) << 20) ^ (static_cast<uint64_t>(seq) * 0x9E3779B97F4A7C15ULL);
  x ^= x >> 30;
  x *= 0xBF58476D1CE4E5B9ULL;
  x ^= x >> 27;
  req_id = static_cast<uint32_t>(x & 0x7FFFFFFFULL);
  if (req_id == 0)
    req_id = 1;

  uint64_t y = ((x << 17) | (x >> 47)) + 0x94D049BB133111EBULL;
  y ^= y >> 31;
  cmd_id = static_cast<uint32_t>(y & 0x7FFFFFFFULL);
  if (cmd_id == 0)
    cmd_id = 1;
  if (cmd_id == this->last_cmd_id_) {
    cmd_id = (cmd_id + 1U) & 0x7FFFFFFFU;
    if (cmd_id == 0)
      cmd_id = 1;
  }
  rand_byte = static_cast<uint8_t>((y >> 40) | 1U);
}

void TionIqComponent::send_dev_info_req_() {
  uint32_t req_id, cmd_id;
  uint8_t rand_b;
  this->next_ids_(req_id, cmd_id, rand_b);
  auto pkts = proto::build_dev_info_request(req_id, rand_b);
  this->stage_ = Stage::WAIT_DEV_INFO;
  if (!this->send_ble_packets_(pkts)) {
    this->reset_ble_transaction_(false);
  }
}

void TionIqComponent::send_state_req_(Stage next_stage) {
  uint32_t req_id, cmd_id;
  uint8_t rand_b;
  this->next_ids_(req_id, cmd_id, rand_b);
  auto pkts = proto::build_state_request(req_id, cmd_id, rand_b);
  this->stage_ = next_stage;
  if (!this->send_ble_packets_(pkts)) {
    this->reset_ble_transaction_(false, true);
    if (this->has_pending_patch_ && this->notify_enabled_) {
      this->set_timeout("batch", this->batch_timeout_ms_, [this]() { this->retry_pending_(); });
    }
  }
}

void TionIqComponent::apply_control_against_state_(const proto::IqState &current, const proto::ControlPatch &patch,
                                                  Stage ack_stage) {
  auto ctrl = proto::IqControl::from_state(current);
  if (!patch.apply_to(ctrl)) {
    ESP_LOGW(TAG, "Invalid control patch ignored");
    this->active_patch_.clear();
    this->stage_ = Stage::IDLE;
    this->process_next_action_();
    return;
  }
  uint32_t req_id, cmd_id;
  uint8_t rand_b;
  this->next_ids_(req_id, cmd_id, rand_b);
  auto pkts = proto::build_set_params_request(req_id, cmd_id, ctrl, rand_b);
  if (!pkts.has_value()) {
    this->active_patch_.clear();
    this->stage_ = Stage::IDLE;
    this->process_next_action_();
    return;
  }
  this->last_cmd_id_ = cmd_id;
  this->stage_ = ack_stage;
  if (!this->send_ble_packets_(*pkts)) {
    this->reset_ble_transaction_(false, true);
    if (this->has_pending_patch_ && this->notify_enabled_) {
      this->set_timeout("batch", this->batch_timeout_ms_, [this]() { this->retry_pending_(); });
    }
  }
}

bool TionIqComponent::send_ble_packets_(const std::vector<proto::BlePacket> &packets, size_t start_idx) {
  if (this->parent_ == nullptr || !this->notify_enabled_) {
    ESP_LOGW(TAG, "Cannot send BLE packet: notifications not enabled");
    return false;
  }
  if (start_idx >= packets.size())
    return true;
  const auto &pkt = packets[start_idx];
  const auto write_type = pkt.with_response ? ESP_GATT_WRITE_TYPE_RSP : ESP_GATT_WRITE_TYPE_NO_RSP;
  auto err = esp_ble_gattc_write_char(this->parent_->get_gattc_if(), this->parent_->get_conn_id(), this->tx_handle_,
                                      static_cast<uint16_t>(pkt.bytes.size()),
                                      const_cast<uint8_t *>(pkt.bytes.data()), write_type, ESP_GATT_AUTH_REQ_NONE);
  if (err != ESP_OK) {
    ESP_LOGW(TAG, "[%s] esp_ble_gattc_write_char failed: %d", TION_ADDR_STR(this->parent_), err);
    return false;
  }
  if (start_idx + 1 < packets.size()) {
    this->set_timeout("chunk", 10, [this, packets, next = start_idx + 1]() {
      if (!this->send_ble_packets_(packets, next)) {
        this->reset_ble_transaction_(false, true);
        if (this->has_pending_patch_ && this->notify_enabled_) {
          this->set_timeout("batch", this->batch_timeout_ms_, [this]() { this->retry_pending_(); });
        }
      }
    });
  }
  return true;
}

void TionIqComponent::gattc_event_handler(esp_gattc_cb_event_t event, esp_gatt_if_t gattc_if,
                                          esp_ble_gattc_cb_param_t *param) {
  if (this->parent_ == nullptr)
    return;

  switch (event) {
    case ESP_GATTC_SEARCH_CMPL_EVT: {
      if (param->search_cmpl.conn_id != this->parent_->get_conn_id())
        return;
      auto svc_uuid = esp32_ble_tracker::ESPBTUUID::from_raw(proto::SERVICE_UUID);
      auto tx_uuid = esp32_ble_tracker::ESPBTUUID::from_raw(proto::WRITE_CHAR_UUID);
      auto rx_uuid = esp32_ble_tracker::ESPBTUUID::from_raw(proto::NOTIFY_CHAR_UUID);

      auto *tx_ch = this->parent_->get_characteristic(svc_uuid, tx_uuid);
      auto *rx_ch = this->parent_->get_characteristic(svc_uuid, rx_uuid);
      if (tx_ch == nullptr || rx_ch == nullptr) {
        ESP_LOGE(TAG, "[%s] Tion IQ GATT characteristics not found", TION_ADDR_STR(this->parent_));
        this->parent_->set_enabled(false);
        return;
      }
      this->tx_handle_ = tx_ch->handle;
      this->rx_handle_ = rx_ch->handle;
      this->assembler_.reset();

      auto err = this->parent_->register_for_notify(this->rx_handle_);
      if (err != ESP_OK) {
        ESP_LOGW(TAG, "[%s] register_for_notify failed: %d", TION_ADDR_STR(this->parent_), err);
        this->parent_->set_enabled(false);
      }
      break;
    }

    case ESP_GATTC_WRITE_DESCR_EVT: {
      if (param->write.conn_id != this->parent_->get_conn_id())
        return;
      if (param->write.status != ESP_GATT_OK) {
        ESP_LOGW(TAG, "[%s] CCCD write failed status=0x%02x", TION_ADDR_STR(this->parent_), param->write.status);
        this->parent_->set_enabled(false);
        return;
      }
      ESP_LOGD(TAG, "[%s] Connected and subscribed to Tion IQ notifications", TION_ADDR_STR(this->parent_));
      this->notify_enabled_ = true;
      this->node_state = esp32_ble_tracker::ClientState::ESTABLISHED;
      this->process_next_action_();
      break;
    }

    case ESP_GATTC_NOTIFY_EVT: {
      if (param->notify.conn_id != this->parent_->get_conn_id() || param->notify.handle != this->rx_handle_)
        return;
      std::vector<uint8_t> inner;
      auto status = this->assembler_.push(param->notify.value, param->notify.value_len, inner);
      if (status == proto::BlePacketAssembler::PushStatus::BUFFER_OVERFLOW) {
        ESP_LOGW(TAG, "RX packet buffer overflow; assembler reset");
        return;
      }
      if (status != proto::BlePacketAssembler::PushStatus::FRAME_READY)
        return;

      auto frame = proto::decode_inner_frame(inner.data(), inner.size());
      if (!frame.has_value()) {
        ESP_LOGW(TAG, "Invalid Tion IQ frame (CRC/length check failed)");
        return;
      }
      this->handle_frame_(*frame);
      break;
    }

    case ESP_GATTC_DISCONNECT_EVT:
    case ESP_GATTC_CLOSE_EVT: {
      this->notify_enabled_ = false;
      this->node_state = esp32_ble_tracker::ClientState::IDLE;
      this->reset_ble_transaction_(false, true);
      const bool had_work = this->has_pending_patch_ || this->poll_requested_;
      if (had_work && this->parent_->enabled) {
        ESP_LOGD(TAG, "[%s] BLE disconnected while work pending; waiting reconnect", TION_ADDR_STR(this->parent_));
      }
      break;
    }

    default:
      break;
  }
}

void TionIqComponent::handle_frame_(const proto::DecodedFrame &frame) {
  if (frame.cmd_type == proto::CMD_DEV_INFO_RSP) {
    auto info = proto::parse_dev_info_response(frame);
    if (!info.has_value())
      return;
    this->dev_info_queried_ = true;
    ESP_LOGI(TAG, "Tion IQ info: FW=%s HW=%u Type=0x%04X", info->firmware_version_hex.data(),
             info->hardware_version.value_or(0), info->device_type_raw);
#ifdef USE_TEXT_SENSOR
    if (this->firmware_version_text_sensor_ != nullptr) {
      this->firmware_version_text_sensor_->publish_state(info->firmware_version_hex.data());
    }
#endif
    if (this->stage_ == Stage::WAIT_DEV_INFO) {
      this->stage_ = Stage::IDLE;
      this->process_next_action_();
    }
    return;
  }

  if (frame.cmd_type != proto::CMD_STATE_RSP)
    return;

  auto st = proto::parse_state_response(frame);
  if (!st.has_value())
    return;
  if (st->cmd_id.has_value()) {
    this->last_cmd_id_ = *st->cmd_id;
  }

  switch (this->stage_) {
    case Stage::WAIT_POLL_BEFORE_SET: {
      proto::apply_pm25_hold(*st, this->held_pm25_);
      this->last_state_ = *st;
      this->has_state_ = true;
      // IQ 200 FW 0001 restores saved ON settings when waking from standby (OFF -> ON),
      // overriding non-power fields in the wake packet. Wake first, wait 700ms, then re-read & apply.
      if (!st->power && this->active_patch_.power == true && this->active_patch_.has_non_power_changes()) {
        proto::ControlPatch wake_only;
        wake_only.power = true;
        this->apply_control_against_state_(*st, wake_only, Stage::SEND_WAKE);
      } else {
        this->apply_control_against_state_(*st, this->active_patch_, Stage::WAIT_SET_ACK);
      }
      break;
    }

    case Stage::SEND_WAKE: {
      this->cancel_timeout("wake");
      this->set_timeout("wake", 700, [this]() { this->send_state_req_(Stage::POLL_AFTER_WAKE); });
      break;
    }

    case Stage::POLL_AFTER_WAKE: {
      proto::apply_pm25_hold(*st, this->held_pm25_);
      this->last_state_ = *st;
      this->has_state_ = true;
      this->apply_control_against_state_(*st, this->active_patch_, Stage::WAIT_SET_ACK);
      break;
    }

    case Stage::WAIT_SET_ACK: {
      // IQ 200 FW 0001 returns pre-apply state in immediate SET_PARAMS ACK; confirm after 600ms.
      this->cancel_timeout("confirm");
      this->set_timeout("confirm", 600, [this]() { this->send_state_req_(Stage::WAIT_CONFIRM); });
      break;
    }

    case Stage::WAIT_POLL: {
      proto::apply_pm25_hold(*st, this->held_pm25_);
      this->last_state_ = *st;
      this->has_state_ = true;
      this->stage_ = Stage::IDLE;
      this->publish_entities_(*st);
      this->process_next_action_();
      break;
    }

    case Stage::WAIT_CONFIRM: {
      proto::apply_pm25_hold(*st, this->held_pm25_);
      this->last_state_ = *st;
      this->has_state_ = true;
      this->active_patch_.clear();
      this->stage_ = Stage::IDLE;
      this->publish_entities_(*st);
      this->process_next_action_();
      break;
    }

    default:
      break;
  }
}

void TionIqComponent::publish_entities_(const proto::IqState &st) {
  this->state_callbacks_.call(st);
#ifdef USE_SENSOR
  if (this->pm25_sensor_ != nullptr) {
    this->pm25_sensor_->publish_state(st.pm25.has_value() ? static_cast<float>(*st.pm25) : NAN);
  }
  if (this->filter_days_left_sensor_ != nullptr) {
    this->filter_days_left_sensor_->publish_state(static_cast<float>(st.filter_days_left));
  }
  if (this->filter_percent_sensor_ != nullptr) {
    this->filter_percent_sensor_->publish_state(static_cast<float>(st.filter_percent_left));
  }
  if (this->operating_time_sensor_ != nullptr) {
    const float hours = std::round((static_cast<float>(st.work_time_secs) / 360.0f)) / 10.0f;
    this->operating_time_sensor_->publish_state(hours);
  }
  if (this->voc_sensor_ != nullptr && this->is_iq400_) {
    this->voc_sensor_->publish_state(static_cast<float>(st.voc_raw));
  }
#endif
#ifdef USE_BINARY_SENSOR
  if (this->filter_replacement_binary_sensor_ != nullptr) {
    this->filter_replacement_binary_sensor_->publish_state(st.filter_worn_out);
  }
  if (this->biosafety_binary_sensor_ != nullptr) {
    this->biosafety_binary_sensor_->publish_state(st.biosafety);
  }
#endif
#ifdef USE_TEXT_SENSOR
  if (this->air_quality_text_sensor_ != nullptr) {
    this->air_quality_text_sensor_->publish_state(proto::air_quality_str(st.air_quality));
  }
#endif
#ifdef USE_SWITCH
  if (this->child_lock_switch_ != nullptr) {
    this->child_lock_switch_->publish_state(st.locked);
  }
#endif
#ifdef USE_SELECT
  if (this->light_sound_select_ != nullptr) {
    if (const char *lbl = st.light_and_sound.label()) {
      this->light_sound_select_->publish_state(lbl);
    }
  }
#endif
#ifdef USE_NUMBER
  if (this->off_timer_number_ != nullptr) {
    this->off_timer_number_->publish_state(static_cast<float>(st.timer_on ? st.timer_hours : 0));
  }
#endif
}

}  // namespace tion_iq
}  // namespace esphome

#endif  // USE_ESP32
