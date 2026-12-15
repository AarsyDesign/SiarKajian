//! Lapisan Tauri SiarKajian tahap 1.
//!
//! Perintah yang disambungkan ke UI glass: daftar perangkat
//! input, monitor level mic langsung (event `siarkajian://level`),
//! mulai/berhenti rekam WAV lokal, status mesin, dan daftar
//! rekaman lokal. Cabang AzuraCast/Telegram terkunci dan
//! dilaporkan apa adanya; tidak ada siaran, tidak ada password
//! atau Stream Key yang diminta/diterima/disimpan di sini.

use std::sync::Mutex;

use app_core::{
    default_recordings_dir, list_input_devices, list_recordings, locked_branches, BranchStatus,
    Engine, EngineStatus, LevelEvent, RecordingFile, RecordingStatus, RecordingSummary,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Default)]
struct AppState {
    engine: Mutex<Option<Engine>>,
}

#[derive(Serialize)]
struct DeviceDto {
    index: usize,
    name: String,
    is_default: bool,
    default_format: Option<String>,
}

#[derive(Serialize)]
struct AppInfo {
    recordings_dir: String,
    branches: Vec<BranchStatus>,
}

#[tauri::command]
fn app_info() -> AppInfo {
    AppInfo {
        recordings_dir: default_recordings_dir().to_string_lossy().into_owned(),
        branches: locked_branches(),
    }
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

/// Mulai (atau ganti) monitor mic. Level dikirim sebagai event
/// `siarkajian://level` dengan payload LevelEvent.
#[tauri::command]
fn start_monitor(
    app: AppHandle,
    state: State<'_, AppState>,
    selector: Option<String>,
) -> Result<EngineStatus, String> {
    let mut guard = state
        .engine
        .lock()
        .map_err(|_| "state terkunci".to_string())?;
    if let Some(old) = guard.take() {
        old.stop();
    }
    let emit_handle = app.clone();
    let engine = Engine::start(selector.as_deref(), move |level: LevelEvent| {
        let _ = emit_handle.emit("siarkajian://level", level);
    })?;
    let status = engine.status();
    *guard = Some(engine);
    Ok(status)
}

#[tauri::command]
fn stop_monitor(state: State<'_, AppState>) -> Result<(), String> {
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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            app_info,
            list_devices,
            start_monitor,
            stop_monitor,
            engine_status,
            set_gain,
            start_recording,
            stop_recording,
            recordings
        ])
        .on_window_event(|window, event| {
            // Tutup jendela: finalisasi rekaman yang masih jalan
            // lewat Engine::stop agar WAV tidak rusak.
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                if let Some(state) = window.app_handle().try_state::<AppState>() {
                    if let Ok(mut guard) = state.engine.lock() {
                        if let Some(engine) = guard.take() {
                            engine.stop();
                        }
                    }
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("gagal menjalankan SiarKajian");
}
