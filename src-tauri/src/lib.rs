//! Pingilot app crate: Tauri setup and the glue between `pingilot-core`
//! (pure logic) and `pingilot-win` (WebView2). See docs/SPEC.md "Architecture".

mod app;
mod badges;
mod bridge;
mod notify;
mod onepassword;
mod scheduler;
mod services;
mod state;
mod ui_api;

pub fn run() {
    app::init_tracing();

    tauri::Builder::default()
        // Must be the first plugin registered.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            app::focus_main(app)
        }))
        .invoke_handler(tauri::generate_handler![
            ui_api::app_info,
            ui_api::list_services,
            ui_api::add_custom_service,
            ui_api::activate_service,
        ])
        .setup(|app| {
            app::create_main_window(app.handle())?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .unwrap_or_else(|e| {
            tracing::error!("Pingilot failed to start: {e}");
            std::process::exit(1);
        });
}
