#include <cassert>
#include <cstring>
#include <iostream>
#include "tion_iq_protocol.h"

using namespace esphome::tion_iq::proto;

static void test_crc_standard_and_residue() {
  const uint8_t vec[] = {'1', '2', '3', '4', '5', '6', '7', '8', '9'};
  assert(crc16_ccitt_false(vec, sizeof(vec)) == 0x29B1);

  std::vector<uint8_t> body = {0x0c, 0x00, 0x3a, 0xad, 0x32, 0x33, 0x01, 0x00, 0x00, 0x00};
  const uint16_t crc = crc16_ccitt_false(body.data(), body.size());
  body.push_back(static_cast<uint8_t>((crc >> 8) & 0xFF));
  body.push_back(static_cast<uint8_t>(crc & 0xFF));
  assert(verify_frame_crc(body.data(), body.size()));
}

static void test_known_requests() {
  const auto dev_pkts = build_dev_info_request(1, 0xAD);
  assert(dev_pkts.size() == 1);
  assert(dev_pkts[0].with_response);
  const std::vector<uint8_t> expected_dev = {0x80, 0x0c, 0x00, 0x3a, 0xad, 0x32, 0x33,
                                             0x01, 0x00, 0x00, 0x00, 0xce, 0xa6};
  assert(dev_pkts[0].bytes == expected_dev);

  const auto state_pkts = build_state_request(1, 1, 0xAD);
  assert(state_pkts.size() == 1);
  assert(state_pkts[0].with_response);
  const std::vector<uint8_t> expected_st = {0x80, 0x10, 0x00, 0x3a, 0xad, 0x32, 0x32, 0x01, 0x00,
                                            0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x53, 0x6c};
  assert(state_pkts[0].bytes == expected_st);
}

static void test_set_params_chunks_and_tx_bits() {
  IqControl ctrl;
  ctrl.power = true;
  ctrl.light_and_sound = LightAndSoundMode::day();
  ctrl.locked = true;
  ctrl.auto_mode = true;
  ctrl.set_timer = true;
  ctrl.fan_speed = 4;
  ctrl.timer_hours = 3;

  auto pkts = build_set_params_request(7, 9, ctrl, 0x42);
  assert(pkts.has_value());
  assert(pkts->size() == 2);
  assert((*pkts)[0].bytes[0] == PKT_FIRST);
  assert((*pkts)[0].bytes.size() == 20);
  assert(!(*pkts)[0].with_response);
  assert((*pkts)[1].bytes[0] == PKT_LAST);
  assert((*pkts)[1].bytes.size() == 8);
  assert(!(*pkts)[1].with_response);

  BlePacketAssembler asm_rx;
  std::vector<uint8_t> inner;
  assert(asm_rx.push((*pkts)[0].bytes.data(), (*pkts)[0].bytes.size(), inner) ==
         BlePacketAssembler::PushStatus::NEED_MORE);
  assert(asm_rx.push((*pkts)[1].bytes.data(), (*pkts)[1].bytes.size(), inner) ==
         BlePacketAssembler::PushStatus::FRAME_READY);

  auto dec = decode_inner_frame(inner.data(), inner.size());
  assert(dec.has_value());
  assert(dec->cmd_type == CMD_SET_PARAMS);
  assert(dec->cmd_id == 9);
  assert(dec->payload.size() == 10);
  assert(dec->payload[0] == 0x1F);
  assert(dec->payload[1] == 0x30);  // auto=bit4, set_timer=bit5
  assert(dec->payload[2] == 4);
  assert(dec->payload[3] == 3);
}

static void test_state_parsing_and_timers_and_modes() {
  std::vector<uint8_t> p(21, 0);
  p[0] = 0b00011111;  // power=1, sound=1, light=3 (day), locked=1
  p[1] = 0b00001100;  // RX auto=1 (bit2), timer_on=1 (bit3)
  p[3] = 5;
  p[4] = 2;
  p[5] = 18;
  p[6] = 0;  // pm25 = 18
  // work_time_secs = 123456 (0x0001E240)
  p[9] = 0x40;
  p[10] = 0xE2;
  p[11] = 0x01;
  p[12] = 0x00;
  // fan_time_secs = 65432 (0x0000FF98)
  p[13] = 0x98;
  p[14] = 0xFF;
  p[15] = 0x00;
  p[16] = 0x00;
  // filter = 90 days = 7776000 s (0x0076A700)
  p[17] = 0x00;
  p[18] = 0xA7;
  p[19] = 0x76;
  p[20] = 0x00;

  auto inner = encode_inner_frame(CMD_STATE_RSP, 1, 1, p.data(), p.size(), 0xAD);
  auto frame = decode_inner_frame(inner.data(), inner.size());
  assert(frame.has_value());
  auto st = parse_state_response(*frame);
  assert(st.has_value());
  assert(st->power);
  assert(st->locked);
  assert(st->auto_mode);
  assert(st->timer_on);
  assert(st->work_mode == WorkMode::AUTO);
  assert(st->fan_speed == 5);
  assert(st->timer_hours == 2);
  assert(st->pm25 == 18);
  assert(st->air_quality == AirQuality::GOOD);
  assert(st->work_time_secs == 123456);
  assert(st->fan_time_secs == 65432);
  assert(st->filter_days_left == 90);
  assert(st->filter_percent_left == 50);

  // Initializing PM2.5 + Night mode
  p[0] = 0b00000101;  // power=1, sound=0, light=1 (night)
  p[1] = 0;
  p[3] = 1;
  p[5] = 0x00;
  p[6] = 0x80;  // 0x8000 initializing
  auto inner2 = encode_inner_frame(CMD_STATE_RSP, 2, 2, p.data(), p.size(), 0xAD);
  auto st2 = parse_state_response(*decode_inner_frame(inner2.data(), inner2.size()));
  assert(st2.has_value());
  assert(st2->work_mode == WorkMode::NIGHT);
  assert(!st2->pm25.has_value());
  assert(st2->air_quality == AirQuality::INITIALIZING);

  // Cancel timer encoding + auto exit on explicit speed
  ControlPatch patch;
  patch.fan_speed = 3;
  patch.timer_hours = 0;
  IqControl ctrl = IqControl::from_state(*st);
  assert(patch.apply_to(ctrl));
  assert(!ctrl.auto_mode);
  assert(ctrl.fan_speed == 3);
  assert(ctrl.set_timer);
  assert(ctrl.timer_hours == 0);
  auto raw = ctrl.encode_payload();
  assert(raw.has_value());
  assert((*raw)[1] == 0x20);
  assert((*raw)[3] == 0x00);
}

static void test_assembler_edge_cases() {
  BlePacketAssembler asm_rx;
  std::vector<uint8_t> out;
  assert(asm_rx.push(nullptr, 0, out) == BlePacketAssembler::PushStatus::NEED_MORE);
  const uint8_t orphan_mid[] = {PKT_MIDDLE, 1, 2};
  assert(asm_rx.push(orphan_mid, sizeof(orphan_mid), out) == BlePacketAssembler::PushStatus::NEED_MORE);

  std::vector<uint8_t> first = {PKT_FIRST, 0xAA};
  assert(asm_rx.push(first.data(), first.size(), out) == BlePacketAssembler::PushStatus::NEED_MORE);
  std::vector<uint8_t> huge(MAX_RX_BUFFER + 2, 0x55);
  huge[0] = PKT_MIDDLE;
  assert(asm_rx.push(huge.data(), huge.size(), out) == BlePacketAssembler::PushStatus::BUFFER_OVERFLOW);
}

static void test_requeue_patch_merge_precedence() {
  ControlPatch active_patch;
  active_patch.fan_speed = 2;
  active_patch.locked = true;

  ControlPatch pending_patch;
  pending_patch.fan_speed = 5;

  // Requeue preserves untouched fields from active_patch while newer pending_patch overrides collisions.
  ControlPatch merged = active_patch;
  merged.merge(pending_patch);
  assert(merged.fan_speed == 5);
  assert(merged.locked == true);
}

int main() {
  test_crc_standard_and_residue();
  test_known_requests();
  test_set_params_chunks_and_tx_bits();
  test_state_parsing_and_timers_and_modes();
  test_assembler_edge_cases();
  test_requeue_patch_merge_precedence();
  std::cout << "ALL_ESPHOME_PROTO_CPP_TESTS_PASSED\n";
  return 0;
}
