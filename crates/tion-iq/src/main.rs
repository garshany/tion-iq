mod ble;
mod http;
mod mqtt;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};
use tion_iq_proto::{IqModel, LightAndSoundMode, WorkMode};
use tokio::sync::{mpsc, watch, Mutex};
use tracing::{error, info, warn};

use crate::ble::{ControlPatch, DiscoveredDevice, TionBleClient};
use crate::http::AppState;
use crate::mqtt::{MqttConfig, MqttOutbound};

#[derive(Parser)]
#[command(
    name = "tion-iq",
    about = "Local BLE controller & Home Assistant bridge for Tion IQ 200 / 400"
)]
struct Cli {
    /// Device name, MAC, or peripheral UUID substring filter
    #[arg(long, global = true, env = "TION_DEVICE")]
    device: Option<String>,

    /// BLE scan timeout in seconds
    #[arg(long, global = true, default_value_t = 7)]
    scan_secs: u64,

    /// Output JSON instead of human-readable text
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    cmd: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Scan nearby BLE devices and decode Tion manufacturer advertisements
    Scan,
    /// Connect and dump full GATT service/characteristic table
    Gatt,
    /// Query device firmware/hardware info (0x3332 -> 0x3331)
    Info,
    /// Query live air quality, fan speed, filter, and mode state (0x3232 -> 0x3231)
    Status,
    /// Update purifier settings over BLE (reads current state first, merges flags, writes 0x3230)
    Set {
        #[arg(long)]
        power: Option<bool>,
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=6))]
        speed: Option<u8>,
        #[arg(long, value_enum)]
        mode: Option<CliWorkMode>,
        #[arg(long, value_enum)]
        light_sound: Option<CliLightSound>,
        #[arg(long)]
        lock: Option<bool>,
        #[arg(long, value_parser = clap::value_parser!(u8).range(0..=24))]
        timer: Option<u8>,
    },
    /// Reset filter lifetime counter to 180 days over BLE (sets TX byte 1 bit 2)
    ResetFilter,
    /// Run local HTTP REST API + optional Home Assistant MQTT Auto-Discovery bridge
    Serve {
        #[arg(long, default_value = "127.0.0.1:8088", env = "TION_HTTP_BIND")]
        http_bind: SocketAddr,
        #[arg(long, default_value_t = 30, env = "TION_POLL_SECS")]
        poll_secs: u64,
        #[arg(long, env = "TION_MQTT_HOST")]
        mqtt_host: Option<String>,
        #[arg(long, default_value_t = 1883, env = "TION_MQTT_PORT")]
        mqtt_port: u16,
        #[arg(long, env = "TION_MQTT_USER")]
        mqtt_user: Option<String>,
        #[arg(long, env = "TION_MQTT_PASS")]
        mqtt_pass: Option<String>,
        #[arg(long, default_value = "homeassistant", env = "TION_HA_PREFIX")]
        ha_prefix: String,
        /// Stable node ID for MQTT topics & HA unique_id (defaults to device BLE MAC)
        #[arg(long, env = "TION_NODE_ID")]
        node_id: Option<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum CliWorkMode {
    Manual,
    Auto,
    Night,
}

impl From<CliWorkMode> for WorkMode {
    fn from(v: CliWorkMode) -> Self {
        match v {
            CliWorkMode::Manual => WorkMode::Manual,
            CliWorkMode::Auto => WorkMode::Auto,
            CliWorkMode::Night => WorkMode::Night,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum CliLightSound {
    Day,
    Evening,
    NightLight,
    Night,
}

impl From<CliLightSound> for LightAndSoundMode {
    fn from(v: CliLightSound) -> Self {
        match v {
            CliLightSound::Day => LightAndSoundMode::Day,
            CliLightSound::Evening => LightAndSoundMode::Evening,
            CliLightSound::NightLight => LightAndSoundMode::NightLight,
            CliLightSound::Night => LightAndSoundMode::Night,
        }
    }
}

fn stable_node_id(dev: &DiscoveredDevice) -> String {
    dev.tion_adv
        .as_ref()
        .map(|a| a.mac_string.replace(':', "").to_lowercase())
        .unwrap_or_else(|| {
            dev.id
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .take(12)
                .collect::<String>()
                .to_lowercase()
        })
}

async fn resolve_mqtt_identity(
    client: &TionBleClient,
    app_state: &AppState,
    explicit_node_id: Option<String>,
    mut shutdown_rx: watch::Receiver<bool>,
) -> Option<(String, String, IqModel, Option<String>)> {
    if let Some(node_id) = explicit_node_id {
        let _guard = app_state.ble_lock.lock().await;
        if let Ok((dev, info)) = client.get_info().await {
            let model = if dev.model == IqModel::Unknown {
                IqModel::detect(
                    dev.local_name.as_deref(),
                    dev.tion_adv.as_ref().map(|a| a.subtype_code),
                    Some(info.device_type_raw),
                )
            } else {
                dev.model
            };
            let name = dev
                .local_name
                .clone()
                .unwrap_or_else(|| format!("Tion {}", model.display_name()));
            *app_state.last_device.lock().await = Some(dev);
            *app_state.last_info.lock().await = Some(info.clone());
            return Some((node_id, name, model, Some(info.firmware_version_hex)));
        }
        return Some((node_id, "Tion IQ200".to_string(), IqModel::Iq200, None));
    }

    loop {
        if *shutdown_rx.borrow() {
            return None;
        }
        {
            let _guard = app_state.ble_lock.lock().await;
            if let Ok((dev, info)) = client.get_info().await {
                let model = if dev.model == IqModel::Unknown {
                    IqModel::detect(
                        dev.local_name.as_deref(),
                        dev.tion_adv.as_ref().map(|a| a.subtype_code),
                        Some(info.device_type_raw),
                    )
                } else {
                    dev.model
                };
                let nid = stable_node_id(&dev);
                let name = dev
                    .local_name
                    .clone()
                    .unwrap_or_else(|| format!("Tion {}", model.display_name()));
                *app_state.last_device.lock().await = Some(dev);
                *app_state.last_info.lock().await = Some(info.clone());
                return Some((nid, name, model, Some(info.firmware_version_hex)));
            }
            if let Ok(devs) = client.scan().await {
                if let Some(dev) = devs.into_iter().find(|d| d.is_tion_iq) {
                    let nid = stable_node_id(&dev);
                    let name = dev
                        .local_name
                        .clone()
                        .unwrap_or_else(|| format!("Tion {}", dev.model.display_name()));
                    let model = dev.model;
                    *app_state.last_device.lock().await = Some(dev);
                    return Some((nid, name, model, None));
                }
            }
        }
        warn!("Tion IQ device not reachable yet for stable MQTT node_id; retrying in 5s");
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    return None;
                }
            }
            _ = tokio::time::sleep(Duration::from_secs(5)) => {}
        }
    }
}

async fn wait_shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut sigterm = signal(SignalKind::terminate()).ok();
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = async {
                if let Some(ref mut s) = sigterm {
                    s.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    let client = Arc::new(TionBleClient::new(cli.device.clone(), cli.scan_secs).await?);

    match cli.cmd {
        Command::Scan => {
            let devs = client.scan().await?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&devs)?);
            } else {
                for d in devs {
                    let tag = match d.model {
                        IqModel::Iq200 if d.is_tion_iq => " [IQ200]",
                        IqModel::Iq400 if d.is_tion_iq => " [IQ400]",
                        _ => "",
                    };
                    println!(
                        "id={} rssi={:?} name={:?} adv={:?}{tag}",
                        d.id, d.rssi, d.local_name, d.tion_adv
                    );
                }
            }
        }
        Command::Gatt => {
            println!("{}", client.inspect_gatt().await?);
        }
        Command::Info => {
            let (dev, info) = client.get_info().await?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &serde_json::json!({ "device": dev, "info": info })
                    )?
                );
            } else {
                println!(
                    "Device: {:?} ({})\nFW: {} (0x{})\nHW: {:?}\nDeviceType: 0x{:04X}\nWorkMode: {}\nRaw: {}",
                    dev.local_name,
                    dev.tion_adv.as_ref().map(|a| a.mac_string.as_str()).unwrap_or(&dev.id),
                    info.firmware_version,
                    info.firmware_version_hex,
                    info.hardware_version,
                    info.device_type_raw,
                    info.work_mode,
                    info.raw_payload_hex
                );
            }
        }
        Command::Status => {
            let (dev, st) = client.get_state().await?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &serde_json::json!({ "device": dev, "state": st })
                    )?
                );
            } else {
                println!(
                    "Power: {} | Mode: {:?} | Speed: {}/{} | PM2.5: {:?} ({:?})\nLight/Sound: {:?} | Lock: {} | BioSafety: {} | Timer: {}h (on={})\nFilter: {} days ({}% / {}s, worn_out={}) | Errors: {:?} | WorkTime: {:.1}h ({}s) | FanTime: {:.1}h ({}s)\nRaw: {}",
                    st.power,
                    st.work_mode,
                    st.fan_speed,
                    st.max_fan_speed,
                    st.pm25,
                    st.air_quality,
                    st.light_and_sound,
                    st.locked,
                    st.biosafety,
                    st.timer_hours,
                    st.timer_on,
                    st.filter_days_left,
                    st.filter_percent_left,
                    st.filter_time_secs,
                    st.filter_worn_out,
                    st.errors,
                    (st.work_time_secs as f64) / 3600.0,
                    st.work_time_secs,
                    (st.fan_time_secs as f64) / 3600.0,
                    st.fan_time_secs,
                    st.raw_payload_hex
                );
            }
        }
        Command::Set {
            power,
            speed,
            mode,
            light_sound,
            lock,
            timer,
        } => {
            let patch = ControlPatch {
                power,
                fan_speed: speed,
                mode: mode.map(Into::into),
                light_and_sound: light_sound.map(Into::into),
                locked: lock,
                timer_hours: timer,
                reset_filter: None,
            };
            let (dev, st) = client.apply_control(patch).await?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &serde_json::json!({ "device": dev, "state": st })
                    )?
                );
            } else {
                println!(
                    "Updated -> Power: {} | Mode: {:?} | Speed: {}/{} | Light/Sound: {:?} | Lock: {} | Timer: {}h",
                    st.power, st.work_mode, st.fan_speed, st.max_fan_speed, st.light_and_sound, st.locked, st.timer_hours
                );
            }
        }
        Command::ResetFilter => {
            let patch = ControlPatch {
                reset_filter: Some(true),
                ..Default::default()
            };
            let (dev, st) = client.apply_control(patch).await?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &serde_json::json!({ "device": dev, "state": st })
                    )?
                );
            } else {
                println!(
                    "Filter reset -> {} days ({}% / {}s) | worn_out={} | BioSafety: {}",
                    st.filter_days_left,
                    st.filter_percent_left,
                    st.filter_time_secs,
                    st.filter_worn_out,
                    st.biosafety
                );
            }
        }
        Command::Serve {
            http_bind,
            poll_secs,
            mqtt_host,
            mqtt_port,
            mqtt_user,
            mqtt_pass,
            ha_prefix,
            node_id,
        } => {
            let (shutdown_tx, shutdown_rx) = watch::channel(false);
            let (mqtt_tx, mqtt_rx) = mpsc::channel(32);
            let app_state = Arc::new(AppState {
                ble: client.clone(),
                ble_lock: Arc::new(Mutex::new(())),
                last_state: Mutex::new(None),
                last_device: Mutex::new(None),
                last_info: Mutex::new(None),
                mqtt_pub: if mqtt_host.is_some() {
                    Some(mqtt_tx)
                } else {
                    None
                },
            });

            let mqtt_task = if let Some(host) = mqtt_host {
                let b_client = client.clone();
                let b_state = app_state.clone();
                let b_shutdown = shutdown_rx.clone();
                Some(tokio::spawn(async move {
                    let Some((nid, device_name, model, fw_version)) =
                        resolve_mqtt_identity(&b_client, &b_state, node_id, b_shutdown.clone())
                            .await
                    else {
                        return;
                    };
                    let cfg = MqttConfig {
                        host,
                        port: mqtt_port,
                        username: mqtt_user,
                        password: mqtt_pass,
                        ha_prefix,
                        node_id: nid,
                        device_name,
                        model,
                        fw_version,
                    };
                    if let Err(e) = mqtt::run_mqtt_bridge(cfg, b_state, mqtt_rx, b_shutdown).await {
                        error!("MQTT bridge exited: {e:#}");
                    }
                }))
            } else {
                drop(mqtt_rx);
                None
            };

            let poll_state = app_state.clone();
            let mut poll_shutdown = shutdown_rx.clone();
            tokio::spawn(async move {
                let mut ticker = tokio::time::interval(Duration::from_secs(poll_secs.max(5)));
                let mut consecutive_failures: u32 = 0;
                loop {
                    tokio::select! {
                        _ = poll_shutdown.changed() => {
                            if *poll_shutdown.borrow() {
                                break;
                            }
                        }
                        _ = ticker.tick() => {
                            let _guard = poll_state.ble_lock.lock().await;
                            match poll_state.ble.get_state().await {
                                Ok((dev, st)) => {
                                    consecutive_failures = 0;
                                    *poll_state.last_device.lock().await = Some(dev);
                                    *poll_state.last_state.lock().await = Some(st.clone());
                                    if let Some(tx) = &poll_state.mqtt_pub {
                                        let _ = tx.try_send(MqttOutbound::Availability("online"));
                                        let _ = tx.try_send(MqttOutbound::State(st));
                                    }
                                }
                                Err(e) => {
                                    consecutive_failures = consecutive_failures.saturating_add(1);
                                    error!("periodic BLE poll failed ({consecutive_failures}): {e:#}");
                                    if consecutive_failures >= 3 {
                                        if let Some(tx) = &poll_state.mqtt_pub {
                                            let _ = tx.try_send(MqttOutbound::Availability("offline"));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            });

            let listener = tokio::net::TcpListener::bind(http_bind).await?;
            info!("tion-iq HTTP API listening on http://{http_bind}");
            let srv_shutdown_tx = shutdown_tx.clone();
            axum::serve(listener, http::router(app_state))
                .with_graceful_shutdown(async move {
                    wait_shutdown_signal().await;
                    let _ = srv_shutdown_tx.send(true);
                })
                .await?;

            if let Some(handle) = mqtt_task {
                let _ = tokio::time::timeout(Duration::from_secs(2), handle).await;
            }
        }
    }

    Ok(())
}
