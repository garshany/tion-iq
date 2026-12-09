# `tion-iq` — локальное управление Tion IQ 200 / 400 по BLE на Rust

[English version (README.md)](README.md) · [Спецификация протокола BLE](docs/PROTOCOL_IQ200.md)

Локальный контроллер, REST API и мост **Home Assistant MQTT Auto-Discovery** для очистителей воздуха **Tion IQ 200** (и экспериментально **IQ 400**) напрямую по Bluetooth Low Energy — **100% локально, без внешнего облака и без кнопки спаривания / PIN-кода**.

После каждого опроса или команды `tion-iq` отключается от BLE, не удерживая единственный BLE-слот устройства.

## Поддерживаемые устройства

| Модель | Статус | Примечания |
| --- | --- | --- |
| **Tion IQ 200** | Проверено вживую (FW `0001`, HW `1`) | Протестировано сквозным образом: macOS BLE + Mosquitto + Home Assistant MQTT |
| **Tion IQ 400** | Экспериментально | Использует тот же BLE-протокол плюс датчик VOC (`voc_raw` парсится) |

> **Безопасность:** команды обновления прошивки намеренно **не** реализованы.

## Состав проекта

- [`crates/tion-iq-proto`](crates/tion-iq-proto/) — чистый Rust-кодек протокола без I/O (чанкинг BLE по 20 байт, фреймы, CRC-16/CCITT-FALSE, TX/RX-структуры).
- [`crates/tion-iq`](crates/tion-iq/) — кроссплатформенный BLE-клиент (`btleplug`), CLI, HTTP REST API (`axum`) и мост Home Assistant MQTT Auto-Discovery (`rumqttc` с коалесингом команд за 150 мс и LWT availability).
- [`esphome/components/tion_iq`](esphome/components/tion_iq/) — автономный внешний компонент ESPHome (ESP32) на C++17 с тем же протоколом, стейт-машиной `ble_client` и нативными сущностями Home Assistant API / MQTT.

## Установка и сборка

### Готовые бинарники

Скачайте архив под вашу ОС и архитектуру со страницы [GitHub Releases](https://github.com/garshany/tion-iq/releases) (`linux-x86_64`, `linux-aarch64` / Raspberry Pi, `macos-arm64`, `macos-x86_64`).

### Сборка из исходников

Нужен Rust (1.80+):

- **Linux / Raspberry Pi:** установите заголовки D-Bus и убедитесь, что запущен BlueZ (`bluetoothd`):
  ```bash
  sudo apt-get update && sudo apt-get install -y libdbus-1-dev pkg-config bluetooth
  ```
- **macOS:** при первом запуске выдайте терминалу разрешение на Bluetooth в системном диалоге CoreBluetooth.

```bash
cargo test --workspace
cargo build --release -p tion-iq
# Бинарник: ./target/release/tion-iq
```

## Быстрый старт (CLI)

Перед запуском убедитесь, что к очистителю не подключён другой BLE-клиент (устройство держит одно активное BLE-подключение за раз). Нажимать кнопку спаривания на корпусе не нужно.

```bash
# Найти устройства вокруг ([IQ200] / [IQ400])
tion-iq scan

# Запросить прошивку и тип устройства (0x3332 -> 0x3331)
tion-iq info --json

# Прочитать состояние: PM2.5, скорость, режим, остаток фильтра, наработку (0x3232 -> 0x3231)
tion-iq status --json

# Изменить настройки (читает текущее состояние, мержит изменения и шлёт 0x3230)
tion-iq set --power true --mode manual --speed 3 --light-sound evening
tion-iq set --mode night --lock true
tion-iq set --timer 4   # 0 отключает таймер

# Сбросить счётчик ресурса фильтра на 180 дней по BLE
tion-iq reset-filter
```

Если очистителей несколько, укажите фильтр по имени, MAC или UUID: `--device "Tion IQ200"` или переменную `TION_DEVICE`.

## Home Assistant (MQTT Auto-Discovery)

Запустите `tion-iq serve` на компьютере или Raspberry Pi в радиусе Bluetooth от очистителя:

```bash
TION_MQTT_PASS="ваш-пароль-mqtt" tion-iq serve \
  --http-bind 127.0.0.1:8088 \
  --poll-secs 30 \
  --mqtt-host 192.168.1.10 \
  --mqtt-port 1883 \
  --mqtt-user homeassistant
```

*(Передавайте пароль через переменную `TION_MQTT_PASS` или `EnvironmentFile` в systemd, чтобы не светить его в истории оболочки и списке процессов.)*

Устройство появится в **Настройки → Устройства и службы → MQTT** автоматически со всеми сущностями:
- **`fan`**: питание (`ON`/`OFF`), скорость `1..6`, пресеты `manual` / `auto` / `night`
- **`sensor`**: `PM2.5` (`µg/m³`), `Air quality` (`initializing` / `good` / `medium` / `bad`), остаток фильтра (дни и `%`), время наработки (`h`), плюс `VOC` (только для IQ 400)
- **`binary_sensor`**: `Filter replacement` (`problem`, аппаратный флаг замены фильтра), `BioSafety` (аппаратный индикатор BioSafety)
- **`button`**: `Reset Filter` (сброс счётчика ресурса фильтра на 180 дней по BLE)
- **`switch`**: блокировка от детей (`Child lock`)
- **`select`**: индикация и звук (`day`, `evening`, `night_light`, `night`)
- **`number`**: таймер отключения (`0..24 h`)

> **Сброс счётчика фильтра:** сбросить ресурс фильтра на 180 дней можно по BLE (`tion-iq reset-filter`, кнопка `Reset Filter` в MQTT/ESPHome или `POST /api/control {"reset_filter": true}`) либо удержанием физической кнопки **Filter** на корпусе очистителя ~3 секунды до звукового сигнала.

Пример автоматизации Home Assistant для уведомления о замене фильтра:

```yaml
automation:
  - alias: "Замена фильтра Tion IQ 200"
    trigger:
      - platform: state
        entity_id: binary_sensor.tion_iq200_filter_replacement
        to: "on"
    action:
      - service: notify.mobile_app_your_phone
        data:
          title: "Tion IQ 200"
          message: "Пора заменить фильтр очистителя (осталось {{ states('sensor.tion_iq200_filter_days_left') }} дн.)."
```

> Готовый unit-файл для `systemd` на Linux / Raspberry Pi: [`examples/tion-iq.service`](examples/tion-iq.service).

## ESPHome (прямой компонент под ESP32)

Если сервер Home Assistant далеко от очистителя, в репозитории есть готовый внешний компонент ESPHome в [`esphome/components/tion_iq`](esphome/components/tion_iq/) и шаблон конфига [`esphome/tion-iq200.yaml`](esphome/tion-iq200.yaml) для прямой прошивки ESP32:

- Использует тот же локальный BLE-протокол и все 4 особенности прошивки IQ 200 FW `0001` (уникальный `cmd_id`, двухшаговое пробуждение, подтверждение через 600 мс, флаг `set_timer`).
- При `persistent_connection: false` (по умолчанию) отключается от BLE между опросами, освобождая BLE-слот устройства.
- Скопируйте [`esphome/secrets.example.yaml`](esphome/secrets.example.yaml) в `esphome/secrets.yaml` (игнорируется git), укажите MAC-адрес очистителя в `tion_mac_address` (узнать можно через `tion-iq scan`) и прошейте ESP32 через аддон ESPHome в Home Assistant или `esphome run`.
- *Статус проверки:* C++17-тесты протокола и валидация конфига/генератора ESPHome проходят; прошивка на реальной плате ESP32 пока экспериментальная (требует живого теста на плате).

## HTTP REST API

Параллельно с MQTT доступен локальный HTTP API:

- `GET /health` — проверка работы (`{"status":"ok","has_state":true}`)
- `GET /api/info` — версия прошивки и аппаратная информация
- `GET /api/state` — живой опрос по BLE (`?cached=true` отдаёт последний кэшированный снимок без обращения к BLE)
- `POST /api/control` — частичное обновление настроек JSON (`400 Bad Request` при невалидных значениях):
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

## Лицензия

MIT — см. [LICENSE](LICENSE).
