//! Pingilot app crate: Tauri setup and the glue between `pingilot-core`
//! (pure logic) and `pingilot-win` (WebView2). See docs/SPEC.md "Architecture".

mod app;
mod badges;
mod bridge;
mod hotkey;
mod location;
mod notify;
mod onepassword;
mod perf;
mod portability;
mod recipes;
mod scheduler;
mod service_menu;
mod services;
mod settings;
mod state;
#[cfg(test)]
mod test_support;
mod ui_api;
mod updater;

pub fn run() {
    perf::mark_process_start();
    app::init_tracing();

    tauri::Builder::default()
        // Must be the first plugin registered.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            app::focus_main(app)
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(hotkey::plugin())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updater::UpdateState::default())
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::SIZE
                        | tauri_plugin_window_state::StateFlags::POSITION
                        | tauri_plugin_window_state::StateFlags::MAXIMIZED,
                )
                .build(),
        )
        .on_menu_event(|app, event| {
            service_menu::handle_menu_event(app, event.id().as_ref());
        })
        .invoke_handler(tauri::generate_handler![
            ui_api::app_info,
            ui_api::ui_ready,
            ui_api::quit_app,
            ui_api::rank_services,
            ui_api::list_services,
            ui_api::list_recipes,
            ui_api::add_service,
            ui_api::add_custom_service,
            ui_api::activate_service,
            ui_api::list_all_services,
            ui_api::list_workspaces,
            ui_api::add_workspace,
            ui_api::update_workspace,
            ui_api::remove_workspace,
            ui_api::reorder_workspace,
            ui_api::switch_workspace,
            ui_api::move_service_to_workspace,
            ui_api::set_modal_open,
            ui_api::get_dnd,
            ui_api::set_dnd,
            ui_api::list_permission_prompts,
            ui_api::respond_permission_prompt,
            ui_api::get_service_settings,
            ui_api::update_service_notifications,
            ui_api::update_service_badge,
            ui_api::rename_service,
            ui_api::reset_service_permissions,
            ui_api::simulate_toast_click,
            ui_api::list_inbox,
            ui_api::open_inbox_entry,
            ui_api::dismiss_inbox_entry,
            ui_api::clear_inbox,
            ui_api::reload_service,
            ui_api::wait_unresponsive_service,
            ui_api::set_top_inset,
            ui_api::onepassword_fill,
            ui_api::onepassword_pick,
            ui_api::onepassword_dismiss,
            ui_api::get_diagnostics,
            ui_api::get_hotkey_status,
            ui_api::show_service_menu,
            ui_api::update_service_appearance,
            ui_api::update_service_resources,
            ui_api::get_settings,
            ui_api::update_settings,
            ui_api::open_recipes_folder,
            ui_api::get_licenses,
            onepassword::op_detect,
            onepassword::op_test_connection,
            portability::get_config_location,
            portability::export_config,
            portability::begin_import,
            portability::begin_import_from_disk,
            portability::cancel_import,
            portability::apply_import,
            portability::choose_config_location,
            portability::choose_download_folder,
            portability::set_config_location,
            portability::inspect_config_target,
            ui_api::reorder_service,
            ui_api::remove_service,
            updater::get_pending_update,
            updater::check_for_update,
            updater::install_update,
        ])
        .setup(|app| {
            app::create_main_window(app.handle())?;
            updater::start(app.handle());
            Ok(())
        })
        .run(tauri::generate_context!())
        .unwrap_or_else(|e| {
            tracing::error!("Pingilot failed to start: {e}");
            std::process::exit(1);
        });
}
