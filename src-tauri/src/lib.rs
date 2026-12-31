mod commands;
mod connect;
mod export;
mod labels;
mod pipeline;
mod whisper_models;

use commands::{AppState, RecordingStatusPayload};
use notula_llm::SummarizerClient;
use notula_store::Store;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{Emitter, Manager, WindowEvent};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "notula=info".into()),
        )
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state() != ShortcutState::Pressed {
                        return;
                    }
                    let bookmark_shortcut =
                        Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyM);
                    if shortcut == &bookmark_shortcut {
                        if let Some(state) = app.try_state::<AppState>() {
                            let active_info = {
                                let guard = state.active_recording.lock().unwrap();
                                guard.as_ref().map(|s| {
                                    (s.meeting_id.clone(), s.recorder.elapsed_ms())
                                })
                            };
                            if let Some((meeting_id, ts_ms)) = active_info {
                                if let Ok(bm) = state.store.add_bookmark(
                                    &meeting_id,
                                    ts_ms,
                                    Some("Ditandai via Ctrl+Shift+M"),
                                ) {
                                    let _ = app.emit("bookmark-added", &bm);
                                }
                            }
                        }
                    }
                })
                .build(),
        )
        .setup(|app| {
            // NOTULA_DATA_DIR lets development runs stay away from real meetings.
            let data_dir = std::env::var_os("NOTULA_DATA_DIR")
                .map(std::path::PathBuf::from)
                .or_else(|| app.path().app_data_dir().ok())
                .unwrap_or_else(|| std::env::temp_dir().join("notula"));
            std::fs::create_dir_all(&data_dir)?;

            let db_path = data_dir.join("notula.db");
            let store = Arc::new(Store::open(&db_path)?);
            let llm = SummarizerClient::new()?;

            app.manage(AppState {
                store,
                data_dir,
                active_recording: Mutex::new(None),
                llm,
                processing: AtomicBool::new(false),
                cancel_processing: Arc::new(AtomicBool::new(false)),
                downloading: AtomicBool::new(false),
                cancel_download: AtomicBool::new(false),
            });

            // Only now: a window that opens earlier asks for data that is not there yet.
            for window in app.config().app.windows.clone() {
                tauri::WebviewWindowBuilder::from_config(app.handle(), &window)?.build()?;
            }

            // Register global shortcut Ctrl+Shift+M for marking moments during meetings
            let bookmark_shortcut =
                Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyM);
            if let Err(err) = app.global_shortcut().register(bookmark_shortcut) {
                tracing::warn!("Gagal mendaftarkan shortcut global Ctrl+Shift+M: {}", err);
            }

            // Show Mini Floating Bar automatically when main window minimizes during recording
            if let Some(main_win) = app.get_webview_window("main") {
                let app_handle = app.handle().clone();
                main_win.on_window_event(move |event| match event {
                    WindowEvent::CloseRequested { .. } => {
                        // Finish the audio files properly, and do not leave whisper-cli running.
                        if let Some(state) = app_handle.try_state::<AppState>() {
                            if let Err(e) = commands::finalize_recording(&state) {
                                tracing::error!("Rekaman tidak tersimpan rapi saat keluar: {e}");
                            }
                            state.cancel_processing.store(true, Ordering::SeqCst);
                            if state.processing.load(Ordering::SeqCst) {
                                std::thread::sleep(Duration::from_millis(400));
                            }
                        }
                        app_handle.exit(0);
                    }
                    WindowEvent::Resized(_) => {
                        if let Some(m) = app_handle.get_webview_window("main") {
                            let is_minimized = m.is_minimized().unwrap_or(false);
                            let is_recording = app_handle
                                .try_state::<AppState>()
                                .map(|s| s.active_recording.lock().unwrap().is_some())
                                .unwrap_or(false);
                            if is_minimized && is_recording {
                                if let Some(f) = app_handle.get_webview_window("floating") {
                                    let _ = f.show();
                                }
                            }
                        }
                    }
                    _ => {}
                });
            }

            // Lightweight background ticker emitting audio levels & elapsed timer while recording
            let ticker_app = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut interval = tokio::time::interval(Duration::from_millis(100));
                loop {
                    interval.tick().await;
                    if let Some(state) = ticker_app.try_state::<AppState>() {
                        let payload = {
                            let guard = state.active_recording.lock().unwrap();
                            guard.as_ref().map(|sess| RecordingStatusPayload {
                                is_recording: true,
                                meeting_id: Some(sess.meeting_id.clone()),
                                mode: Some(sess.mode),
                                levels: Some(sess.recorder.levels()),
                            })
                        };
                        if let Some(p) = payload {
                            let _ = ticker_app.emit("recording-tick", p);
                        }
                    }
                }
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_audio_devices,
            commands::list_meetings,
            commands::get_meeting_detail,
            commands::create_blank_meeting,
            commands::update_meeting_title,
            commands::delete_meeting,
            commands::search_meetings,
            commands::check_recoverable_meetings,
            commands::recover_meeting,
            commands::start_recording,
            commands::stop_recording,
            commands::get_recording_status,
            commands::add_bookmark_now,
            commands::save_manual_transcript,
            commands::update_segment,
            commands::read_audio,
            commands::get_waveform,
            commands::import_audio_chunk,
            commands::finish_audio_import,
            pipeline::process_recording_now,
            pipeline::summarize_meeting,
            pipeline::cancel_processing,
            pipeline::check_stt,
            whisper_models::get_local_whisper,
            whisper_models::download_whisper_model,
            whisper_models::cancel_model_download,
            whisper_models::delete_whisper_model,
            connect::open_key_page,
            connect::connect_provider,
            commands::update_summary_content,
            commands::add_action_item,
            commands::update_action_item,
            commands::toggle_action_item,
            commands::delete_action_item,
            commands::get_settings,
            commands::save_settings,
            commands::set_endpoint_api_key,
            commands::delete_endpoint_api_key,
            commands::set_stt_api_key,
            commands::delete_stt_api_key,
            commands::has_stt_api_key,
            commands::get_api_key_statuses,
            commands::test_endpoint_connection,
            commands::get_export_whatsapp,
            commands::get_export_markdown,
            commands::get_emergency_prompt,
            commands::export_meeting_file,
            commands::toggle_floating_bar,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Notula Tauri application");
}
