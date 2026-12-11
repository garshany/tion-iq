use std::sync::Arc;

use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use tion_iq_proto::{DeviceInfo, Iq200State};
use tokio::sync::Mutex;
use tracing::error;

use crate::ble::{ControlPatch, DiscoveredDevice, TionBleClient};
use crate::mqtt::MqttOutbound;

pub struct AppState {
    pub ble: Arc<TionBleClient>,
    pub ble_lock: Arc<Mutex<()>>,
    pub last_state: Mutex<Option<Iq200State>>,
    pub held_pm25: Mutex<Option<u16>>,
    pub last_device: Mutex<Option<DiscoveredDevice>>,
    pub last_info: Mutex<Option<DeviceInfo>>,
    pub mqtt_pub: Option<tokio::sync::mpsc::Sender<MqttOutbound>>,
}

impl AppState {
    pub async fn record_state(&self, dev: DiscoveredDevice, mut state: Iq200State) -> Iq200State {
        {
            let mut held = self.held_pm25.lock().await;
            state.apply_pm25_hold(&mut held);
        }
        *self.last_device.lock().await = Some(dev);
        *self.last_state.lock().await = Some(state.clone());
        state
    }
}

#[derive(Deserialize)]
struct StateQuery {
    #[serde(default)]
    cached: bool,
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    has_state: bool,
}

#[derive(Serialize)]
struct ErrorBody {
    error: String,
}

fn err_resp(status: StatusCode, msg: String) -> (StatusCode, Json<ErrorBody>) {
    (status, Json(ErrorBody { error: msg }))
}

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/api/state", get(get_state))
        .route("/api/info", get(get_info))
        .route("/api/control", post(post_control))
        .with_state(state)
}

async fn health(State(st): State<Arc<AppState>>) -> Json<HealthResponse> {
    let has_state = st.last_state.lock().await.is_some();
    Json(HealthResponse {
        status: "ok",
        has_state,
    })
}

async fn get_state(
    Query(q): Query<StateQuery>,
    State(st): State<Arc<AppState>>,
) -> impl IntoResponse {
    if q.cached {
        if let Some(cached) = st.last_state.lock().await.clone() {
            return Ok(Json(cached));
        }
    }

    let _guard = st.ble_lock.lock().await;
    match st.ble.get_state().await {
        Ok((dev, state)) => {
            let state = st.record_state(dev, state).await;
            if let Some(tx) = &st.mqtt_pub {
                let _ = tx.try_send(MqttOutbound::Availability("online"));
                let _ = tx.try_send(MqttOutbound::State(state.clone()));
            }
            Ok(Json(state))
        }
        Err(e) => {
            error!("HTTP /api/state BLE error: {e:#}");
            Err(err_resp(StatusCode::BAD_GATEWAY, format!("{e:#}")))
        }
    }
}

async fn get_info(State(st): State<Arc<AppState>>) -> impl IntoResponse {
    let _guard = st.ble_lock.lock().await;
    match st.ble.get_info().await {
        Ok((dev, info)) => {
            *st.last_device.lock().await = Some(dev);
            *st.last_info.lock().await = Some(info.clone());
            Ok(Json(info))
        }
        Err(e) => {
            error!("HTTP /api/info BLE error: {e:#}");
            Err(err_resp(StatusCode::BAD_GATEWAY, format!("{e:#}")))
        }
    }
}

async fn post_control(
    State(st): State<Arc<AppState>>,
    Json(patch): Json<ControlPatch>,
) -> impl IntoResponse {
    if let Err(e) = patch.validate() {
        return Err(err_resp(StatusCode::BAD_REQUEST, e.to_string()));
    }

    let _guard = st.ble_lock.lock().await;
    match st.ble.apply_control(patch).await {
        Ok((dev, state)) => {
            let state = st.record_state(dev, state).await;
            if let Some(tx) = &st.mqtt_pub {
                let _ = tx.try_send(MqttOutbound::Availability("online"));
                let _ = tx.try_send(MqttOutbound::State(state.clone()));
            }
            Ok(Json(state))
        }
        Err(e) => {
            error!("HTTP /api/control error: {e:#}");
            Err(err_resp(StatusCode::BAD_GATEWAY, format!("{e:#}")))
        }
    }
}
