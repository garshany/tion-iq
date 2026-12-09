# `tion-iq` — Local BLE Controller & Home Assistant Bridge for Tion IQ 200 / 400

[Русская версия (README.ru.md)](README.ru.md) · [BLE Protocol Specification](docs/PROTOCOL_IQ200.md)

A 100% local Rust controller, REST API, and **Home Assistant MQTT Auto-Discovery** bridge for **Tion IQ 200** (and experimental **IQ 400**) air purifiers over direct Bluetooth Low Energy — **no external cloud and no BLE pairing/PIN required**.

`tion-iq` disconnects from BLE after each poll or control command, leaving the purifier's single BLE connection slot free for other BLE clients.

## Supported Devices

| Model | Status | Notes |
| --- | --- | --- |
| **Tion IQ 200** | Verified live (FW `0001`, HW `1`) | Tested end-to-end on macOS BLE + Mosquitto + Home Assistant MQTT Auto-Discovery |
| **Tion IQ 400** | Experimental | Uses the same BLE protocol plus a VOC sensor field (`voc_raw` is parsed) |

> **Safety note:** Firmware update commands are intentionally **not** implemented.

## Architecture

- [`crates/tion-iq-proto`](crates/tion-iq-proto/) — pure-Rust, zero-I/O protocol codec (BLE 20-byte chunking, inner frame encoding/decoding, CRC-16/CCITT-FALSE, TX/RX payload structs).
- [`crates/tion-iq`](crates/tion-iq/) — cross-platform BLE client (`btleplug`), CLI, `axum` REST API, and Home Assistant MQTT Auto-Discovery bridge (`rumqttc` with 150 ms command coalescing and LWT availability).
- [`esphome/components/tion_iq`](esphome/components/tion_iq/) — standalone ESPHome (ESP32) C++17 external component with matching protocol codec, `ble_client` state machine, and native Home Assistant API / MQTT entities.

## Installation

### Pre-built Binaries

Download an archive from [GitHub Releases](https://github.com/garshany/tion-iq/releases) for your OS/architecture (`linux-x86_64`, `linux-aarch64` / Raspberry Pi, `macos-arm64`, `macos-x86_64`).

### Build from Source

Requires Rust (1.80+):

- **Linux (Debian/Ubuntu/Raspberry Pi OS):** install D-Bus dev headers and ensure BlueZ (`bluetoothd`) is running:
  ```bash
  sudo apt-get update && sudo apt-get install -y libdbus-1-dev pkg-config bluetooth
  ```
- **macOS:** grant Bluetooth permission to your Terminal / launcher app when prompted by CoreBluetooth.

Build:

```bash
cargo test --workspace
cargo build --release -p tion-iq
# Binary: ./target/release/tion-iq
```

## Quick Start (CLI)

Make sure no other BLE client is currently connected to the purifier (the hardware accepts one active BLE connection at a time). No pairing button press is needed on the purifier.

```bash
# Scan nearby BLE devices (marks [IQ200] / [IQ400])
tion-iq scan

# Query device firmware & hardware info (0x3332 -> 0x3331)
tion-iq info --json

# Read current state: PM2.5, fan speed, mode, filter remaining, operating hours (0x3232 -> 0x3231)
tion-iq status --json

# Control the purifier (reads current state, merges changes, sends 0x3230)
tion-iq set --power true --mode manual --speed 3 --light-sound evening
tion-iq set --mode night --lock true
tion-iq set --timer 4   # 0 cancels the off-timer

# Reset filter lifetime counter to 180 days over BLE
tion-iq reset-filter
```

If you have multiple purifiers, pass `--device <MAC-or-name-or-UUID>` or set `TION_DEVICE`.

## Home Assistant (MQTT Auto-Discovery)

Run `tion-iq serve` on any machine within Bluetooth range of the purifier (e.g., your Home Assistant host, a Raspberry Pi, or a Mac):

```bash
TION_MQTT_PASS="your-mqtt-password" tion-iq serve \
  --http-bind 127.0.0.1:8088 \
  --poll-secs 30 \
  --mqtt-host 192.168.1.10 \
  --mqtt-port 1883 \
  --mqtt-user homeassistant
```

*(Pass the MQTT password via `TION_MQTT_PASS` or `EnvironmentFile` in systemd so it does not appear in shell history or process listings.)*

The purifier automatically appears in **Settings → Devices & Services → MQTT** with these entities:
- **`fan`**: power (`ON`/`OFF`), speed `1..6`, presets `manual` / `auto` / `night`
- **`sensor`**: `PM2.5` (`µg/m³`), `Air quality` (`initializing` / `good` / `medium` / `bad`), `Filter days left` (`d`), `Filter remaining` (`%`), `Operating time` (`h`), plus `VOC` (on IQ 400 only)
- **`binary_sensor`**: `Filter replacement` (`problem`, hardware worn-out flag), `BioSafety` (hardware BioSafety indicator)
- **`button`**: `Reset Filter` (resets the filter counter to 180 days over BLE)
- **`switch`**: `Child lock`
- **`select`**: `Light & sound` (`day`, `evening`, `night_light`, `night`)
- **`number`**: `Off timer` (`0..24 h`)

> **Filter reset note:** You can reset the filter counter to 180 days either over BLE (`tion-iq reset-filter`, MQTT/ESPHome `Reset Filter` button, or `POST /api/control {"reset_filter": true}`) or by holding the physical **Filter** button on the purifier for ~3 seconds until it beeps.

Example Home Assistant automation for filter replacement notifications:

```yaml
automation:
  - alias: "Tion IQ 200 Filter Replacement"
    trigger:
      - platform: state
        entity_id: binary_sensor.tion_iq200_filter_replacement
        to: "on"
    action:
      - service: notify.mobile_app_your_phone
        data:
          title: "Tion IQ 200"
          message: "Time to replace the purifier filter ({{ states('sensor.tion_iq200_filter_days_left') }} d left)."
```

> For Linux / Raspberry Pi background operation, see [`examples/tion-iq.service`](examples/tion-iq.service).

## ESPHome (ESP32 Direct BLE Component)

If you prefer running an inexpensive ESP32 next to the purifier instead of a host Bluetooth adapter, this repository also includes a standalone ESPHome external component at [`esphome/components/tion_iq`](esphome/components/tion_iq/) and a ready-to-use config at [`esphome/tion-iq200.yaml`](esphome/tion-iq200.yaml).

- Uses the same local BLE protocol and all IQ 200 FW `0001` workarounds (unique `cmd_id`, two-step standby wake-up, 600 ms post-write confirmation, `set_timer` apply bit).
- Releases BLE after each poll/command when `persistent_connection: false` (default) so the purifier's single BLE slot stays free.
- Copy [`esphome/secrets.example.yaml`](esphome/secrets.example.yaml) to `esphome/secrets.yaml` (ignored by git), set `tion_mac_address` in `esphome/tion-iq200.yaml` (find it via `tion-iq scan`), and flash via the ESPHome Home Assistant add-on or `esphome run`.
- *Verification status:* C++17 protocol unit tests and ESPHome config/codegen validation pass in CI; real ESP32 board flashing is experimental and awaiting community hardware testing.

## HTTP REST API

When running `tion-iq serve`, a local JSON API is also available:

- `GET /health` — liveness check (`{"status":"ok","has_state":true}`)
- `GET /api/info` — firmware and device metadata
- `GET /api/state` — live BLE poll (`?cached=true` returns the latest cached state without opening a BLE connection)
- `POST /api/control` — partial JSON update (`400 Bad Request` on invalid speed/timer):
  ```json
  {
    "power": true,
    "mode": "manual",
    "fan_speed": 3,
    "light_and_sound": {"kind": "day"},
    "locked": false,
    "timer_hours": 0,
    "reset_filter": false
  }
  ```

## License

MIT — see [LICENSE](LICENSE).
