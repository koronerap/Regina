//! Regina video düzenleyici.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent;
mod analysis;
mod app;
mod app_icon;
mod assistant_ui;
mod captions;
mod color_widgets;
mod daw_ws;
mod dialogs;
mod dock;
mod edit_tools;
mod editor;
mod expr;
mod fsdialog;
mod i18n;
mod i18n_en;
mod i18n_en2;
mod icons;
mod image_ws;
mod interchange_ui;
mod kb_map;
mod keymap;
#[cfg(test)]
mod layout_check;
mod library;
mod links;
mod menus;
mod onboarding;
mod palette;
mod panels;
mod prefs;
mod pro_cmds;
mod project_tools;
mod record;
mod render_queue;
mod script_ui;
mod secrets;
mod settings_ui;
mod subtitles;
mod templates;
mod theme;
#[cfg(test)]
mod ui_tests;
mod wave_ws;
mod welcome;
mod widgets;

use std::path::PathBuf;

fn log_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("Regina").join("logs")
}

fn init_logging() -> Option<tracing_appender::non_blocking::WorkerGuard> {
    use tracing_subscriber::prelude::*;
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        "info,wgpu_core=warn,wgpu_hal=warn,naga=warn,eframe=warn,egui_wgpu=warn".into()
    });
    let dir = log_dir();
    let _ = std::fs::create_dir_all(&dir);
    let file_appender = tracing_appender::rolling::daily(&dir, "regina.log");
    let (file_writer, guard) = tracing_appender::non_blocking(file_appender);
    tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer().with_target(false))
        .with(tracing_subscriber::fmt::layer().with_ansi(false).with_writer(file_writer))
        .init();
    Some(guard)
}

fn main() -> eframe::Result {
    let _guard = init_logging();
    // Çökmelerde ayrıntıyı günlüğe yaz (otomatik kayıt, bir sonraki açılışta kurtarmayı sunar).
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!(
            "beklenmeyen hata: {info}
{}",
            std::backtrace::Backtrace::force_capture()
        );
        default_hook(info);
    }));
    tracing::info!("Regina {} başlatılıyor", env!("CARGO_PKG_VERSION"));
    regina_media::init();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Regina")
            .with_app_id("regina")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([960.0, 600.0])
            .with_icon(std::sync::Arc::new(app_icon::icon_data())),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native("Regina", options, Box::new(|cc| Ok(Box::new(app::ReginaApp::new(cc)))))
}
