use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use btleplug::api::{
    Central, CharPropFlags, Characteristic, Manager as _, Peripheral as _, ScanFilter, WriteType,
};
use btleplug::platform::{Adapter, Manager, Peripheral};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use tion_iq_proto::{
    build_dev_info_request, build_set_params_request, build_state_request, decode_ble_frame,
    hex_str, parse_dev_info_response, parse_manufacturer_data, parse_state_response,
    BlePacketAssembler, DecodedFrame, DeviceInfo, Iq200Control, Iq200State, IqModel,
    LightAndSoundMode, ProtoError, TionAdvInfo, WorkMode, CMD_DEV_INFO_RSP, CMD_STATE_RSP,
    NOTIFY_CHAR_UUID, SERVICE_UUID, WRITE_CHAR_UUID,
};
use tokio::time::timeout;
use tracing::{debug, warn};
use uuid::Uuid;

static NEXT_REQ_ID: AtomicU32 = AtomicU32::new(1);

fn next_ids(avoid_cmd_id: Option<u32>) -> (u32, u32, u8) {
    let seq = NEXT_REQ_ID.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    // SplitMix-style mixing so successive CLI invocations never reuse cmd_id.
    let mut x = nanos ^ ((seq as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    let ble_req_id = ((x as u32) & 0x7FFF_FFFF).max(1);

    let mut y = x.rotate_left(17).wrapping_add(0x94D0_49BB_1331_11EB);
    y ^= y >> 31;
    let mut cmd_id = ((y as u32) & 0x7FFF_FFFF).max(1);
    if Some(cmd_id) == avoid_cmd_id {
        cmd_id = cmd_id.wrapping_add(1).max(1);
    }
    let random = ((y >> 40) as u8) | 1;
    (ble_req_id, cmd_id, random)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredDevice {
    pub id: String,
    pub local_name: Option<String>,
    pub rssi: Option<i16>,
    pub services: Vec<String>,
    pub tion_adv: Option<TionAdvInfo>,
    pub model: IqModel,
    pub is_tion_iq: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ControlPatch {
    pub power: Option<bool>,
    pub fan_speed: Option<u8>,
    pub mode: Option<WorkMode>,
    pub light_and_sound: Option<LightAndSoundMode>,
    pub locked: Option<bool>,
    pub timer_hours: Option<u8>,
    #[serde(default)]
    pub reset_filter: Option<bool>,
}

impl ControlPatch {
    pub fn validate(&self) -> Result<()> {
        if let Some(speed) = self.fan_speed {
            if !(1..=6).contains(&speed) {
                return Err(anyhow!(ProtoError::InvalidFanSpeed(speed)));
            }
        }
        if let Some(hours) = self.timer_hours {
            if hours > 24 {
                return Err(anyhow!(ProtoError::InvalidTimerHours(hours)));
            }
        }
        Ok(())
    }

    pub fn merge(&mut self, other: ControlPatch) {
        if let Some(v) = other.power {
            self.power = Some(v);
        }
        if let Some(v) = other.fan_speed {
            self.fan_speed = Some(v);
        }
        if let Some(v) = other.mode {
            self.mode = Some(v);
        }
        if let Some(v) = other.light_and_sound {
            self.light_and_sound = Some(v);
        }
        if let Some(v) = other.locked {
            self.locked = Some(v);
        }
        if let Some(v) = other.timer_hours {
            self.timer_hours = Some(v);
        }
        if let Some(v) = other.reset_filter {
            self.reset_filter = Some(v);
        }
    }

    pub fn has_non_power_changes(&self) -> bool {
        self.fan_speed.is_some()
            || self.mode.is_some()
            || self.light_and_sound.is_some()
            || self.locked.is_some()
            || self.timer_hours.is_some()
            || self.reset_filter == Some(true)
    }

    pub fn apply_to(&self, ctrl: &mut Iq200Control) -> Result<()> {
        self.validate()?;
        if let Some(power) = self.power {
            ctrl.power = power;
        }
        if let Some(mode) = self.mode {
            ctrl.set_work_mode(mode);
        } else if self.fan_speed.is_some() && ctrl.auto_mode {
            // Setting an explicit fan speed implies leaving Auto mode so the purifier honors it.
            ctrl.auto_mode = false;
        }
        if let Some(ls) = self.light_and_sound {
            ctrl.light_and_sound = ls;
        }
        if let Some(speed) = self.fan_speed {
            ctrl.fan_speed = speed;
        }
        if let Some(locked) = self.locked {
            ctrl.locked = locked;
        }
        if let Some(hours) = self.timer_hours {
            ctrl.set_timer = true;
            ctrl.timer_hours = hours;
        }
        if let Some(rf) = self.reset_filter {
            ctrl.filter_reset = rf;
        }
        ctrl.validate().map_err(|e| anyhow!(e))
    }
}

fn classify_peripheral(
    id: String,
    pr: btleplug::api::PeripheralProperties,
    svc_uuid: Uuid,
) -> DiscoveredDevice {
    let tion_adv = pr
        .manufacturer_data
        .get(&0xFFFF)
        .and_then(|bytes| parse_manufacturer_data(bytes));
    let is_breezer = tion_adv.as_ref().is_some_and(|a| a.family_code == 32771);
    let iq_subtype = tion_adv
        .as_ref()
        .filter(|a| a.family_code == 32772)
        .map(|a| a.subtype_code);
    let model = if is_breezer {
        IqModel::Unknown
    } else {
        IqModel::detect(pr.local_name.as_deref(), iq_subtype, None)
    };
    let svc_hit = pr.services.contains(&svc_uuid);
    let is_tion_iq = !is_breezer
        && matches!(model, IqModel::Iq200 | IqModel::Iq400)
        && (svc_hit || tion_adv.is_some() || pr.local_name.is_some());
    DiscoveredDevice {
        id,
        local_name: pr.local_name,
        rssi: pr.rssi,
        services: pr.services.iter().map(|u| u.to_string()).collect(),
        tion_adv,
        model,
        is_tion_iq,
    }
}

pub struct TionBleClient {
    adapter: Adapter,
    device_filter: Option<String>,
    scan_timeout: Duration,
}

impl TionBleClient {
    pub async fn new(device_filter: Option<String>, scan_secs: u64) -> Result<Self> {
        let manager = Manager::new().await.context("create btleplug Manager")?;
        let adapters = manager.adapters().await.context("list BLE adapters")?;
        let adapter = adapters
            .into_iter()
            .next()
            .ok_or_else(|| anyhow!("no Bluetooth adapter found"))?;
        Ok(Self {
            adapter,
            device_filter,
            scan_timeout: Duration::from_secs(scan_secs),
        })
    }

    pub async fn scan(&self) -> Result<Vec<DiscoveredDevice>> {
        self.adapter
            .start_scan(ScanFilter::default())
            .await
            .context("start BLE scan")?;
        tokio::time::sleep(self.scan_timeout).await;
        let _ = self.adapter.stop_scan().await;

        let svc_uuid = Uuid::parse_str(SERVICE_UUID)?;
        let peripherals = self.adapter.peripherals().await?;
        let mut out = Vec::with_capacity(peripherals.len());
        for p in peripherals {
            if let Some(pr) = p.properties().await.ok().flatten() {
                out.push(classify_peripheral(p.id().to_string(), pr, svc_uuid));
            }
        }
        out.sort_by(|a, b| b.rssi.unwrap_or(i16::MIN).cmp(&a.rssi.unwrap_or(i16::MIN)));
        Ok(out)
    }

    async fn find_target(&self) -> Result<(Peripheral, DiscoveredDevice)> {
        let svc_uuid = Uuid::parse_str(SERVICE_UUID)?;
        self.adapter
            .start_scan(ScanFilter {
                services: vec![svc_uuid],
            })
            .await
            .context("start filtered BLE scan")?;

        let deadline = tokio::time::Instant::now() + self.scan_timeout;
        let filter_lc = self.device_filter.as_ref().map(|s| s.to_lowercase());

        loop {
            let peripherals = self.adapter.peripherals().await?;
            let mut best: Option<(i16, Peripheral, DiscoveredDevice)> = None;
            for p in peripherals {
                let Some(pr) = p.properties().await.ok().flatten() else {
                    continue;
                };
                let dev = classify_peripheral(p.id().to_string(), pr, svc_uuid);
                let name_lc = dev.local_name.as_deref().unwrap_or("").to_lowercase();
                let mac_lc = dev
                    .tion_adv
                    .as_ref()
                    .map(|a| a.mac_string.to_lowercase())
                    .unwrap_or_default();

                let matched = if let Some(q) = &filter_lc {
                    dev.id.to_lowercase().contains(q) || name_lc.contains(q) || mac_lc.contains(q)
                } else {
                    dev.is_tion_iq
                };

                if matched {
                    let rssi = dev.rssi.unwrap_or(i16::MIN);
                    if best.as_ref().is_none_or(|(b_rssi, _, _)| rssi > *b_rssi) {
                        best = Some((rssi, p, dev));
                    }
                }
            }
            if let Some((_, p, dev)) = best {
                let _ = self.adapter.stop_scan().await;
                return Ok((p, dev));
            }
            if tokio::time::Instant::now() >= deadline {
                let _ = self.adapter.stop_scan().await;
                bail!(
                    "Tion IQ 200/400 not found within {}s (filter={:?})",
                    self.scan_timeout.as_secs(),
                    self.device_filter
                );
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    async fn connect_and_chars(
        &self,
    ) -> Result<(Peripheral, DiscoveredDevice, Characteristic, Characteristic)> {
        let (p, dev) = self.find_target().await?;
        timeout(Duration::from_secs(20), p.connect())
            .await
            .map_err(|_| anyhow!("BLE connect timed out"))??;

        let res: Result<(Characteristic, Characteristic)> = async {
            timeout(Duration::from_secs(15), p.discover_services())
                .await
                .map_err(|_| anyhow!("discover_services timed out"))??;

            let svc_uuid = Uuid::parse_str(SERVICE_UUID)?;
            let write_uuid = Uuid::parse_str(WRITE_CHAR_UUID)?;
            let notify_uuid = Uuid::parse_str(NOTIFY_CHAR_UUID)?;

            let svc = p
                .services()
                .into_iter()
                .find(|s| s.uuid == svc_uuid)
                .ok_or_else(|| anyhow!("Tion GATT service {SERVICE_UUID} not found"))?;
            let write_ch = svc
                .characteristics
                .iter()
                .find(|c| c.uuid == write_uuid)
                .cloned()
                .ok_or_else(|| anyhow!("Write characteristic {WRITE_CHAR_UUID} not found"))?;
            let notify_ch = svc
                .characteristics
                .iter()
                .find(|c| c.uuid == notify_uuid)
                .cloned()
                .ok_or_else(|| anyhow!("Notify characteristic {NOTIFY_CHAR_UUID} not found"))?;

            timeout(Duration::from_secs(8), p.subscribe(&notify_ch))
                .await
                .map_err(|_| anyhow!("subscribe timed out"))??;

            Ok((write_ch, notify_ch))
        }
        .await;

        match res {
            Ok((w, n)) => Ok((p, dev, w, n)),
            Err(e) => {
                let _ = timeout(Duration::from_secs(3), p.disconnect()).await;
                Err(e)
            }
        }
    }

    async fn send_and_wait_frame(
        p: &Peripheral,
        write_ch: &Characteristic,
        notify_uuid: Uuid,
        packets: &[(Vec<u8>, bool)],
        expected_cmd: u16,
    ) -> Result<DecodedFrame> {
        let mut stream = p.notifications().await?;
        for (idx, (pkt, with_resp)) in packets.iter().enumerate() {
            let wt = if *with_resp && write_ch.properties.contains(CharPropFlags::WRITE) {
                WriteType::WithResponse
            } else if write_ch
                .properties
                .contains(CharPropFlags::WRITE_WITHOUT_RESPONSE)
            {
                WriteType::WithoutResponse
            } else {
                WriteType::WithResponse
            };
            debug!(
                "TX chunk #{idx} ({:?}, {}B): {}",
                wt,
                pkt.len(),
                hex_str(pkt)
            );
            timeout(Duration::from_secs(8), p.write(write_ch, pkt, wt))
                .await
                .map_err(|_| anyhow!("BLE write timed out on chunk {idx}"))??;
            if idx + 1 < packets.len() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }

        let mut asm = BlePacketAssembler::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
        loop {
            let remaining = deadline
                .checked_duration_since(tokio::time::Instant::now())
                .unwrap_or(Duration::ZERO);
            if remaining.is_zero() {
                bail!("timed out waiting for response 0x{expected_cmd:04X}");
            }
            match timeout(remaining, stream.next()).await {
                Ok(Some(notif)) => {
                    if notif.uuid != notify_uuid {
                        continue;
                    }
                    debug!(
                        "RX chunk ({}B): {}",
                        notif.value.len(),
                        hex_str(&notif.value)
                    );
                    if let Some(inner) = asm.push(&notif.value)? {
                        match decode_ble_frame(&inner) {
                            Ok(frame) if frame.cmd_type == expected_cmd => return Ok(frame),
                            Ok(other) => {
                                debug!("ignoring unrelated frame cmd=0x{:04X}", other.cmd_type);
                            }
                            Err(e) => {
                                warn!("invalid incoming frame ({e}): {}", hex_str(&inner));
                            }
                        }
                    }
                }
                Ok(None) => bail!("BLE notification stream closed unexpectedly"),
                Err(_) => bail!("timed out waiting for response 0x{expected_cmd:04X}"),
            }
        }
    }

    pub async fn inspect_gatt(&self) -> Result<String> {
        let (p, dev, _, _) = self.connect_and_chars().await?;
        let mut out = format!(
            "Target: {} (name={:?}, rssi={:?}, adv={:?})\n",
            dev.id, dev.local_name, dev.rssi, dev.tion_adv
        );
        for svc in p.services() {
            out.push_str(&format!("SERVICE {} (primary={})\n", svc.uuid, svc.primary));
            for ch in svc.characteristics {
                out.push_str(&format!("  CHAR {} props={:?}\n", ch.uuid, ch.properties));
            }
        }
        let _ = timeout(Duration::from_secs(5), p.disconnect()).await;
        Ok(out)
    }

    pub async fn get_info(&self) -> Result<(DiscoveredDevice, DeviceInfo)> {
        let (p, dev, write_ch, notify_ch) = self.connect_and_chars().await?;
        let (req_id, _, rand) = next_ids(None);
        let pkts = build_dev_info_request(req_id, rand);
        let res = Self::send_and_wait_frame(&p, &write_ch, notify_ch.uuid, &pkts, CMD_DEV_INFO_RSP)
            .await
            .and_then(|f| parse_dev_info_response(&f).map_err(|e| anyhow!(e)));
        let _ = timeout(Duration::from_secs(5), p.disconnect()).await;
        res.map(|info| (dev, info))
    }

    pub async fn get_state(&self) -> Result<(DiscoveredDevice, Iq200State)> {
        let (p, dev, write_ch, notify_ch) = self.connect_and_chars().await?;
        let (req_id, cmd_id, rand) = next_ids(None);
        let pkts = build_state_request(req_id, cmd_id, rand);
        let res = Self::send_and_wait_frame(&p, &write_ch, notify_ch.uuid, &pkts, CMD_STATE_RSP)
            .await
            .and_then(|f| parse_state_response(&f).map_err(|e| anyhow!(e)));
        let _ = timeout(Duration::from_secs(5), p.disconnect()).await;
        res.map(|st| (dev, st))
    }

    pub async fn apply_control(
        &self,
        patch: ControlPatch,
    ) -> Result<(DiscoveredDevice, Iq200State)> {
        patch.validate()?;
        let (p, dev, write_ch, notify_ch) = self.connect_and_chars().await?;
        let res = async {
            let (req_id, cmd_id, rand) = next_ids(None);
            let req_pkts = build_state_request(req_id, cmd_id, rand);
            let frame =
                Self::send_and_wait_frame(&p, &write_ch, notify_ch.uuid, &req_pkts, CMD_STATE_RSP)
                    .await?;
            let mut last_cmd_id = frame.cmd_id;
            let mut current = parse_state_response(&frame).map_err(|e| anyhow!(e))?;

            // Waking IQ 200 from standby (power=false -> true) restores saved ON settings on the MCU
            // and overrides mode/speed/LED/lock in the wake packet; apply them in a second step.
            if !current.power && patch.power == Some(true) && patch.has_non_power_changes() {
                let mut wake_ctrl = Iq200Control::from(&current);
                wake_ctrl.power = true;
                let (w_req, w_cmd, w_rand) = next_ids(last_cmd_id);
                let wake_pkts = build_set_params_request(w_req, w_cmd, &wake_ctrl, w_rand)
                    .map_err(|e| anyhow!(e))?;
                let _ = Self::send_and_wait_frame(
                    &p,
                    &write_ch,
                    notify_ch.uuid,
                    &wake_pkts,
                    CMD_STATE_RSP,
                )
                .await?;
                last_cmd_id = Some(w_cmd);
                tokio::time::sleep(Duration::from_millis(700)).await;

                let (r_req, r_cmd, r_rand) = next_ids(last_cmd_id);
                let r_pkts = build_state_request(r_req, r_cmd, r_rand);
                let woke_frame = Self::send_and_wait_frame(
                    &p,
                    &write_ch,
                    notify_ch.uuid,
                    &r_pkts,
                    CMD_STATE_RSP,
                )
                .await?;
                if let Some(id) = woke_frame.cmd_id {
                    last_cmd_id = Some(id);
                }
                current = parse_state_response(&woke_frame).map_err(|e| anyhow!(e))?;
            }

            let mut ctrl = Iq200Control::from(&current);
            patch.apply_to(&mut ctrl)?;

            let (set_req_id, set_cmd_id, set_rand) = next_ids(last_cmd_id);
            let set_pkts = build_set_params_request(set_req_id, set_cmd_id, &ctrl, set_rand)
                .map_err(|e| anyhow!(e))?;
            let _ack =
                Self::send_and_wait_frame(&p, &write_ch, notify_ch.uuid, &set_pkts, CMD_STATE_RSP)
                    .await?;

            // IQ 200 FW 0001 echoes pre-apply state in the immediate SET_PARAMS reply;
            // wait briefly and re-poll STATE_REQ to confirm the applied state.
            tokio::time::sleep(Duration::from_millis(600)).await;
            let (poll_req, poll_cmd, poll_rand) = next_ids(Some(set_cmd_id));
            let poll_pkts = build_state_request(poll_req, poll_cmd, poll_rand);
            let confirmed =
                Self::send_and_wait_frame(&p, &write_ch, notify_ch.uuid, &poll_pkts, CMD_STATE_RSP)
                    .await?;
            let updated = parse_state_response(&confirmed).map_err(|e| anyhow!(e))?;
            Ok((dev, updated))
        }
        .await;
        let _ = timeout(Duration::from_secs(5), p.disconnect()).await;
        res
    }
}
