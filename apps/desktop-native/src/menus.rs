use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use gpui_kit::{Menu, MenuItem, OsAction, SystemMenuType};

gpui_kit::actions!(
    wyvpn,
    [
        About,
        CheckForUpdates,
        ThirdPartyLicenses,
        InstallCli,
        Uninstall,
        HideApp,
        HideOthers,
        ShowAll,
        Quit,
        Minimize,
        CloseWindow,
    ]
);

pub fn app_menus() -> Vec<Menu> {
    vec![
        Menu::new("WyVPN").items([
            MenuItem::action("About WyVPN", About),
            MenuItem::action("Check for Updates…", CheckForUpdates).disabled(true),
            MenuItem::action("Third-Party Licenses…", ThirdPartyLicenses).disabled(true),
            MenuItem::separator(),
            MenuItem::action("Install Command Line Tool…", InstallCli).disabled(true),
            MenuItem::action("Uninstall WyVPN…", Uninstall).disabled(true),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Hide WyVPN", HideApp),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::action("Show All", ShowAll),
            MenuItem::separator(),
            MenuItem::action("Quit WyVPN", Quit),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Close Window", CloseWindow),
        ]),
    ]
}

#[cfg(target_os = "macos")]
pub fn install(cx: &mut gpui_kit::App) {
    use gpui_kit::KeyBinding;

    use crate::shell;

    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &About, _| show_about_panel());
    cx.on_action(|_: &Minimize, cx| match cx.active_window() {
        Some(handle) => {
            let _ = handle.update(cx, |_, window, _| window.minimize_window());
        }
        None => key_window_action(KeyWindowAction::Minimize),
    });
    cx.on_action(|_: &CloseWindow, cx| match cx.active_window() {
        Some(handle) => {
            let _ = handle.update(cx, |_, window, _| shell::close_main(window));
        }
        None => key_window_action(KeyWindowAction::Close),
    });
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", HideApp, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
    ]);
    cx.set_menus(app_menus());
}

#[cfg(target_os = "macos")]
enum KeyWindowAction {
    Minimize,
    Close,
}

#[cfg(target_os = "macos")]
fn key_window_action(action: KeyWindowAction) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;

    let Some(thread) = MainThreadMarker::new() else {
        return;
    };
    if let Some(window) = NSApplication::sharedApplication(thread).keyWindow() {
        match action {
            KeyWindowAction::Minimize => window.performMiniaturize(None),
            KeyWindowAction::Close => window.performClose(None),
        }
    }
}

#[cfg(target_os = "macos")]
fn show_about_panel() {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{AnyThread as _, MainThreadMarker};
    use objc2_app_kit::{
        NSAboutPanelOptionApplicationName, NSAboutPanelOptionApplicationVersion,
        NSAboutPanelOptionCredits, NSApplication,
    };
    use objc2_foundation::{NSAttributedString, NSDictionary, NSString};
    use wyvpn_desktop_core::about::REPOSITORY;

    let Some(thread) = MainThreadMarker::new() else {
        return;
    };
    let name = NSString::from_str("WyVPN");
    let version = NSString::from_str(env!("CARGO_PKG_VERSION"));
    let credits = NSAttributedString::initWithString(
        NSAttributedString::alloc(),
        &NSString::from_str(&format!("GitHub: {REPOSITORY}\nLicense: MIT")),
    );
    // SAFETY: the About panel options are an NSString-keyed dictionary of the documented value types.
    unsafe {
        let options = NSDictionary::<NSString, AnyObject>::from_retained_objects(
            &[
                NSAboutPanelOptionApplicationName,
                NSAboutPanelOptionApplicationVersion,
                NSAboutPanelOptionCredits,
            ],
            &[
                Retained::cast_unchecked::<AnyObject>(name),
                Retained::cast_unchecked::<AnyObject>(version),
                Retained::cast_unchecked::<AnyObject>(credits),
            ],
        );
        NSApplication::sharedApplication(thread).orderFrontStandardAboutPanelWithOptions(&options);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(menu: &Menu) -> Vec<String> {
        menu.items
            .iter()
            .map(|item| match item {
                MenuItem::Separator => "-".to_owned(),
                MenuItem::Submenu(menu) => menu.name.to_string(),
                MenuItem::SystemMenu(menu) => menu.name.to_string(),
                MenuItem::Action { name, .. } => name.to_string(),
            })
            .collect()
    }

    fn disabled(menu: &Menu) -> Vec<String> {
        menu.items
            .iter()
            .filter_map(|item| match item {
                MenuItem::Action { name, disabled, .. } if *disabled => Some(name.to_string()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_app_menu_matches_the_webview_build() {
        let menus = app_menus();
        assert_eq!(
            labels(&menus[0]),
            [
                "About WyVPN",
                "Check for Updates…",
                "Third-Party Licenses…",
                "-",
                "Install Command Line Tool…",
                "Uninstall WyVPN…",
                "-",
                "Services",
                "-",
                "Hide WyVPN",
                "Hide Others",
                "Show All",
                "-",
                "Quit WyVPN",
            ]
        );
    }

    #[test]
    fn update_install_and_uninstall_are_shown_disabled() {
        assert_eq!(
            disabled(&app_menus()[0]),
            [
                "Check for Updates…",
                "Third-Party Licenses…",
                "Install Command Line Tool…",
                "Uninstall WyVPN…"
            ]
        );
    }

    fn os_name(action: Option<OsAction>) -> &'static str {
        match action {
            Some(OsAction::Undo) => "undo",
            Some(OsAction::Redo) => "redo",
            Some(OsAction::Cut) => "cut",
            Some(OsAction::Copy) => "copy",
            Some(OsAction::Paste) => "paste",
            Some(OsAction::SelectAll) => "select-all",
            None => "none",
        }
    }

    #[test]
    fn edit_menu_uses_the_standard_os_actions() {
        let menus = app_menus();
        assert_eq!(menus[1].name, "Edit");
        let actions: Vec<_> = menus[1]
            .items
            .iter()
            .filter_map(|item| match item {
                MenuItem::Action {
                    name, os_action, ..
                } => Some(format!("{name}:{}", os_name(*os_action))),
                _ => None,
            })
            .collect();
        assert_eq!(
            actions,
            [
                "Undo:undo",
                "Redo:redo",
                "Cut:cut",
                "Copy:copy",
                "Paste:paste",
                "Select All:select-all"
            ]
        );
    }

    #[test]
    fn window_menu_has_minimize_and_close() {
        let menus = app_menus();
        assert_eq!(menus[2].name, "Window");
        assert_eq!(labels(&menus[2]), ["Minimize", "Close Window"]);
        assert!(disabled(&menus[2]).is_empty());
    }
}
