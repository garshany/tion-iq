use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use rumqttc::{AsyncClient, Event, Incoming, LastWill, MqttOptions, Outgoing, QoS};
use serde::Serialize;
use serde_json::json;
use tion_iq_proto::{Iq200State, IqModel, LightAndSoundMode, WorkMode};
use tokio::sync::{mpsc, watch};
use tracing::{error, info, warn};

use crate::ble::ControlPatch;
use crate::http::AppState;

const COMMAND_COALESCE_WINDOW: Duration = Duration::from_millis(150);

#[derive(Clone)]
pub struct MqttConfig {
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
    pub ha_prefix: String,
    pub node_id: String,
    pub device_name: String,
    pub model: IqModel,
    pub fw_version: Option<String>,
}

#[derive(Debug, Clone)]
pub enum MqttOutbound {
    State(Iq200State),
    Availability(&'static str),
}

#[derive(Serialize)]
struct MqttStatePayload<'a> {
    power: &'static str,
    fan_speed: u8,
    preset_mode: &'static str,
    pm25: Option<u16>,
    air_quality: &'a str,
    filter_days_left: u32,
    filter_percent_left: u8,
    filter_replace_needed: &'static str,
    biosafety: &'static str,
    voc_raw: u16,
    work_time_hours: f64,
    child_lock: &'static str,
    light_sound: Option<&'static str>,
    timer_hours: u8,
}

fn state_to_json(st: &Iq200State) -> String {
    let preset = match st.work_mode {
        WorkMode::Manual => "manual",
        WorkMode::Auto => "auto",
        WorkMode::Night => "night",
    };
    let aq = match st.air_quality {
        tion_iq_proto::AirQuality::Initializing => "initializing",
        tion_iq_proto::AirQuality::Good => "good",
        tion_iq_proto::AirQuality::Medium => "medium",
        tion_iq_proto::AirQuality::Bad => "bad",
    };
    let light_sound = match st.light_and_sound {
        LightAndSoundMode::Custom { .. } => None,
        mode => Some(mode.label()),
    };
    let work_time_hours = ((st.work_time_secs as f64) / 360.0).round() / 10.0;
    let payload = MqttStatePayload {
        power: if st.power { "ON" } else { "OFF" },
        fan_speed: if st.power { st.fan_speed } else { 0 },
        preset_mode: preset,
        pm25: st.pm25,
        air_quality: aq,
        filter_days_left: st.filter_days_left,
        filter_percent_left: st.filter_percent_left,
        filter_replace_needed: if st.filter_worn_out { "ON" } else { "OFF" },
        biosafety: if st.biosafety { "ON" } else { "OFF" },
        voc_raw: st.voc_raw,
        work_time_hours,
        child_lock: if st.locked { "ON" } else { "OFF" },
        light_sound,
        timer_hours: if st.timer_on { st.timer_hours } else { 0 },
    };
    serde_json::to_string(&payload).unwrap_or_default()
}

pub async fn run_mqtt_bridge(
    cfg: MqttConfig,
    app: Arc<AppState>,
    mut outbound_rx: mpsc::Receiver<MqttOutbound>,
    mut shutdown_rx: watch::Receiver<bool>,
) -> Result<()> {
    let base = format!("tion_iq200/{}", cfg.node_id);
    let avail_topic = format!("{base}/availability");
    let state_topic = format!("{base}/state");
    let ha_birth_topic = format!("{}/status", cfg.ha_prefix.trim_end_matches('/'));

    let mut opts = MqttOptions::new(format!("tion-iq-{}", cfg.node_id), &cfg.host, cfg.port);
    opts.set_keep_alive(Duration::from_secs(30));
    opts.set_last_will(LastWill::new(
        &avail_topic,
        "offline",
        QoS::AtLeastOnce,
        true,
    ));
    if let Some(u) = &cfg.username {
        opts.set_credentials(u, cfg.password.as_deref().unwrap_or(""));
    }

    let (client, mut eventloop) = AsyncClient::new(opts, 64);
    let (cmd_tx, mut cmd_rx) = mpsc::channel::<(String, String)>(32);

    let cmd_client = client.clone();
    let cmd_app = app.clone();
    let cmd_base = base.clone();
    let cmd_avail_topic = avail_topic.clone();
    let cmd_state_topic = state_topic.clone();
    let cmd_handle = tokio::spawn(async move {
        while let Some((topic, payload)) = cmd_rx.recv().await {
            let Some(mut merged) = parse_mqtt_command(&cmd_base, &topic, &payload) else {
                warn!("ignoring unknown/invalid MQTT command {topic}={payload:?}");
                continue;
            };

            let deadline = tokio::time::Instant::now() + COMMAND_COALESCE_WINDOW;
            while let Ok(Some((next_topic, next_payload))) =
                tokio::time::timeout_at(deadline, cmd_rx.recv()).await
            {
                if let Some(next_patch) = parse_mqtt_command(&cmd_base, &next_topic, &next_payload)
                {
                    merged.merge(next_patch);
                } else {
                    warn!("ignoring unknown/invalid coalesced MQTT command {next_topic}={next_payload:?}");
                }
            }

            info!("applying MQTT command patch={merged:?}");
            let _guard = cmd_app.ble_lock.lock().await;
            match cmd_app.ble.apply_control(merged).await {
                Ok((dev, updated)) => {
                    info!(
                        "MQTT command applied -> power={} mode={:?} speed={} light={:?} lock={} timer={}h",
                        updated.power,
                        updated.work_mode,
                        updated.fan_speed,
                        updated.light_and_sound,
                        updated.locked,
                        updated.timer_hours
                    );
                    *cmd_app.last_device.lock().await = Some(dev);
                    *cmd_app.last_state.lock().await = Some(updated.clone());
                    let body = state_to_json(&updated);
                    if let Err(e) = cmd_client
                        .publish(&cmd_avail_topic, QoS::AtLeastOnce, true, "online")
                        .await
                    {
                        warn!("failed to publish MQTT availability after command: {e}");
                    }
                    if let Err(e) = cmd_client
                        .publish(&cmd_state_topic, QoS::AtLeastOnce, true, body)
                        .await
                    {
                        warn!("failed to publish MQTT state after command: {e}");
                    }
                }
                Err(e) => {
                    error!("MQTT command BLE failure ({topic}): {e:#}");
                }
            }
        }
    });

    let pub_client = client.clone();
    let pub_avail_topic = avail_topic.clone();
    let pub_state_topic = state_topic.clone();
    let pub_handle = tokio::spawn(async move {
        while let Some(msg) = outbound_rx.recv().await {
            match msg {
                MqttOutbound::Availability(status) => {
                    if let Err(e) = pub_client
                        .publish(&pub_avail_topic, QoS::AtLeastOnce, true, status)
                        .await
                    {
                        warn!("failed to publish MQTT availability ({status}): {e}");
                    }
                }
                MqttOutbound::State(st) => {
                    let body = state_to_json(&st);
                    if let Err(e) = pub_client
                        .publish(&pub_state_topic, QoS::AtLeastOnce, true, body)
                        .await
                    {
                        warn!("failed to publish polled MQTT state: {e}");
                    }
                }
            }
        }
    });

    let cfg = Arc::new(cfg);

    loop {
        if *shutdown_rx.borrow() {
            break;
        }
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            res = eventloop.poll() => {
                match res {
                    Ok(Event::Incoming(Incoming::Publish(p))) => {
                        let payload = String::from_utf8_lossy(&p.payload).trim().to_string();
                        if p.topic == ha_birth_topic {
                            if payload.eq_ignore_ascii_case("online") {
                                info!(
                                    "Home Assistant birth detected on {}; republishing discovery",
                                    ha_birth_topic
                                );
                                spawn_announce_online(
                                    client.clone(),
                                    cfg.clone(),
                                    base.clone(),
                                    avail_topic.clone(),
                                    state_topic.clone(),
                                    app.clone(),
                                    false,
                                );
                            }
                        } else if let Err(e) = cmd_tx.try_send((p.topic, payload)) {
                            warn!("dropping MQTT command (command queue full/closed): {e}");
                        }
                    }
                    Ok(Event::Incoming(Incoming::ConnAck(_))) => {
                        info!("connected to MQTT broker {}:{}", cfg.host, cfg.port);
                        spawn_announce_online(
                            client.clone(),
                            cfg.clone(),
                            base.clone(),
                            avail_topic.clone(),
                            state_topic.clone(),
                            app.clone(),
                            true,
                        );
                    }
                    Ok(_) => {}
                    Err(e) => {
                        warn!("MQTT eventloop error: {e}; reconnecting in 5s");
                        tokio::select! {
                            _ = shutdown_rx.changed() => {
                                if *shutdown_rx.borrow() {
                                    break;
                                }
                            }
                            _ = tokio::time::sleep(Duration::from_secs(5)) => {}
                        }
                    }
                }
            }
        }
    }

    // Publish offline availability and poll briefly so the broker receives it before exit.
    let offline_client = client.clone();
    let offline_topic = avail_topic.clone();
    tokio::spawn(async move {
        let _ = offline_client
            .publish(&offline_topic, QoS::AtLeastOnce, true, "offline")
            .await;
    });
    let flush_deadline = tokio::time::Instant::now() + Duration::from_millis(500);
    while tokio::time::Instant::now() < flush_deadline {
        let rem = flush_deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(rem, eventloop.poll()).await {
            Ok(Ok(Event::Outgoing(Outgoing::Publish(_)))) => {
                // Give TCP write one more short tick to receive PubAck/flush.
                let _ = tokio::time::timeout(Duration::from_millis(80), eventloop.poll()).await;
                break;
            }
            Ok(Ok(_)) => continue,
            _ => break,
        }
    }

    cmd_handle.abort();
    pub_handle.abort();
    Ok(())
}

fn spawn_announce_online(
    client: AsyncClient,
    cfg: Arc<MqttConfig>,
    base: String,
    avail_topic: String,
    state_topic: String,
    app: Arc<AppState>,
    subscribe: bool,
) {
    tokio::spawn(async move {
        if subscribe {
            let cmd_sub = format!("{base}/cmd/#");
            if let Err(e) = client.subscribe(&cmd_sub, QoS::AtLeastOnce).await {
                warn!("failed to subscribe to {cmd_sub}: {e}");
            }
            let ha_birth = format!("{}/status", cfg.ha_prefix.trim_end_matches('/'));
            if let Err(e) = client.subscribe(&ha_birth, QoS::AtLeastOnce).await {
                warn!("failed to subscribe to {ha_birth}: {e}");
            }
        }
        if let Err(e) = publish_discovery(&client, &cfg, &base, &avail_topic, &state_topic).await {
            warn!("failed to publish HA discovery: {e:#}");
        }
        if let Err(e) = client
            .publish(&avail_topic, QoS::AtLeastOnce, true, "online")
            .await
        {
            warn!("failed to publish MQTT availability: {e}");
        }
        if let Some(st) = app.last_state.lock().await.clone() {
            let body = state_to_json(&st);
            if let Err(e) = client
                .publish(&state_topic, QoS::AtLeastOnce, true, body)
                .await
            {
                warn!("failed to republish cached MQTT state: {e}");
            }
        }
    });
}

fn parse_bool_payload(payload: &str) -> Option<bool> {
    if payload.eq_ignore_ascii_case("ON") || payload == "1" || payload.eq_ignore_ascii_case("true")
    {
        Some(true)
    } else if payload.eq_ignore_ascii_case("OFF")
        || payload == "0"
        || payload.eq_ignore_ascii_case("false")
    {
        Some(false)
    } else {
        None
    }
}

fn parse_finite_rounded(payload: &str) -> Option<i64> {
    let v: f64 = payload.trim().parse().ok()?;
    if !v.is_finite() {
        return None;
    }
    let rounded = v.round();
    if rounded < (i64::MIN as f64) || rounded > (i64::MAX as f64) {
        return None;
    }
    Some(rounded as i64)
}

fn parse_mqtt_command(base: &str, topic: &str, payload: &str) -> Option<ControlPatch> {
    let suffix = topic.strip_prefix(base)?;
    let mut patch = ControlPatch::default();
    match suffix {
        "/cmd/power" => {
            patch.power = Some(parse_bool_payload(payload)?);
            Some(patch)
        }
        "/cmd/speed" => {
            let n = parse_finite_rounded(payload)?;
            if n <= 0 {
                patch.power = Some(false);
            } else {
                patch.power = Some(true);
                patch.fan_speed = Some(n.clamp(1, 6) as u8);
            }
            Some(patch)
        }
        "/cmd/preset" => {
            patch.mode = Some(match payload.to_lowercase().as_str() {
                "auto" => WorkMode::Auto,
                "night" => WorkMode::Night,
                "manual" => WorkMode::Manual,
                _ => return None,
            });
            Some(patch)
        }
        "/cmd/lock" => {
            patch.locked = Some(parse_bool_payload(payload)?);
            Some(patch)
        }
        "/cmd/light_sound" => {
            patch.light_and_sound = Some(match payload.to_lowercase().as_str() {
                "day" => LightAndSoundMode::Day,
                "evening" => LightAndSoundMode::Evening,
                "night_light" => LightAndSoundMode::NightLight,
                "night" => LightAndSoundMode::Night,
                _ => return None,
            });
            Some(patch)
        }
        "/cmd/timer" => {
            let n = parse_finite_rounded(payload)?;
            if !(0..=24).contains(&n) {
                return None;
            }
            patch.timer_hours = Some(n as u8);
            Some(patch)
        }
        "/cmd/reset_filter" => {
            if payload.eq_ignore_ascii_case("PRESS")
                || payload == "1"
                || payload.eq_ignore_ascii_case("true")
                || payload.eq_ignore_ascii_case("ON")
            {
                patch.reset_filter = Some(true);
                Some(patch)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn build_discovery_entries(
    cfg: &MqttConfig,
    base: &str,
    avail_topic: &str,
    state_topic: &str,
) -> Vec<(String, serde_json::Value)> {
    let dev_id = format!("tion_iq200_{}", cfg.node_id);
    let prefix = cfg.ha_prefix.trim_end_matches('/');
    let mut device = json!({
        "identifiers": [dev_id],
        "name": cfg.device_name,
        "manufacturer": "Tion",
        "model": cfg.model.display_name()
    });
    if let Some(fw) = &cfg.fw_version {
        device["sw_version"] = json!(fw);
    }

    let mut entries = vec![
        (
            format!("{prefix}/fan/{dev_id}/purifier/config"),
            json!({
                "name": serde_json::Value::Null,
                "unique_id": format!("{dev_id}_purifier"),
                "device": device,
                "availability_topic": avail_topic,
                "state_topic": state_topic,
                "state_value_template": "{{ value_json.power }}",
                "command_topic": format!("{base}/cmd/power"),
                "percentage_state_topic": state_topic,
                "percentage_value_template": "{{ value_json.fan_speed }}",
                "percentage_command_topic": format!("{base}/cmd/speed"),
                "speed_range_min": 1,
                "speed_range_max": 6,
                "preset_mode_state_topic": state_topic,
                "preset_mode_value_template": "{{ value_json.preset_mode }}",
                "preset_mode_command_topic": format!("{base}/cmd/preset"),
                "preset_modes": ["manual", "auto", "night"]
            }),
        ),
        (
            format!("{prefix}/sensor/{dev_id}/pm25/config"),
            json!({
                "name": "PM2.5",
                "unique_id": format!("{dev_id}_pm25"),
                "device": device,
                "availability_topic": avail_topic,
                "state_topic": state_topic,
                "value_template": "{{ value_json.pm25 if value_json.pm25 is not none else None }}",
                "device_class": "pm25",
                "unit_of_measurement": "µg/m³",
                "state_class": "measurement"
            }),
        ),
        (
            format!("{prefix}/sensor/{dev_id}/air_quality/config"),
            json!({
                "name": "Air quality",
                "unique_id": format!("{dev_id}_air_quality"),
                "device": device,
                "availability_topic": avail_topic,
                "state_topic": state_topic,
                "value_template": "{{ value_json.air_quality }}",
                "device_class": "enum",
                "options": ["initializing", "good", "medium", "bad"]
            }),
        ),
        (
            format!("{prefix}/sensor/{dev_id}/filter_days/config"),
            json!({
                "name": "Filter days left",
                "unique_id": format!("{dev_id}_filter_days"),
                "device": device,
                "availability_topic": avail_topic,
                "state_topic": state_topic,
                "value_template": "{{ value_json.filter_days_left }}",
                "unit_of_measurement": "d",
                "entity_category": "diagnostic"
            }),
        ),
        (
            format!("{prefix}/sensor/{dev_id}/filter_percent/config"),
            json!({
                "name": "Filter remaining",
                "unique_id": format!("{dev_id}_filter_percent"),
                "device": device,
                "availability_topic": avail_topic,
                "state_topic": state_topic,
                "value_template": "{{ value_json.filter_percent_left }}",
                "unit_of_measurement": "%",
                "entity_category": "diagnostic"
            }),
        ),
        (
            format!("{prefix}/binary_sensor/{dev_id}/filter_replace/config"),
            json!({
                "name": "Filter replacement",
                "unique_id": format!("{dev_id}_filter_replace"),
                "device": device,
                "availability_topic": avail_topic,
                "state_topic": state_topic,
                "value_template": "{{ value_json.filter_replace_needed }}",
                "payload_on": "ON",
                "payload_off": "OFF",
                "device_class": "problem",
                "entity_category": "diagnostic"
            }),
        ),
        (
            format!("{prefix}/binary_sensor/{dev_id}/biosafety/config"),
            json!({
                "name": "BioSafety",
                "unique_id": format!("{dev_id}_biosafety"),
                "device": device,
                "availability_topic": avail_topic,
                "state_topic": state_topic,
                "value_template": "{{ value_json.biosafety }}",
                "payload_on": "ON",
                "payload_off": "OFF",
                "icon": "mdi:shield-check",
                "entity_category": "diagnostic"
            }),
        ),
        (
            format!("{prefix}/button/{dev_id}/reset_filter/config"),
            json!({
                "name": "Reset Filter",
                "unique_id": format!("{dev_id}_reset_filter"),
                "device": device,
                "availability_topic": avail_topic,
                "command_topic": format!("{base}/cmd/reset_filter"),
                "payload_press": "PRESS",
                "icon": "mdi:air-filter",
                "entity_category": "config"
            }),
        ),
        (
            format!("{prefix}/sensor/{dev_id}/work_time_hours/config"),
            json!({
                "name": "Operating time",
                "unique_id": format!("{dev_id}_work_time_hours"),
                "device": device,
                "availability_topic": avail_topic,
                "state_topic": state_topic,
                "value_template": "{{ value_json.work_time_hours }}",
                "device_class": "duration",
                "unit_of_measurement": "h",
                "state_class": "total_increasing",
                "entity_category": "diagnostic"
            }),
        ),
        (
            format!("{prefix}/switch/{dev_id}/child_lock/config"),
            json!({
                "name": "Child lock",
                "unique_id": format!("{dev_id}_child_lock"),
                "device": device,
                "availability_topic": avail_topic,
                "state_topic": state_topic,
                "value_template": "{{ value_json.child_lock }}",
                "command_topic": format!("{base}/cmd/lock"),
                "payload_on": "ON",
                "payload_off": "OFF",
                "entity_category": "config"
            }),
        ),
        (
            format!("{prefix}/select/{dev_id}/light_sound/config"),
            json!({
                "name": "Light & sound",
                "unique_id": format!("{dev_id}_light_sound"),
                "device": device,
                "availability_topic": avail_topic,
                "state_topic": state_topic,
                "value_template": "{{ value_json.light_sound if value_json.light_sound is not none else None }}",
                "command_topic": format!("{base}/cmd/light_sound"),
                "options": ["day", "evening", "night_light", "night"],
                "entity_category": "config"
            }),
        ),
        (
            format!("{prefix}/number/{dev_id}/timer_hours/config"),
            json!({
                "name": "Off timer",
                "unique_id": format!("{dev_id}_timer_hours"),
                "device": device,
                "availability_topic": avail_topic,
                "state_topic": state_topic,
                "value_template": "{{ value_json.timer_hours }}",
                "command_topic": format!("{base}/cmd/timer"),
                "min": 0,
                "max": 24,
                "step": 1,
                "unit_of_measurement": "h",
                "entity_category": "config"
            }),
        ),
    ];

    if cfg.model.supports_voc() {
        entries.push((
            format!("{prefix}/sensor/{dev_id}/voc/config"),
            json!({
                "name": "VOC",
                "unique_id": format!("{dev_id}_voc"),
                "device": device,
                "availability_topic": avail_topic,
                "state_topic": state_topic,
                "value_template": "{{ value_json.voc_raw }}",
                "state_class": "measurement"
            }),
        ));
    }

    entries
}

async fn publish_discovery(
    client: &AsyncClient,
    cfg: &MqttConfig,
    base: &str,
    avail_topic: &str,
    state_topic: &str,
) -> Result<()> {
    let entries = build_discovery_entries(cfg, base, avail_topic, state_topic);
    for (topic, body) in entries {
        let bytes = serde_json::to_vec(&body).context("serialize HA discovery")?;
        client
            .publish(topic, QoS::AtLeastOnce, true, bytes)
            .await
            .context("publish HA discovery")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tion_iq_proto::AirQuality;

    fn sample_state(power: bool, pm25: Option<u16>) -> Iq200State {
        Iq200State {
            power,
            sound: true,
            light: 3,
            light_and_sound: LightAndSoundMode::Day,
            locked: false,
            raw_b0_bit7: true,
            filter_worn_out: false,
            ma_connected: false,
            auto_mode: false,
            timer_on: true,
            biosafety: true,
            work_mode: WorkMode::Manual,
            max_fan_speed: 6,
            fan_speed: 3,
            timer_hours: 2,
            pm25_raw: pm25.unwrap_or(0x8000),
            pm25,
            air_quality: if pm25.is_some() {
                AirQuality::Good
            } else {
                AirQuality::Initializing
            },
            voc_raw: 0,
            filter_time_secs: 86400 * 100,
            filter_days_left: 100,
            filter_percent_left: 55,
            work_time_secs: 36_360,
            fan_time_secs: 18_000,
            filter_time_2_secs: Some(86400 * 100),
            resource_counter_raw: Some(7760),
            errors: Some(0),
            raw_payload_hex: String::new(),
        }
    }

    #[test]
    fn mqtt_command_parsing_handles_floats_zero_speed_and_invalid() {
        let base = "tion_iq200/aabbccddeeff";
        assert!(parse_mqtt_command(base, &format!("{base}/cmd/power"), "garbage").is_none());
        assert!(parse_mqtt_command(base, &format!("{base}/cmd/lock"), "maybe").is_none());
        assert_eq!(
            parse_mqtt_command(base, &format!("{base}/cmd/power"), "ON")
                .unwrap()
                .power,
            Some(true)
        );
        assert_eq!(
            parse_mqtt_command(base, &format!("{base}/cmd/lock"), "0")
                .unwrap()
                .locked,
            Some(false)
        );

        let zero_speed = parse_mqtt_command(base, &format!("{base}/cmd/speed"), "0").unwrap();
        assert_eq!(zero_speed.power, Some(false));
        assert_eq!(zero_speed.fan_speed, None);

        let float_speed = parse_mqtt_command(base, &format!("{base}/cmd/speed"), "4.0").unwrap();
        assert_eq!(float_speed.power, Some(true));
        assert_eq!(float_speed.fan_speed, Some(4));

        let float_timer = parse_mqtt_command(base, &format!("{base}/cmd/timer"), "2.0").unwrap();
        assert_eq!(float_timer.timer_hours, Some(2));
        assert!(parse_mqtt_command(base, &format!("{base}/cmd/timer"), "25.0").is_none());
        assert!(parse_mqtt_command(base, &format!("{base}/cmd/timer"), "NaN").is_none());

        let reset = parse_mqtt_command(base, &format!("{base}/cmd/reset_filter"), "PRESS").unwrap();
        assert_eq!(reset.reset_filter, Some(true));
        assert!(parse_mqtt_command(base, &format!("{base}/cmd/reset_filter"), "NOPE").is_none());
    }

    #[test]
    fn control_patch_merge_and_auto_exit() {
        let mut p = ControlPatch {
            power: Some(true),
            fan_speed: Some(2),
            ..Default::default()
        };
        let p2 = ControlPatch {
            fan_speed: Some(5),
            timer_hours: Some(3),
            ..Default::default()
        };
        p.merge(p2);
        assert_eq!(p.power, Some(true));
        assert_eq!(p.fan_speed, Some(5));
        assert_eq!(p.timer_hours, Some(3));

        let mut st = sample_state(true, Some(15));
        st.auto_mode = true;
        st.work_mode = WorkMode::Auto;
        let mut ctrl = tion_iq_proto::Iq200Control::from(&st);
        let speed_only = ControlPatch {
            fan_speed: Some(4),
            ..Default::default()
        };
        speed_only.apply_to(&mut ctrl).unwrap();
        assert!(!ctrl.auto_mode);
        assert_eq!(ctrl.fan_speed, 4);
    }

    #[test]
    fn state_json_and_discovery_schema() {
        let off =
            serde_json::from_str::<serde_json::Value>(&state_to_json(&sample_state(false, None)))
                .unwrap();
        assert_eq!(off["power"], "OFF");
        assert_eq!(off["fan_speed"], 0);
        assert!(off["pm25"].is_null());
        assert_eq!(off["work_time_hours"], 10.1);
        assert_eq!(off["filter_replace_needed"], "OFF");
        assert_eq!(off["biosafety"], "ON");

        let mut expired = sample_state(true, Some(10));
        expired.filter_worn_out = true;
        expired.biosafety = false;
        let expired_json =
            serde_json::from_str::<serde_json::Value>(&state_to_json(&expired)).unwrap();
        assert_eq!(expired_json["filter_replace_needed"], "ON");
        assert_eq!(expired_json["biosafety"], "OFF");

        let mut cfg = MqttConfig {
            host: "127.0.0.1".into(),
            port: 1883,
            username: None,
            password: None,
            ha_prefix: "homeassistant/".into(),
            node_id: "112233445566".into(),
            device_name: "Tion IQ200".into(),
            model: IqModel::Iq200,
            fw_version: Some("0001".into()),
        };
        let entries_200 = build_discovery_entries(
            &cfg,
            "tion_iq200/112233445566",
            "tion_iq200/112233445566/availability",
            "tion_iq200/112233445566/state",
        );
        assert_eq!(entries_200.len(), 12);
        assert_eq!(
            entries_200[0].0,
            "homeassistant/fan/tion_iq200_112233445566/purifier/config"
        );
        assert_eq!(entries_200[0].1["device"]["model"], "IQ 200");
        assert!(entries_200.iter().any(|(t, _)| t
            == "homeassistant/binary_sensor/tion_iq200_112233445566/filter_replace/config"));
        assert!(entries_200
            .iter()
            .any(|(t, _)| t
                == "homeassistant/binary_sensor/tion_iq200_112233445566/biosafety/config"));
        assert!(entries_200
            .iter()
            .any(|(t, _)| t == "homeassistant/button/tion_iq200_112233445566/reset_filter/config"));

        cfg.model = IqModel::Iq400;
        let entries_400 = build_discovery_entries(
            &cfg,
            "tion_iq200/112233445566",
            "tion_iq200/112233445566/availability",
            "tion_iq200/112233445566/state",
        );
        assert_eq!(entries_400.len(), 13);
        assert!(entries_400
            .iter()
            .any(|(t, _)| t == "homeassistant/sensor/tion_iq200_112233445566/voc/config"));
    }
}
