#pragma once

#include <algorithm>
#include <array>
#include <cstdint>
#include <cstring>
#include <optional>
#include <utility>
#include <vector>

namespace esphome {
namespace tion_iq {
namespace proto {

inline constexpr const char *SERVICE_UUID = "98f00001-3788-83ea-453e-f52244709ddb";
inline constexpr const char *WRITE_CHAR_UUID = "98f00002-3788-83ea-453e-f52244709ddb";
inline constexpr const char *NOTIFY_CHAR_UUID = "98f00003-3788-83ea-453e-f52244709ddb";

inline constexpr uint16_t CMD_SET_PARAMS = 0x3230;
inline constexpr uint16_t CMD_STATE_RSP = 0x3231;
inline constexpr uint16_t CMD_STATE_REQ = 0x3232;
inline constexpr uint16_t CMD_DEV_INFO_RSP = 0x3331;
inline constexpr uint16_t CMD_DEV_INFO_REQ = 0x3332;

inline constexpr uint8_t FRAME_MAGIC = 0x3A;
inline constexpr size_t MAX_BLE_CHUNK_PAYLOAD = 19;
inline constexpr size_t MAX_RX_BUFFER = 512;

inline constexpr uint8_t PKT_FIRST = 0x00;
inline constexpr uint8_t PKT_MIDDLE = 0x40;
inline constexpr uint8_t PKT_SINGLE = 0x80;
inline constexpr uint8_t PKT_LAST = 0xC0;

inline constexpr uint16_t PM25_INITIALIZING_RAW = 0x8000;
inline constexpr float FILTER_LIFETIME_DAYS = 180.0f;

enum class WorkMode : uint8_t {
  MANUAL = 0,
  AUTO = 1,
  NIGHT = 2,
};

enum class AirQuality : uint8_t {
  INITIALIZING = 0,
  GOOD = 1,
  MEDIUM = 2,
  BAD = 3,
};

inline const char *work_mode_str(WorkMode m) {
  switch (m) {
    case WorkMode::MANUAL:
      return "manual";
    case WorkMode::AUTO:
      return "auto";
    case WorkMode::NIGHT:
      return "night";
  }
  return "manual";
}

inline const char *air_quality_str(AirQuality aq) {
  switch (aq) {
    case AirQuality::INITIALIZING:
      return "initializing";
    case AirQuality::GOOD:
      return "good";
    case AirQuality::MEDIUM:
      return "medium";
    case AirQuality::BAD:
      return "bad";
  }
  return "initializing";
}

struct LightAndSoundMode {
  bool sound{true};
  uint8_t light{3};

  static constexpr LightAndSoundMode day() { return {true, 3}; }
  static constexpr LightAndSoundMode evening() { return {true, 2}; }
  static constexpr LightAndSoundMode night_light() { return {false, 0}; }
  static constexpr LightAndSoundMode night() { return {false, 1}; }

  static constexpr LightAndSoundMode from_bits(bool sound_bit, uint8_t light_bits) {
    return {sound_bit, static_cast<uint8_t>(light_bits & 0x03)};
  }

  constexpr bool operator==(const LightAndSoundMode &o) const {
    return this->sound == o.sound && (this->light & 0x03) == (o.light & 0x03);
  }
  constexpr bool operator!=(const LightAndSoundMode &o) const { return !(*this == o); }

  const char *label() const {
    const uint8_t l = this->light & 0x03;
    if (this->sound && l == 3)
      return "day";
    if (this->sound && l == 2)
      return "evening";
    if (!this->sound && l == 0)
      return "night_light";
    if (!this->sound && l == 1)
      return "night";
    return nullptr;
  }

  static std::optional<LightAndSoundMode> from_label(const char *s) {
    if (!s)
      return std::nullopt;
    if (std::strcmp(s, "day") == 0)
      return day();
    if (std::strcmp(s, "evening") == 0)
      return evening();
    if (std::strcmp(s, "night_light") == 0)
      return night_light();
    if (std::strcmp(s, "night") == 0)
      return night();
    return std::nullopt;
  }
};

inline AirQuality air_quality_from_pm25_raw(uint16_t pm25_raw) {
  if (pm25_raw == PM25_INITIALIZING_RAW)
    return AirQuality::INITIALIZING;
  if (pm25_raw <= 25)
    return AirQuality::GOOD;
  if (pm25_raw <= 55)
    return AirQuality::MEDIUM;
  return AirQuality::BAD;
}

inline uint16_t read_u16le(const uint8_t *p) {
  return static_cast<uint16_t>(p[0]) | (static_cast<uint16_t>(p[1]) << 8);
}

inline uint32_t read_u32le(const uint8_t *p) {
  return static_cast<uint32_t>(p[0]) | (static_cast<uint32_t>(p[1]) << 8) |
         (static_cast<uint32_t>(p[2]) << 16) | (static_cast<uint32_t>(p[3]) << 24);
}

inline void write_u16le(std::vector<uint8_t> &out, uint16_t v) {
  out.push_back(static_cast<uint8_t>(v & 0xFF));
  out.push_back(static_cast<uint8_t>((v >> 8) & 0xFF));
}

inline void write_u32le(std::vector<uint8_t> &out, uint32_t v) {
  out.push_back(static_cast<uint8_t>(v & 0xFF));
  out.push_back(static_cast<uint8_t>((v >> 8) & 0xFF));
  out.push_back(static_cast<uint8_t>((v >> 16) & 0xFF));
  out.push_back(static_cast<uint8_t>((v >> 24) & 0xFF));
}

inline uint16_t crc16_ccitt_false(const uint8_t *data, size_t len) {
  uint16_t crc = 0xFFFF;
  for (size_t i = 0; i < len; ++i) {
    crc ^= static_cast<uint16_t>(data[i]) << 8;
    for (int bit = 0; bit < 8; ++bit) {
      if ((crc & 0x8000) != 0) {
        crc = static_cast<uint16_t>((crc << 1) ^ 0x1021);
      } else {
        crc = static_cast<uint16_t>(crc << 1);
      }
    }
  }
  return crc;
}

inline bool verify_frame_crc(const uint8_t *inner, size_t len) {
  if (len < 2)
    return false;
  return crc16_ccitt_false(inner, len) == 0;
}

inline bool has_cmd_id(uint16_t cmd_type) {
  return cmd_type != CMD_DEV_INFO_RSP && cmd_type != CMD_DEV_INFO_REQ;
}

struct DecodedFrame {
  uint8_t random{0};
  uint16_t cmd_type{0};
  uint32_t ble_request_id{0};
  std::optional<uint32_t> cmd_id{};
  std::vector<uint8_t> payload{};
};

inline std::vector<uint8_t> encode_inner_frame(uint16_t cmd_type, uint32_t ble_request_id,
                                               std::optional<uint32_t> cmd_id, const uint8_t *payload,
                                               size_t payload_len, uint8_t random) {
  const bool inc_cmd = has_cmd_id(cmd_type);
  const size_t total_len = 2 + 1 + 1 + 2 + 4 + (inc_cmd ? 4 : 0) + payload_len + 2;
  std::vector<uint8_t> frame;
  frame.reserve(total_len);
  write_u16le(frame, static_cast<uint16_t>(total_len));
  frame.push_back(FRAME_MAGIC);
  frame.push_back(random);
  write_u16le(frame, cmd_type);
  write_u32le(frame, ble_request_id);
  if (inc_cmd) {
    write_u32le(frame, cmd_id.value_or(1));
  }
  if (payload != nullptr && payload_len > 0) {
    frame.insert(frame.end(), payload, payload + payload_len);
  }
  const uint16_t crc = crc16_ccitt_false(frame.data(), frame.size());
  frame.push_back(static_cast<uint8_t>((crc >> 8) & 0xFF));
  frame.push_back(static_cast<uint8_t>(crc & 0xFF));
  return frame;
}

inline std::optional<DecodedFrame> decode_inner_frame(const uint8_t *inner, size_t len) {
  if (len < 12)
    return std::nullopt;
  const uint16_t declared = read_u16le(inner);
  if (declared != len)
    return std::nullopt;
  if (inner[2] != FRAME_MAGIC)
    return std::nullopt;
  if (!verify_frame_crc(inner, len))
    return std::nullopt;

  DecodedFrame out;
  out.random = inner[3];
  out.cmd_type = read_u16le(inner + 4);
  out.ble_request_id = read_u32le(inner + 6);
  size_t payload_start = 10;
  if (has_cmd_id(out.cmd_type)) {
    if (len < 16)
      return std::nullopt;
    out.cmd_id = read_u32le(inner + 10);
    payload_start = 14;
  }
  out.payload.assign(inner + payload_start, inner + len - 2);
  return out;
}

struct BlePacket {
  std::vector<uint8_t> bytes{};
  bool with_response{false};
};

inline std::vector<BlePacket> encode_ble_packets(const std::vector<uint8_t> &inner_frame) {
  std::vector<BlePacket> out;
  if (inner_frame.size() <= MAX_BLE_CHUNK_PAYLOAD) {
    BlePacket pkt;
    pkt.bytes.reserve(1 + inner_frame.size());
    pkt.bytes.push_back(PKT_SINGLE);
    pkt.bytes.insert(pkt.bytes.end(), inner_frame.begin(), inner_frame.end());
    pkt.with_response = true;
    out.push_back(std::move(pkt));
    return out;
  }

  const size_t total = (inner_frame.size() + MAX_BLE_CHUNK_PAYLOAD - 1) / MAX_BLE_CHUNK_PAYLOAD;
  for (size_t idx = 0; idx < total; ++idx) {
    const size_t offset = idx * MAX_BLE_CHUNK_PAYLOAD;
    const size_t end = std::min(offset + MAX_BLE_CHUNK_PAYLOAD, inner_frame.size());
    uint8_t hdr = PKT_MIDDLE;
    if (idx == 0) {
      hdr = PKT_FIRST;
    } else if (idx + 1 == total) {
      hdr = PKT_LAST;
    }
    BlePacket pkt;
    pkt.bytes.reserve(1 + (end - offset));
    pkt.bytes.push_back(hdr);
    pkt.bytes.insert(pkt.bytes.end(), inner_frame.begin() + static_cast<ptrdiff_t>(offset),
                     inner_frame.begin() + static_cast<ptrdiff_t>(end));
    pkt.with_response = false;
    out.push_back(std::move(pkt));
  }
  return out;
}

class BlePacketAssembler {
 public:
  void reset() {
    this->buf_.clear();
    this->active_ = false;
  }

  enum class PushStatus : uint8_t { NEED_MORE, FRAME_READY, BUFFER_OVERFLOW };

  PushStatus push(const uint8_t *data, size_t len, std::vector<uint8_t> &out_frame) {
    out_frame.clear();
    if (data == nullptr || len == 0)
      return PushStatus::NEED_MORE;
    const uint8_t hdr = data[0];
    const uint8_t *body = data + 1;
    const size_t body_len = len - 1;

    switch (hdr) {
      case PKT_SINGLE:
        this->reset();
        out_frame.assign(body, body + body_len);
        return PushStatus::FRAME_READY;
      case PKT_FIRST:
        this->buf_.clear();
        if (body_len > MAX_RX_BUFFER) {
          this->reset();
          return PushStatus::BUFFER_OVERFLOW;
        }
        this->buf_.insert(this->buf_.end(), body, body + body_len);
        this->active_ = true;
        return PushStatus::NEED_MORE;
      case PKT_MIDDLE:
        if (!this->active_)
          return PushStatus::NEED_MORE;
        if (this->buf_.size() + body_len > MAX_RX_BUFFER) {
          this->reset();
          return PushStatus::BUFFER_OVERFLOW;
        }
        this->buf_.insert(this->buf_.end(), body, body + body_len);
        return PushStatus::NEED_MORE;
      case PKT_LAST:
        if (!this->active_)
          return PushStatus::NEED_MORE;
        if (this->buf_.size() + body_len > MAX_RX_BUFFER) {
          this->reset();
          return PushStatus::BUFFER_OVERFLOW;
        }
        this->buf_.insert(this->buf_.end(), body, body + body_len);
        out_frame = std::move(this->buf_);
        this->buf_.clear();
        this->active_ = false;
        return PushStatus::FRAME_READY;
      default:
        this->reset();
        return PushStatus::NEED_MORE;
    }
  }

 protected:
  std::vector<uint8_t> buf_{};
  bool active_{false};
};

struct IqDeviceInfo {
  uint8_t work_mode{0};
  uint32_t device_type_raw{0};
  uint16_t firmware_version{0};
  std::array<char, 5> firmware_version_hex{"0000"};
  std::optional<uint16_t> hardware_version{};
};

struct IqState {
  bool power{false};
  bool sound{true};
  uint8_t light{3};
  LightAndSoundMode light_and_sound{};
  bool locked{false};
  bool raw_b0_bit7{false};
  bool filter_worn_out{false};
  bool ma_connected{false};
  bool auto_mode{false};
  bool timer_on{false};
  bool biosafety{false};
  WorkMode work_mode{WorkMode::MANUAL};
  uint8_t max_fan_speed{6};
  uint8_t fan_speed{1};
  uint8_t timer_hours{0};
  uint16_t pm25_raw{PM25_INITIALIZING_RAW};
  std::optional<uint16_t> pm25{};
  AirQuality air_quality{AirQuality::INITIALIZING};
  uint16_t voc_raw{0};
  uint32_t work_time_secs{0};
  uint32_t fan_time_secs{0};
  uint32_t filter_time_secs{0};
  uint32_t filter_days_left{0};
  uint8_t filter_percent_left{0};
  std::optional<uint32_t> filter_time_2_secs{};
  std::optional<uint16_t> resource_counter_raw{};
  std::optional<uint32_t> errors{};
  std::optional<uint32_t> cmd_id{};
};

struct IqControl {
  bool power{false};
  LightAndSoundMode light_and_sound{};
  bool locked{false};
  bool raw_b0_bit7{false};
  bool filter_reset{false};
  bool ma_connected{false};
  bool auto_mode{false};
  bool set_timer{false};
  uint8_t fan_speed{1};
  uint8_t timer_hours{0};

  static IqControl from_state(const IqState &st) {
    IqControl c;
    c.power = st.power;
    c.light_and_sound = st.light_and_sound;
    c.locked = st.locked;
    c.raw_b0_bit7 = st.raw_b0_bit7;
    c.filter_reset = false;
    c.ma_connected = st.ma_connected;
    c.auto_mode = st.auto_mode;
    c.set_timer = false;
    c.fan_speed = static_cast<uint8_t>(std::clamp<int>(st.fan_speed, 1, 6));
    c.timer_hours = 0;
    return c;
  }

  bool validate() const { return this->fan_speed >= 1 && this->fan_speed <= 6 && this->timer_hours <= 24; }

  void set_work_mode(WorkMode mode) {
    switch (mode) {
      case WorkMode::AUTO:
        this->auto_mode = true;
        break;
      case WorkMode::NIGHT:
        this->auto_mode = false;
        this->fan_speed = 1;
        this->light_and_sound = LightAndSoundMode::night();
        break;
      case WorkMode::MANUAL:
        if (!this->auto_mode && this->fan_speed == 1 && this->light_and_sound == LightAndSoundMode::night()) {
          this->light_and_sound = LightAndSoundMode::day();
        }
        this->auto_mode = false;
        break;
    }
  }

  std::optional<std::array<uint8_t, 8>> encode_payload() const {
    if (!this->validate())
      return std::nullopt;
    const uint8_t b0 = static_cast<uint8_t>(this->power ? 1 : 0) |
                       static_cast<uint8_t>((this->light_and_sound.sound ? 1 : 0) << 1) |
                       static_cast<uint8_t>((this->light_and_sound.light & 0x03) << 2) |
                       static_cast<uint8_t>((this->locked ? 1 : 0) << 4) |
                       static_cast<uint8_t>((this->raw_b0_bit7 ? 1 : 0) << 7);
    // TX p[1]: bits 0..1 (factory_reset, error_reset) are always 0;
    // bit 2 = filter_reset (0x04), bit 3 = ma_connected (0x08),
    // bit 4 = auto_mode (0x10), bit 5 = set_timer (0x20).
    const uint8_t b1 = static_cast<uint8_t>((this->filter_reset ? 1 : 0) << 2) |
                       static_cast<uint8_t>((this->ma_connected ? 1 : 0) << 3) |
                       static_cast<uint8_t>((this->auto_mode ? 1 : 0) << 4) |
                       static_cast<uint8_t>((this->set_timer ? 1 : 0) << 5);
    const uint8_t timer = this->set_timer ? this->timer_hours : 0;
    return std::array<uint8_t, 8>{b0, b1, this->fan_speed, timer, 0, 0, 0, 0};
  }
};

struct ControlPatch {
  std::optional<bool> power{};
  std::optional<uint8_t> fan_speed{};
  std::optional<WorkMode> mode{};
  std::optional<LightAndSoundMode> light_and_sound{};
  std::optional<bool> locked{};
  std::optional<uint8_t> timer_hours{};
  std::optional<bool> reset_filter{};

  void clear() { *this = ControlPatch{}; }

  bool is_empty() const {
    return !power.has_value() && !fan_speed.has_value() && !mode.has_value() && !light_and_sound.has_value() &&
           !locked.has_value() && !timer_hours.has_value() && !reset_filter.has_value();
  }

  bool empty() const { return this->is_empty(); }

  bool has_non_power_changes() const {
    return fan_speed.has_value() || mode.has_value() || light_and_sound.has_value() || locked.has_value() ||
           timer_hours.has_value() || reset_filter == true;
  }

  void merge(const ControlPatch &other) {
    if (other.power.has_value())
      this->power = other.power;
    if (other.fan_speed.has_value())
      this->fan_speed = other.fan_speed;
    if (other.mode.has_value())
      this->mode = other.mode;
    if (other.light_and_sound.has_value())
      this->light_and_sound = other.light_and_sound;
    if (other.locked.has_value())
      this->locked = other.locked;
    if (other.timer_hours.has_value())
      this->timer_hours = other.timer_hours;
    if (other.reset_filter.has_value())
      this->reset_filter = other.reset_filter;
  }

  bool apply_to(IqControl &ctrl) const {
    if (this->fan_speed.has_value() && (*this->fan_speed < 1 || *this->fan_speed > 6))
      return false;
    if (this->timer_hours.has_value() && *this->timer_hours > 24)
      return false;

    if (this->power.has_value())
      ctrl.power = *this->power;
    if (this->mode.has_value()) {
      ctrl.set_work_mode(*this->mode);
    } else if (this->fan_speed.has_value() && ctrl.auto_mode) {
      ctrl.auto_mode = false;
    }
    if (this->light_and_sound.has_value())
      ctrl.light_and_sound = *this->light_and_sound;
    if (this->fan_speed.has_value())
      ctrl.fan_speed = *this->fan_speed;
    if (this->locked.has_value())
      ctrl.locked = *this->locked;
    if (this->timer_hours.has_value()) {
      ctrl.set_timer = true;
      ctrl.timer_hours = *this->timer_hours;
    }
    if (this->reset_filter.has_value())
      ctrl.filter_reset = *this->reset_filter;
    return ctrl.validate();
  }
};

inline std::vector<BlePacket> build_dev_info_request(uint32_t ble_request_id, uint8_t random = 0xAD) {
  auto inner = encode_inner_frame(CMD_DEV_INFO_REQ, ble_request_id, std::nullopt, nullptr, 0, random);
  return encode_ble_packets(inner);
}

inline std::vector<BlePacket> build_state_request(uint32_t ble_request_id, uint32_t cmd_id, uint8_t random = 0xAD) {
  auto inner = encode_inner_frame(CMD_STATE_REQ, ble_request_id, cmd_id, nullptr, 0, random);
  return encode_ble_packets(inner);
}

inline std::optional<std::vector<BlePacket>> build_set_params_request(uint32_t ble_request_id, uint32_t cmd_id,
                                                                      const IqControl &ctrl, uint8_t random = 0xAD) {
  auto payload = ctrl.encode_payload();
  if (!payload.has_value())
    return std::nullopt;
  auto inner = encode_inner_frame(CMD_SET_PARAMS, ble_request_id, cmd_id, payload->data(), payload->size(), random);
  return encode_ble_packets(inner);
}

inline std::optional<IqState> parse_state_response(const DecodedFrame &frame) {
  if (frame.cmd_type != CMD_STATE_RSP || frame.payload.size() < 21)
    return std::nullopt;
  const uint8_t *p = frame.payload.data();
  IqState st;
  st.cmd_id = frame.cmd_id;
  st.power = (p[0] & 0x01) == 1;
  st.sound = ((p[0] >> 1) & 0x01) == 1;
  st.light = static_cast<uint8_t>((p[0] >> 2) & 0x03);
  st.light_and_sound = LightAndSoundMode::from_bits(st.sound, st.light);
  st.locked = ((p[0] >> 4) & 0x01) == 1;
  st.raw_b0_bit7 = (p[0] & 0x80) != 0;

  // RX p[1]: bit 0 = filter_worn_out, bit 1 = ma_connected, bit 2 = auto_mode,
  // bit 3 = timer_on, bit 4 = biosafety.
  st.filter_worn_out = (p[1] & 0x01) != 0;
  st.ma_connected = (p[1] & 0x02) != 0;
  st.auto_mode = ((p[1] >> 2) & 0x01) == 1;
  st.timer_on = ((p[1] >> 3) & 0x01) == 1;
  st.biosafety = (p[1] & 0x10) != 0;

  st.max_fan_speed = p[2] != 0 ? p[2] : 6;
  st.fan_speed = p[3];
  st.timer_hours = p[4];
  st.pm25_raw = read_u16le(p + 5);
  if (st.pm25_raw != PM25_INITIALIZING_RAW) {
    st.pm25 = st.pm25_raw;
  }
  st.air_quality = air_quality_from_pm25_raw(st.pm25_raw);
  st.voc_raw = read_u16le(p + 7);
  st.work_time_secs = read_u32le(p + 9);
  st.fan_time_secs = read_u32le(p + 13);
  st.filter_time_secs = read_u32le(p + 17);
  st.filter_days_left = st.filter_time_secs / 86400U;
  const float pct = (static_cast<float>(st.filter_days_left) / FILTER_LIFETIME_DAYS) * 100.0f;
  st.filter_percent_left = static_cast<uint8_t>(std::clamp(pct, 0.0f, 100.0f));
  if (frame.payload.size() >= 25) {
    st.filter_time_2_secs = read_u32le(p + 21);
  }
  if (frame.payload.size() >= 27) {
    st.resource_counter_raw = read_u16le(p + 25);
  }
  if (frame.payload.size() >= 31) {
    st.errors = read_u32le(p + 27);
  }

  if (!st.auto_mode && st.fan_speed == 1 && st.light_and_sound == LightAndSoundMode::night()) {
    st.work_mode = WorkMode::NIGHT;
  } else if (st.auto_mode) {
    st.work_mode = WorkMode::AUTO;
  } else {
    st.work_mode = WorkMode::MANUAL;
  }
  return st;
}

// Holds the last valid PM2.5 reading across periodic 0x8000 sensor sleep windows while power is ON;
// resets pm25 to nullopt (INITIALIZING) in standby (power == false) and before the first valid reading.
inline void apply_pm25_hold(IqState &st, std::optional<uint16_t> &held_pm25) {
  if (!st.power) {
    held_pm25.reset();
    st.pm25.reset();
    st.air_quality = AirQuality::INITIALIZING;
    return;
  }
  if (st.pm25.has_value()) {
    held_pm25 = st.pm25;
  } else if (held_pm25.has_value()) {
    st.pm25 = held_pm25;
    st.air_quality = air_quality_from_pm25_raw(*held_pm25);
  }
}

inline std::optional<IqDeviceInfo> parse_dev_info_response(const DecodedFrame &frame) {
  if (frame.cmd_type != CMD_DEV_INFO_RSP || frame.payload.size() < 7)
    return std::nullopt;
  const uint8_t *p = frame.payload.data();
  IqDeviceInfo info;
  info.work_mode = p[0];
  info.device_type_raw = read_u32le(p + 1);
  info.firmware_version = read_u16le(p + 5);
  static constexpr char HEX[] = "0123456789ABCDEF";
  info.firmware_version_hex = {
      HEX[(p[6] >> 4) & 0x0F],
      HEX[p[6] & 0x0F],
      HEX[(p[5] >> 4) & 0x0F],
      HEX[p[5] & 0x0F],
      '\0',
  };
  if (frame.payload.size() >= 9) {
    info.hardware_version = read_u16le(p + 7);
  }
  return info;
}

}  // namespace proto
}  // namespace tion_iq
}  // namespace esphome
