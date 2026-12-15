//! Uji mesin sesi melawan perangkat ALSA null di VM pengembangan.
//! Diabaikan secara bawaan karena bergantung perangkat; jalankan
//! manual: cargo test -p app-core --test engine_null -- --ignored
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[test]
#[ignore]
fn mesin_rekam_wav_dari_perangkat_null() {
    let levels = Arc::new(AtomicUsize::new(0));
    let counter = levels.clone();
    let engine = app_core::Engine::start(Some("0"), move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
    })
    .expect("capture perangkat null");
    let dir = std::env::temp_dir().join(format!("siarkajian-engine-{}", std::process::id()));
    let info = engine
        .start_recording(
            &dir,
            false,
            app_core::RecordingFormat::Wav,
            None,
            "Uji Mesin",
            "Penguji",
        )
        .expect("mulai rekam");
    std::thread::sleep(Duration::from_millis(1200));
    let summary = engine.stop_recording().expect("berhenti rekam");
    engine.stop();
    assert!(levels.load(Ordering::SeqCst) > 0, "event level tiba");
    assert_eq!(info.file_name, summary.file_name);
    assert!(
        summary.duration_seconds > 0.5,
        "durasi {}",
        summary.duration_seconds
    );
    assert!(summary.size_bytes > 44);
    let list = app_core::list_recordings(&dir);
    assert_eq!(list.len(), 1);
    assert!(list[0].duration_seconds.unwrap() > 0.5);
    let _ = std::fs::remove_dir_all(&dir);
}
