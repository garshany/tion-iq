use serde::{Deserialize, Serialize};

use crate::framing::{
    decode_inner_frame, encode_ble_packets, encode_inner_frame, DecodedFrame, ProtoError,
};

pub const SERVICE_UUID: &str = "98f00001-3788-83ea-453e-f52244709ddb";
pub const WRITE_CHAR_UUID: &str = "98f00002-3788-83ea-453e-f52244709ddb";
pub const NOTIFY_CHAR_UUID: &str = "98f00003-3788-83ea-453e-f52244709ddb";

pub const CMD_SET_PARAMS: u16 = 0x3230;
pub const CMD_STATE_RSP: u16 = 0x3231;
pub const CMD_STATE_REQ: u16 = 0x3232;
pub const CMD_DEV_INFO_RSP: u16 = 0x3331;
pub const CMD_DEV_INFO_REQ: u16 = 0x3332;

pub const PM25_INITIALIZING_RAW: u16 = 0x8000;
pub const FILTER_LIFETIME_DAYS: f32 = 180.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IqModel {
    Iq200,
    Iq400,
    Unknown,
}

impl IqModel {
    pub fn detect(
        local_name: Option<&str>,
        subtype_code: Option<u16>,
        device_type_raw: Option<u32>,
    ) -> Self {
        let name_lc = local_name.unwrap_or("").to_lowercase();
        if subtype_code == Some(512)
            || device_type_raw == Some(0x8012)
            || name_lc.contains("iq200")
            || name_lc.contains("iq_200")
            || name_lc.contains("iq 200")
        {
            Self::Iq200
        } else if subtype_code == Some(1024)
            || name_lc.contains("iq400")
            || name_lc.contains("iq_400")
            || name_lc.contains("iq 400")
        {
            Self::Iq400
        } else {
            Self::Unknown
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Iq200 => "IQ 200",
            Self::Iq400 => "IQ 400",
            Self::Unknown => "IQ 200/400",
        }
    }

    pub fn supports_voc(self) -> bool {
        matches!(self, Self::Iq400)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LightAndSoundMode {
    Day,
    Evening,
    NightLight,
    Night,
    Custom { sound: bool, light: u8 },
}

impl LightAndSoundMode {
    pub fn from_bits(sound: bool, light: u8) -> Self {
        match (sound, light & 0x03) {
            (true, 3) => Self::Day,
            (true, 2) => Self::Evening,
            (false, 0) => Self::NightLight,
            (false, 1) => Self::Night,
            (s, l) => Self::Custom { sound: s, light: l },
        }
    }

    pub fn sound_bit(self) -> bool {
        match self {
            Self::Day | Self::Evening => true,
            Self::NightLight | Self::Night => false,
            Self::Custom { sound, .. } => sound,
        }
    }

    pub fn light_bits(self) -> u8 {
        match self {
            Self::Day => 3,
            Self::Evening => 2,
            Self::NightLight => 0,
            Self::Night => 1,
            Self::Custom { light, .. } => light & 0x03,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Evening => "evening",
            Self::NightLight => "night_light",
            Self::Night => "night",
            Self::Custom { .. } => "custom",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkMode {
    Manual,
    Auto,
    Night,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AirQuality {
    Initializing,
    Good,
    Medium,
    Bad,
}

impl AirQuality {
    pub fn from_pm25_raw(pm25_raw: u16) -> Self {
        if pm25_raw == PM25_INITIALIZING_RAW {
            Self::Initializing
        } else if pm25_raw <= 25 {
            Self::Good
        } else if pm25_raw <= 55 {
            Self::Medium
        } else {
            Self::Bad
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TionAdvInfo {
    pub mac_bytes: [u8; 6],
    pub mac_string: String,
    pub family_code: u16,
    pub subtype_code: u16,
    pub pairing_mode: bool,
}

/// Parses the `0xFFFF` manufacturer data payload returned by `btleplug` (without the 2-byte Company ID).
pub fn parse_manufacturer_data(data: &[u8]) -> Option<TionAdvInfo> {
    if data.len() < 11 {
        return None;
    }
    let family_code = u16::from_le_bytes([data[6], data[7]]);
    if family_code != 32771 && family_code != 32772 {
        return None;
    }
    let mac_bytes = [data[0], data[1], data[2], data[3], data[4], data[5]];
    let mac_string = format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        mac_bytes[5], mac_bytes[4], mac_bytes[3], mac_bytes[2], mac_bytes[1], mac_bytes[0]
    );
    let subtype_code = u16::from_le_bytes([data[8], data[9]]);
    let pairing_mode = data[10] == 1;
    Some(TionAdvInfo {
        mac_bytes,
        mac_string,
        family_code,
        subtype_code,
        pairing_mode,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub work_mode: u8,
    pub device_type_raw: u32,
    pub firmware_version: u16,
    pub firmware_version_hex: String,
    pub hardware_version: Option<u16>,
    pub raw_payload_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Iq200State {
    pub power: bool,
    pub sound: bool,
    pub light: u8,
    pub light_and_sound: LightAndSoundMode,
    pub locked: bool,
    pub raw_b0_bit7: bool,
    pub filter_worn_out: bool,
    pub ma_connected: bool,
    pub auto_mode: bool,
    pub timer_on: bool,
    pub biosafety: bool,
    pub work_mode: WorkMode,
    pub max_fan_speed: u8,
    pub fan_speed: u8,
    pub timer_hours: u8,
    pub pm25_raw: u16,
    pub pm25: Option<u16>,
    pub air_quality: AirQuality,
    pub voc_raw: u16,
    pub filter_time_secs: u32,
    pub filter_days_left: u32,
    pub filter_percent_left: u8,
    pub work_time_secs: u32,
    pub fan_time_secs: u32,
    pub filter_time_2_secs: Option<u32>,
    pub resource_counter_raw: Option<u16>,
    pub errors: Option<u32>,
    pub raw_payload_hex: String,
}

impl Iq200State {
    /// Holds the last valid PM2.5 reading across periodic `0x8000` sensor sleep windows
    /// while `power == true`; resets `pm25` to `None` (`AirQuality::Initializing`) in standby
    /// (`power == false`) and before the first valid measurement.
    /// Leaves `pm25_raw` untouched so raw wire telemetry remains visible.
    pub fn apply_pm25_hold(&mut self, held_pm25: &mut Option<u16>) {
        if !self.power {
            *held_pm25 = None;
            self.pm25 = None;
            self.air_quality = AirQuality::Initializing;
            return;
        }
        if let Some(val) = self.pm25 {
            *held_pm25 = Some(val);
        } else if let Some(prev) = *held_pm25 {
            self.pm25 = Some(prev);
            self.air_quality = AirQuality::from_pm25_raw(prev);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Iq200Control {
    pub power: bool,
    pub light_and_sound: LightAndSoundMode,
    pub locked: bool,
    /// Bit 7 (`0x80`) of TX `p[0]`: copied from `Iq200State::raw_b0_bit7`.
    pub raw_b0_bit7: bool,
    /// Bit 2 (`0x04`) of TX `p[1]`: resets filter counter to 180 days.
    pub filter_reset: bool,
    /// Bit 3 (`0x08`) of TX `p[1]`: MagicAir connection state, copied from `Iq200State::ma_connected`.
    pub ma_connected: bool,
    pub auto_mode: bool,
    /// Bit 5 (`0x20`) of TX `p[1]`: tells IQ 200 MCU to apply `timer_hours` (`0` cancels timer).
    pub set_timer: bool,
    pub fan_speed: u8,
    pub timer_hours: u8,
}

impl From<&Iq200State> for Iq200Control {
    fn from(st: &Iq200State) -> Self {
        Self {
            power: st.power,
            light_and_sound: st.light_and_sound,
            locked: st.locked,
            raw_b0_bit7: st.raw_b0_bit7,
            filter_reset: false,
            ma_connected: st.ma_connected,
            auto_mode: st.auto_mode,
            set_timer: false,
            fan_speed: st.fan_speed.clamp(1, 6),
            timer_hours: 0,
        }
    }
}

impl Iq200Control {
    pub fn validate(&self) -> Result<(), ProtoError> {
        if !(1..=6).contains(&self.fan_speed) {
            return Err(ProtoError::InvalidFanSpeed(self.fan_speed));
        }
        if self.timer_hours > 24 {
            return Err(ProtoError::InvalidTimerHours(self.timer_hours));
        }
        Ok(())
    }

    pub fn set_work_mode(&mut self, mode: WorkMode) {
        match mode {
            WorkMode::Auto => {
                self.auto_mode = true;
            }
            WorkMode::Night => {
                self.auto_mode = false;
                self.fan_speed = 1;
                self.light_and_sound = LightAndSoundMode::Night;
            }
            WorkMode::Manual => {
                if !self.auto_mode
                    && self.fan_speed == 1
                    && self.light_and_sound == LightAndSoundMode::Night
                {
                    self.light_and_sound = LightAndSoundMode::Day;
                }
                self.auto_mode = false;
            }
        }
    }

    pub fn encode_payload(&self) -> Result<[u8; 8], ProtoError> {
        self.validate()?;
        let b0 = (u8::from(self.power))
            | (u8::from(self.light_and_sound.sound_bit()) << 1)
            | ((self.light_and_sound.light_bits() & 0x03) << 2)
            | (u8::from(self.locked) << 4)
            | (u8::from(self.raw_b0_bit7) << 7);
        // TX p[1]: bit 0 (factory_reset) and bit 1 (error_reset) are always 0;
        // bit 2 = filter_reset (0x04), bit 3 = ma_connected (0x08),
        // bit 4 = auto_mode (0x10), bit 5 = set_timer (0x20).
        let b1 = (u8::from(self.filter_reset) << 2)
            | (u8::from(self.ma_connected) << 3)
            | (u8::from(self.auto_mode) << 4)
            | (u8::from(self.set_timer) << 5);
        let timer = if self.set_timer { self.timer_hours } else { 0 };
        Ok([b0, b1, self.fan_speed, timer, 0, 0, 0, 0])
    }
}

pub fn build_dev_info_request(ble_request_id: u32, random: u8) -> Vec<(Vec<u8>, bool)> {
    let inner = encode_inner_frame(CMD_DEV_INFO_REQ, ble_request_id, None, &[], random);
    encode_ble_packets(&inner)
}

pub fn build_state_request(ble_request_id: u32, cmd_id: u32, random: u8) -> Vec<(Vec<u8>, bool)> {
    let inner = encode_inner_frame(CMD_STATE_REQ, ble_request_id, Some(cmd_id), &[], random);
    encode_ble_packets(&inner)
}

pub fn build_set_params_request(
    ble_request_id: u32,
    cmd_id: u32,
    ctrl: &Iq200Control,
    random: u8,
) -> Result<Vec<(Vec<u8>, bool)>, ProtoError> {
    let payload = ctrl.encode_payload()?;
    let inner = encode_inner_frame(
        CMD_SET_PARAMS,
        ble_request_id,
        Some(cmd_id),
        &payload,
        random,
    );
    Ok(encode_ble_packets(&inner))
}

pub fn decode_ble_frame(inner: &[u8]) -> Result<DecodedFrame, ProtoError> {
    decode_inner_frame(inner)
}

pub fn parse_state_response(frame: &DecodedFrame) -> Result<Iq200State, ProtoError> {
    if frame.cmd_type != CMD_STATE_RSP {
        return Err(ProtoError::UnexpectedCommandType(frame.cmd_type));
    }
    let p = &frame.payload;
    if p.len() < 21 {
        return Err(ProtoError::InvalidPayloadLength {
            expected: 21,
            actual: p.len(),
        });
    }

    let power = (p[0] & 0x01) == 1;
    let sound = ((p[0] >> 1) & 0x01) == 1;
    let light = (p[0] >> 2) & 0x03;
    let light_and_sound = LightAndSoundMode::from_bits(sound, light);
    let locked = ((p[0] >> 4) & 0x01) == 1;
    let raw_b0_bit7 = (p[0] & 0x80) != 0;

    // RX p[1]: bit 0 = filter_worn_out, bit 1 = ma_connected, bit 2 = auto_mode,
    // bit 3 = timer_on, bit 4 = biosafety.
    let filter_worn_out = (p[1] & 0x01) != 0;
    let ma_connected = (p[1] & 0x02) != 0;
    let auto_mode = ((p[1] >> 2) & 0x01) == 1;
    let timer_on = ((p[1] >> 3) & 0x01) == 1;
    let biosafety = (p[1] & 0x10) != 0;

    let max_fan_speed = p[2];
    let fan_speed = p[3];
    let timer_hours = p[4];
    let pm25_raw = u16::from_le_bytes([p[5], p[6]]);
    let pm25 = if pm25_raw == PM25_INITIALIZING_RAW {
        None
    } else {
        Some(pm25_raw)
    };
    let air_quality = AirQuality::from_pm25_raw(pm25_raw);
    let voc_raw = u16::from_le_bytes([p[7], p[8]]);
    let work_time_secs = u32::from_le_bytes([p[9], p[10], p[11], p[12]]);
    let fan_time_secs = u32::from_le_bytes([p[13], p[14], p[15], p[16]]);
    let filter_time_secs = u32::from_le_bytes([p[17], p[18], p[19], p[20]]);
    let filter_days_left = filter_time_secs / 86_400;
    let pct = ((filter_days_left as f32 / FILTER_LIFETIME_DAYS) * 100.0).clamp(0.0, 100.0) as u8;
    let filter_time_2_secs =
        (p.len() >= 25).then(|| u32::from_le_bytes([p[21], p[22], p[23], p[24]]));
    let resource_counter_raw = (p.len() >= 27).then(|| u16::from_le_bytes([p[25], p[26]]));
    let errors = (p.len() >= 31).then(|| u32::from_le_bytes([p[27], p[28], p[29], p[30]]));

    let work_mode = if !auto_mode && fan_speed == 1 && light_and_sound == LightAndSoundMode::Night {
        WorkMode::Night
    } else if auto_mode {
        WorkMode::Auto
    } else {
        WorkMode::Manual
    };

    Ok(Iq200State {
        power,
        sound,
        light,
        light_and_sound,
        locked,
        raw_b0_bit7,
        filter_worn_out,
        ma_connected,
        auto_mode,
        timer_on,
        biosafety,
        work_mode,
        max_fan_speed,
        fan_speed,
        timer_hours,
        pm25_raw,
        pm25,
        air_quality,
        voc_raw,
        filter_time_secs,
        filter_days_left,
        filter_percent_left: pct,
        work_time_secs,
        fan_time_secs,
        filter_time_2_secs,
        resource_counter_raw,
        errors,
        raw_payload_hex: hex_str(p),
    })
}

pub fn parse_dev_info_response(frame: &DecodedFrame) -> Result<DeviceInfo, ProtoError> {
    if frame.cmd_type != CMD_DEV_INFO_RSP {
        return Err(ProtoError::UnexpectedCommandType(frame.cmd_type));
    }
    let p = &frame.payload;
    if p.len() < 7 {
        return Err(ProtoError::InvalidPayloadLength {
            expected: 7,
            actual: p.len(),
        });
    }
    let work_mode = p[0];
    let device_type_raw = u32::from_le_bytes([p[1], p[2], p[3], p[4]]);
    let firmware_version = u16::from_le_bytes([p[5], p[6]]);
    let hardware_version = if p.len() >= 9 {
        Some(u16::from_le_bytes([p[7], p[8]]))
    } else {
        None
    };
    Ok(DeviceInfo {
        work_mode,
        device_type_raw,
        firmware_version,
        firmware_version_hex: format!("{:02X}{:02X}", p[6], p[5]),
        hardware_version,
        raw_payload_hex: hex_str(p),
    })
}

pub fn hex_str(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::framing::{BlePacketAssembler, PKT_FIRST, PKT_LAST, PKT_SINGLE};

    #[test]
    fn dev_info_req_single_packet_and_crc() {
        let pkts = build_dev_info_request(1, 0xAD);
        assert_eq!(pkts.len(), 1);
        let (pkt, with_resp) = &pkts[0];
        assert!(*with_resp);
        assert_eq!(pkt[0], PKT_SINGLE);
        assert_eq!(pkt.len(), 13);
        let decoded = decode_ble_frame(&pkt[1..]).unwrap();
        assert_eq!(decoded.cmd_type, CMD_DEV_INFO_REQ);
        assert_eq!(decoded.ble_request_id, 1);
        assert_eq!(decoded.cmd_id, None);
        assert!(decoded.payload.is_empty());
    }

    #[test]
    fn state_req_single_packet_and_crc() {
        let pkts = build_state_request(1, 1, 0xAD);
        assert_eq!(pkts.len(), 1);
        let (pkt, with_resp) = &pkts[0];
        assert!(*with_resp);
        assert_eq!(pkt[0], PKT_SINGLE);
        assert_eq!(pkt.len(), 17);
        let decoded = decode_ble_frame(&pkt[1..]).unwrap();
        assert_eq!(decoded.cmd_type, CMD_STATE_REQ);
        assert_eq!(decoded.ble_request_id, 1);
        assert_eq!(decoded.cmd_id, Some(1));
    }

    #[test]
    fn set_params_chunks_and_reassembly() {
        let ctrl = Iq200Control {
            power: true,
            light_and_sound: LightAndSoundMode::Day,
            locked: true,
            raw_b0_bit7: true,
            filter_reset: true,
            ma_connected: true,
            auto_mode: true,
            set_timer: true,
            fan_speed: 4,
            timer_hours: 3,
        };
        let pkts = build_set_params_request(7, 9, &ctrl, 0x42).unwrap();
        assert_eq!(pkts.len(), 2);
        assert_eq!(pkts[0].0[0], PKT_FIRST);
        assert_eq!(pkts[0].0.len(), 20);
        assert!(!pkts[0].1);
        assert_eq!(pkts[1].0[0], PKT_LAST);
        assert_eq!(pkts[1].0.len(), 6);
        assert!(!pkts[1].1);

        let mut asm = BlePacketAssembler::new();
        assert!(asm.push(&pkts[0].0).unwrap().is_none());
        let inner = asm.push(&pkts[1].0).unwrap().unwrap();
        let decoded = decode_ble_frame(&inner).unwrap();
        assert_eq!(decoded.cmd_type, CMD_SET_PARAMS);
        assert_eq!(decoded.payload.len(), 8);
        // p[0] = 1 | (1<<1) | (3<<2) | (1<<4) | (1<<7) = 0x9F
        assert_eq!(decoded.payload[0], 0x9F);
        // p[1] TX = (1<<2) | (1<<3) | (1<<4) | (1<<5) = 0x3C (bits 0..1 always 0)
        assert_eq!(decoded.payload[1], 0x3C);
        assert_eq!(decoded.payload[2], 4);
        assert_eq!(decoded.payload[3], 3);
        assert_eq!(&decoded.payload[4..], &[0u8; 4]);
    }

    #[test]
    fn parse_rx_state_and_night_mode_and_pm25() {
        // RX auto=true (bit2=0x04), timer_on=true (bit3=0x08), speed=5, timer=2,
        // pm25=18, filter=90 days (7_776_000 s).
        let mut payload = [0u8; 21];
        payload[0] = 0b0001_1111; // power=1, sound=1, light=3 (DAY), locked=1
        payload[1] = 0b0000_1100; // auto=1 (bit2), timer_on=1 (bit3)
        payload[3] = 5;
        payload[4] = 2;
        payload[5..7].copy_from_slice(&18u16.to_le_bytes());
        payload[17..21].copy_from_slice(&(90u32 * 86_400).to_le_bytes());

        let inner = encode_inner_frame(CMD_STATE_RSP, 1, Some(1), &payload, 0xAD);
        let pkts = encode_ble_packets(&inner);
        assert_eq!(pkts.len(), 2);

        let mut asm = BlePacketAssembler::new();
        assert!(asm.push(&pkts[0].0).unwrap().is_none());
        let reassembled = asm.push(&pkts[1].0).unwrap().unwrap();
        let decoded = decode_ble_frame(&reassembled).unwrap();
        let st = parse_state_response(&decoded).unwrap();
        assert!(st.power);
        assert!(st.locked);
        assert!(st.auto_mode);
        assert!(st.timer_on);
        assert_eq!(st.light_and_sound, LightAndSoundMode::Day);
        assert_eq!(st.work_mode, WorkMode::Auto);
        assert_eq!(st.fan_speed, 5);
        assert_eq!(st.timer_hours, 2);
        assert_eq!(st.pm25, Some(18));
        assert_eq!(st.air_quality, AirQuality::Good);
        assert_eq!(st.filter_days_left, 90);
        assert_eq!(st.filter_percent_left, 50);

        // PM2.5 initializing sentinel 0x8000 + Night mode detection
        payload[0] = 0b0000_0101; // power=1, sound=0, light=1 (NIGHT)
        payload[1] = 0;
        payload[3] = 1;
        payload[5..7].copy_from_slice(&PM25_INITIALIZING_RAW.to_le_bytes());
        let inner2 = encode_inner_frame(CMD_STATE_RSP, 2, Some(2), &payload, 0xAD);
        let st2 = parse_state_response(&decode_ble_frame(&inner2).unwrap()).unwrap();
        assert_eq!(st2.work_mode, WorkMode::Night);
        assert_eq!(st2.pm25, None);
        assert_eq!(st2.air_quality, AirQuality::Initializing);
    }

    #[test]
    fn parse_dev_info_and_mfg_data() {
        let mut p = [0u8; 25];
        p[0] = 1;
        p[1..5].copy_from_slice(&0x8004u32.to_le_bytes());
        p[5..7].copy_from_slice(&0x0002u16.to_le_bytes());
        p[7..9].copy_from_slice(&0x0001u16.to_le_bytes());
        let inner = encode_inner_frame(CMD_DEV_INFO_RSP, 1, None, &p, 0xAD);
        let decoded = decode_ble_frame(&inner).unwrap();
        let info = parse_dev_info_response(&decoded).unwrap();
        assert_eq!(info.work_mode, 1);
        assert_eq!(info.device_type_raw, 0x8004);
        assert_eq!(info.firmware_version, 2);
        assert_eq!(info.firmware_version_hex, "0002");
        assert_eq!(info.hardware_version, Some(1));

        let example_mfg = [
            0x66, 0x55, 0x44, 0x33, 0x22, 0x11, 0x04, 0x80, 0x00, 0x00, 0x00,
        ];
        let adv = parse_manufacturer_data(&example_mfg).unwrap();
        assert_eq!(adv.family_code, 32772);
        assert_eq!(adv.subtype_code, 0);
        assert!(!adv.pairing_mode);
        assert_eq!(adv.mac_string, "11:22:33:44:55:66");
    }

    #[test]
    fn parse_rx_work_and_fan_time_counters() {
        let mut payload = [0u8; 21];
        payload[0] = 0x0F;
        payload[3] = 2;
        payload[9..13].copy_from_slice(&123_456u32.to_le_bytes());
        payload[13..17].copy_from_slice(&65_432u32.to_le_bytes());
        let inner = encode_inner_frame(CMD_STATE_RSP, 3, Some(4), &payload, 0xAD);
        let st = parse_state_response(&decode_ble_frame(&inner).unwrap()).unwrap();
        assert_eq!(st.work_time_secs, 123_456);
        assert_eq!(st.fan_time_secs, 65_432);
    }

    #[test]
    fn detect_iq_models() {
        assert_eq!(
            IqModel::detect(Some("Tion IQ200"), Some(512), None),
            IqModel::Iq200
        );
        assert_eq!(
            IqModel::detect(Some("Tion IQ_200"), Some(0), None),
            IqModel::Iq200
        );
        assert_eq!(IqModel::detect(None, None, Some(0x8012)), IqModel::Iq200);
        assert_eq!(
            IqModel::detect(Some("Tion IQ400"), Some(1024), None),
            IqModel::Iq400
        );
        assert_eq!(
            IqModel::detect(Some("Tion IQ 400"), Some(0), None),
            IqModel::Iq400
        );
        assert_eq!(
            IqModel::detect(Some("Breezer 4S"), Some(0), Some(0x8003)),
            IqModel::Unknown
        );
        assert!(!IqModel::Iq200.supports_voc());
        assert!(IqModel::Iq400.supports_voc());
        assert!(!IqModel::Unknown.supports_voc());
    }

    #[test]
    fn work_mode_transitions() {
        let mut ctrl = Iq200Control {
            power: true,
            light_and_sound: LightAndSoundMode::Night,
            locked: false,
            raw_b0_bit7: true,
            filter_reset: false,
            ma_connected: false,
            auto_mode: false,
            set_timer: false,
            fan_speed: 1,
            timer_hours: 0,
        };
        // Night -> Manual restores Day
        ctrl.set_work_mode(WorkMode::Manual);
        assert!(!ctrl.auto_mode);
        assert_eq!(ctrl.light_and_sound, LightAndSoundMode::Day);

        // Manual -> Auto
        ctrl.fan_speed = 4;
        ctrl.set_work_mode(WorkMode::Auto);
        assert!(ctrl.auto_mode);

        // Auto -> Manual clears auto_mode
        ctrl.set_work_mode(WorkMode::Manual);
        assert!(!ctrl.auto_mode);
        assert_eq!(ctrl.fan_speed, 4);

        // Manual -> Night forces speed=1 and Night light/sound
        ctrl.set_work_mode(WorkMode::Night);
        assert!(!ctrl.auto_mode);
        assert_eq!(ctrl.fan_speed, 1);
        assert_eq!(ctrl.light_and_sound, LightAndSoundMode::Night);
    }

    #[test]
    fn assembler_handles_edge_cases() {
        use crate::framing::{ProtoError, MAX_RX_BUFFER, PKT_MIDDLE};

        let mut asm = BlePacketAssembler::new();
        assert_eq!(asm.push(&[]).unwrap(), None);
        assert_eq!(asm.push(&[PKT_MIDDLE, 1, 2]).unwrap(), None);
        assert_eq!(asm.push(&[PKT_LAST, 3, 4]).unwrap(), None);

        // Unknown header resets active buffer
        assert_eq!(asm.push(&[PKT_FIRST, 0xAA, 0xBB]).unwrap(), None);
        assert_eq!(asm.push(&[0x11, 0xCC]).unwrap(), None);
        assert_eq!(asm.push(&[PKT_LAST, 0xDD]).unwrap(), None);

        // Buffer overflow triggers error and resets state
        assert_eq!(asm.push(&[PKT_FIRST, 0xAA]).unwrap(), None);
        let big = vec![0x55u8; MAX_RX_BUFFER + 1];
        let mut middle = vec![PKT_MIDDLE];
        middle.extend_from_slice(&big);
        assert_eq!(asm.push(&middle), Err(ProtoError::BufferOverflow));
    }

    #[test]
    fn validation_rejects_invalid_speed_and_timer() {
        let mut ctrl = Iq200Control {
            power: true,
            light_and_sound: LightAndSoundMode::Day,
            locked: false,
            raw_b0_bit7: false,
            filter_reset: false,
            ma_connected: false,
            auto_mode: false,
            set_timer: false,
            fan_speed: 7,
            timer_hours: 0,
        };
        assert_eq!(ctrl.encode_payload(), Err(ProtoError::InvalidFanSpeed(7)));
        ctrl.fan_speed = 3;
        ctrl.timer_hours = 25;
        assert_eq!(
            ctrl.encode_payload(),
            Err(ProtoError::InvalidTimerHours(25))
        );
    }

    #[test]
    fn cancel_timer_encodes_set_timer_bit_with_zero_hours() {
        let ctrl = Iq200Control {
            power: true,
            light_and_sound: LightAndSoundMode::Day,
            locked: false,
            raw_b0_bit7: true,
            filter_reset: false,
            ma_connected: true,
            auto_mode: false,
            set_timer: true,
            fan_speed: 2,
            timer_hours: 0,
        };
        let p = ctrl.encode_payload().unwrap();
        assert_eq!(p[0], 0x8F);
        assert_eq!(p[1], 0x28); // set_timer (bit 5) | ma_connected (bit 3)
        assert_eq!(p[3], 0x00);
    }

    #[test]
    fn parse_live_31b_post_reset_state_and_from_state_preserves_bits() {
        let payload: [u8; 31] = [
            0x8f, 0x14, 0x06, 0x01, 0x00, 0x00, 0x80, 0x00, 0x00, 0xe4, 0x94, 0x08, 0x04, 0xa9,
            0x1d, 0x43, 0x03, 0xff, 0x4d, 0xed, 0x00, 0xff, 0x4d, 0xed, 0x00, 0x50, 0x1e, 0x00,
            0x00, 0x00, 0x00,
        ];
        let inner = encode_inner_frame(CMD_STATE_RSP, 1, Some(75), &payload, 0xAD);
        let st = parse_state_response(&decode_ble_frame(&inner).unwrap()).unwrap();
        assert!(st.power);
        assert!(st.raw_b0_bit7);
        assert!(!st.filter_worn_out);
        assert!(!st.ma_connected);
        assert!(st.auto_mode);
        assert!(!st.timer_on);
        assert!(st.biosafety);
        assert_eq!(st.max_fan_speed, 6);
        assert_eq!(st.fan_speed, 1);
        assert_eq!(st.pm25, None);
        assert_eq!(st.filter_time_secs, 15_551_999);
        assert_eq!(st.filter_time_2_secs, Some(15_551_999));
        assert_eq!(st.resource_counter_raw, Some(7760));
        assert_eq!(st.errors, Some(0));

        let mut st_ma = st.clone();
        st_ma.ma_connected = true;
        let ctrl = Iq200Control::from(&st_ma);
        assert!(ctrl.raw_b0_bit7);
        assert!(ctrl.ma_connected);
        assert!(!ctrl.filter_reset);
        let raw = ctrl.encode_payload().unwrap();
        assert_eq!(raw, [0x8f, 0x18, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00]);
    }

    #[test]
    fn pm25_hold_across_periodic_0x8000_and_standby_reset() {
        let mut p = [0u8; 21];
        p[0] = 0b0000_1111; // power=1, day
        p[3] = 1;
        p[5..7].copy_from_slice(&PM25_INITIALIZING_RAW.to_le_bytes());

        let parse = |payload: &[u8; 21]| {
            let inner = encode_inner_frame(CMD_STATE_RSP, 1, Some(1), payload, 0xAD);
            parse_state_response(&decode_ble_frame(&inner).unwrap()).unwrap()
        };

        let mut held = None;

        // 1. Initial warm-up: stays None / Initializing
        let mut s1 = parse(&p);
        s1.apply_pm25_hold(&mut held);
        assert_eq!(s1.pm25, None);
        assert_eq!(s1.air_quality, AirQuality::Initializing);
        assert_eq!(held, None);

        // 2. Valid reading while powered on
        p[5..7].copy_from_slice(&14u16.to_le_bytes());
        let mut s2 = parse(&p);
        s2.apply_pm25_hold(&mut held);
        assert_eq!(s2.pm25, Some(14));
        assert_eq!(s2.air_quality, AirQuality::Good);
        assert_eq!(held, Some(14));

        // 3. Periodic 0x8000 while powered on: holds 14, keeps pm25_raw = 0x8000
        p[5..7].copy_from_slice(&PM25_INITIALIZING_RAW.to_le_bytes());
        let mut s3 = parse(&p);
        s3.apply_pm25_hold(&mut held);
        assert_eq!(s3.pm25_raw, PM25_INITIALIZING_RAW);
        assert_eq!(s3.pm25, Some(14));
        assert_eq!(s3.air_quality, AirQuality::Good);

        // 4. Standby resets held value and pm25
        p[0] &= !0x01; // power=0
        p[5..7].copy_from_slice(&14u16.to_le_bytes());
        let mut s4 = parse(&p);
        s4.apply_pm25_hold(&mut held);
        assert_eq!(s4.pm25, None);
        assert_eq!(s4.air_quality, AirQuality::Initializing);
        assert_eq!(held, None);

        // 5. Wake up with 0x8000: stays None until fresh reading
        p[0] |= 0x01; // power=1
        p[5..7].copy_from_slice(&PM25_INITIALIZING_RAW.to_le_bytes());
        let mut s5 = parse(&p);
        s5.apply_pm25_hold(&mut held);
        assert_eq!(s5.pm25, None);
        assert_eq!(s5.air_quality, AirQuality::Initializing);

        // 6. Fresh reading after wake up
        p[5..7].copy_from_slice(&40u16.to_le_bytes());
        let mut s6 = parse(&p);
        s6.apply_pm25_hold(&mut held);
        assert_eq!(s6.pm25, Some(40));
        assert_eq!(s6.air_quality, AirQuality::Medium);
    }
}
