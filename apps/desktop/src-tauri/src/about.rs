pub use wyvpn_desktop_core::about::*;

#[cfg(target_os = "macos")]
const MENU_LICENSES: &str = "licenses";
#[cfg(target_os = "macos")]
const MENU_CHECK_UPDATES: &str = "menu_check_updates";
#[cfg(target_os = "macos")]
const MENU_INSTALL_CLI: &str = "install_cli";
#[cfg(target_os = "macos")]
const MENU_UNINSTALL: &str = "uninstall";

#[cfg(target_os = "macos")]
pub fn install_menu(app: &tauri::AppHandle) -> tauri::Result<()> {
    use tauri::menu::{AboutMetadata, Menu, MenuItem, PredefinedMenuItem, Submenu};

    let metadata = AboutMetadata {
        name: Some("WyVPN".to_owned()),
        version: Some(app.package_info().version.to_string()),
        short_version: Some(app.package_info().version.to_string()),
        website: Some(REPOSITORY.to_owned()),
        website_label: Some("GitHub".to_owned()),
        license: Some("MIT".to_owned()),
        icon: app.default_window_icon().cloned(),
        ..Default::default()
    };
    let app_menu = Submenu::with_items(
        app,
        "WyVPN",
        true,
        &[
            &PredefinedMenuItem::about(app, Some("About WyVPN"), Some(metadata))?,
            &MenuItem::with_id(
                app,
                MENU_CHECK_UPDATES,
                "Check for Updates…",
                true,
                None::<&str>,
            )?,
            &MenuItem::with_id(
                app,
                MENU_LICENSES,
                "Third-Party Licenses…",
                true,
                None::<&str>,
            )?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(
                app,
                MENU_INSTALL_CLI,
                "Install Command Line Tool…",
                true,
                None::<&str>,
            )?,
            &MenuItem::with_id(app, MENU_UNINSTALL, "Uninstall WyVPN…", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::services(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, None)?,
            &PredefinedMenuItem::hide_others(app, None)?,
            &PredefinedMenuItem::show_all(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::quit(app, None)?,
        ],
    )?;
    let edit_menu = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
        ],
    )?;
    let window_menu = Submenu::with_items(
        app,
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(app, None)?,
            &PredefinedMenuItem::close_window(app, None)?,
        ],
    )?;
    app.set_menu(Menu::with_items(
        app,
        &[&app_menu, &edit_menu, &window_menu],
    )?)?;
    app.on_menu_event(|app, event| match event.id().as_ref() {
        MENU_CHECK_UPDATES => crate::updater::check_from_menu(app),
        MENU_LICENSES => crate::shell::show_licenses(app),
        MENU_INSTALL_CLI => crate::maintenance::install_cli(app),
        MENU_UNINSTALL => crate::maintenance::uninstall(app),
        _ => {}
    });
    Ok(())
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn app_menu_and_tray_use_different_update_ids() {
        assert_ne!(MENU_CHECK_UPDATES, crate::model::CHECK_UPDATES);
    }
}
