//! Lapisan Tauri Kalam.
//!
//! Perintah UI: perangkat mic, monitor level, rekam WAV lokal,
//! daftar rekaman, tujuan siaran generik (Icecast/RTMP bernama
//! bebas, struktur Shoutcast/SRT disiapkan), poster RTMP, status
//! FFmpeg pendamping, dan pemeriksa update. Rahasia tujuan diisi
//! operator di aplikasi dan disimpan brankas kredensial sistem;
//! tidak pernah dikembalikan ke UI.

use std::sync::Mutex;

use app_core::broadcast::{
    check_update, ffmpeg_status, save_poster, AudioHub, BranchRuntime, BroadcastManager,
    Destination, FfmpegStatus, Protocol, UpdateCheck, DEFAULT_UPDATE_MANIFEST_URL,
};
use app_core::{
    default_recordings_dir, list_input_devices, list_recordings, Engine, EngineStatus, LevelEvent,
    RecordingFile, RecordingStatus, RecordingSummary,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

struct AppState {
    engine: Mutex<Option<Engine>>,
    hub: AudioHub,
    broadcast: BroadcastManager,
}

impl Default for AppState {
    fn default() -> Self {
        let hub = AudioHub::new();
        Self {
            engine: Mutex::new(None),
            broadcast: BroadcastManager::open_default(hub.clone()),
            hub,
        }
    }
}

#[derive(Serialize)]
struct DeviceDto {
    index: usize,
    name: String,
    is_default: bool,
    default_format: Option<String>,
}

#[derive(Serialize)]
struct DestinationView {
    #[serde(flatten)]
    destination: Destination,
    has_secret: bool,
    running: bool,
}

#[derive(Serialize)]
struct SettingsView {
    recordings_dir: String,
    destinations: Vec<DestinationView>,
    statuses: Vec<BranchRuntime>,
    ffmpeg: FfmpegStatus,
    update_manifest_url: String,
    default_update_manifest_url: String,
    app_version: String,
}

fn settings_view(state: &AppState) -> SettingsView {
    let settings = state.broadcast.store.settings();
    SettingsView {
        recordings_dir: default_recordings_dir().to_string_lossy().into_owned(),
        destinations: settings
            .destinations
            .into_iter()
            .map(|destination| DestinationView {
                has_secret: state.broadcast.store.has_secret(&destination.id),
                running: state.broadcast.is_running(&destination.id),
                destination,
            })
            .collect(),
        statuses: state.broadcast.statuses(),
        ffmpeg: ffmpeg_status(),
        update_manifest_url: settings.update_manifest_url,
        default_update_manifest_url: DEFAULT_UPDATE_MANIFEST_URL.to_string(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

#[tauri::command]
fn app_info(state: State<'_, AppState>) -> SettingsView {
    settings_view(&state)
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> SettingsView {
    settings_view(&state)
}

#[tauri::command]
fn list_devices() -> Result<Vec<DeviceDto>, String> {
    list_input_devices()
        .map(|devices| {
            devices
                .into_iter()
                .map(|d| DeviceDto {
                    index: d.index,
                    name: d.name,
                    is_default: d.is_default,
                    default_format: d.default_format,
                })
                .collect()
        })
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn start_monitor(
    app: AppHandle,
    state: State<'_, AppState>,
    selector: Option<String>,
) -> Result<EngineStatus, String> {
    // Format capture bisa berubah; cabang siaran berhenti dulu,
    // operator menyalakannya lagi dengan format baru.
    state.broadcast.stop_all();
    let mut guard = state
        .engine
        .lock()
        .map_err(|_| "state terkunci".to_string())?;
    if let Some(old) = guard.take() {
        old.stop();
    }
    let emit_handle = app.clone();
    let engine = Engine::start_with_hub(
        selector.as_deref(),
        state.hub.clone(),
        move |level: LevelEvent| {
            let _ = emit_handle.emit("kalam://level", level);
        },
    )?;
    let status = engine.status();
    *guard = Some(engine);
    Ok(status)
}

#[tauri::command]
fn stop_monitor(state: State<'_, AppState>) -> Result<(), String> {
    state.broadcast.stop_all();
    let mut guard = state
        .engine
        .lock()
        .map_err(|_| "state terkunci".to_string())?;
    if let Some(engine) = guard.take() {
        engine.stop();
    }
    Ok(())
}

#[tauri::command]
fn engine_status(state: State<'_, AppState>) -> EngineStatus {
    match state.engine.lock() {
        Ok(guard) => match guard.as_ref() {
            Some(engine) => engine.status(),
            None => EngineStatus::default(),
        },
        Err(_) => EngineStatus::default(),
    }
}

#[tauri::command]
fn set_gain(state: State<'_, AppState>, gain_db: f32) {
    if let Ok(guard) = state.engine.lock() {
        if let Some(engine) = guard.as_ref() {
            engine.set_gain_db(gain_db);
        }
    }
}

#[tauri::command]
fn start_recording(
    state: State<'_, AppState>,
    title: String,
    speaker: String,
) -> Result<RecordingStatus, String> {
    let guard = state
        .engine
        .lock()
        .map_err(|_| "state terkunci".to_string())?;
    let engine = guard
        .as_ref()
        .ok_or_else(|| "mic belum dipantau; pilih perangkat dulu".to_string())?;
    engine.start_recording(&default_recordings_dir(), &title, &speaker)
}

#[tauri::command]
fn stop_recording(state: State<'_, AppState>) -> Result<RecordingSummary, String> {
    let guard = state
        .engine
        .lock()
        .map_err(|_| "state terkunci".to_string())?;
    let engine = guard
        .as_ref()
        .ok_or_else(|| "mesin audio tidak berjalan".to_string())?;
    engine.stop_recording()
}

#[tauri::command]
fn recordings() -> Vec<RecordingFile> {
    list_recordings(&default_recordings_dir())
}

// ------------------------------------------------------------ tujuan siaran

#[tauri::command]
fn save_destination(
    state: State<'_, AppState>,
    destination: Destination,
    secret: Option<String>,
) -> Result<SettingsView, String> {
    // Tujuan yang sedang jalan tidak diubah di tengah siaran.
    if state.broadcast.is_running(&destination.id) {
        return Err(format!(
            "{} sedang siaran; berhenti dulu sebelum mengubah pengaturan",
            destination.name
        ));
    }
    state
        .broadcast
        .store
        .save_destination(destination, secret.as_deref())?;
    Ok(settings_view(&state))
}

#[tauri::command]
fn delete_destination(state: State<'_, AppState>, id: String) -> Result<SettingsView, String> {
    state.broadcast.stop(&id);
    state.broadcast.store.delete_destination(&id)?;
    Ok(settings_view(&state))
}

fn capture_format(state: &AppState) -> Result<(u32, u16), String> {
    let guard = state
        .engine
        .lock()
        .map_err(|_| "state terkunci".to_string())?;
    let engine = guard
        .as_ref()
        .ok_or_else(|| "mic belum dipantau; pilih perangkat dulu di pengaturan".to_string())?;
    let status = engine.status();
    match (status.sample_rate, status.channels) {
        (Some(rate), Some(channels)) => Ok((rate, channels)),
        _ => Err("format mic belum terbaca; tunggu monitor mic jalan".to_string()),
    }
}

#[tauri::command]
fn start_destination(state: State<'_, AppState>, id: String) -> Result<SettingsView, String> {
    let (rate, channels) = capture_format(&state)?;
    state.broadcast.start_destination(&id, rate, channels)?;
    Ok(settings_view(&state))
}

#[tauri::command]
fn stop_destination(state: State<'_, AppState>, id: String) -> SettingsView {
    state.broadcast.stop(&id);
    settings_view(&state)
}

#[tauri::command]
fn start_enabled_destinations(
    state: State<'_, AppState>,
    protocol: Option<Protocol>,
) -> Result<SettingsView, String> {
    let (rate, channels) = capture_format(&state)?;
    let errors = state.broadcast.start_enabled(protocol, rate, channels);
    if errors.is_empty() {
        Ok(settings_view(&state))
    } else {
        Err(errors.join("\n"))
    }
}

#[tauri::command]
fn broadcast_status(state: State<'_, AppState>) -> Vec<BranchRuntime> {
    state.broadcast.statuses()
}

#[tauri::command]
fn save_poster_image(file_name: String, base64_data: String) -> Result<String, String> {
    save_poster(&file_name, &base64_data)
}

// ------------------------------------------------------------ update

#[tauri::command]
fn save_update_manifest_url(
    state: State<'_, AppState>,
    url: String,
) -> Result<SettingsView, String> {
    state.broadcast.store.save_update_manifest_url(&url)?;
    Ok(settings_view(&state))
}

#[tauri::command]
async fn check_for_update(state: State<'_, AppState>) -> Result<UpdateCheck, String> {
    let url = state.broadcast.store.settings().update_manifest_url;
    let version = env!("CARGO_PKG_VERSION").to_string();
    // Hanya membaca manifest; unduh/pasang menunggu klik operator.
    tauri::async_runtime::spawn_blocking(move || check_update(&version, &url))
        .await
        .map_err(|e| format!("pemeriksaan update gagal dijalankan: {e}"))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            app_info,
            get_settings,
            list_devices,
            start_monitor,
            stop_monitor,
            engine_status,
            set_gain,
            start_recording,
            stop_recording,
            recordings,
            save_destination,
            delete_destination,
            start_destination,
            stop_destination,
            start_enabled_destinations,
            broadcast_status,
            save_poster_image,
            save_update_manifest_url,
            check_for_update
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                if let Some(state) = window.app_handle().try_state::<AppState>() {
                    state.broadcast.stop_all();
                    if let Ok(mut guard) = state.engine.lock() {
                        if let Some(engine) = guard.take() {
                            engine.stop();
                        }
                    }
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("gagal menjalankan Kalam");
}
