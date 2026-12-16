use std::error::Error;
use std::sync::Arc;

use tokio::sync::mpsc::UnboundedSender;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    Show,
    Quit,
}

pub struct Tray {
    _icon: TrayIcon,
}

pub fn spawn(commands: UnboundedSender<TrayCommand>) -> Result<Tray, Box<dyn Error>> {
    let show = MenuItem::new("Show WyVPN", true, None);
    let quit = MenuItem::new("Quit", true, None);
    let menu = Menu::with_items(&[&show, &quit])?;

    let show_id = show.id().clone();
    let quit_id = quit.id().clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        let command = if event.id == show_id {
            TrayCommand::Show
        } else if event.id == quit_id {
            TrayCommand::Quit
        } else {
            return;
        };
        let _ = commands.send(command);
    })));

    let builder = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("WyVPN");
    #[cfg(target_os = "macos")]
    let builder = builder.with_icon_templated(placeholder_icon());
    #[cfg(not(target_os = "macos"))]
    let builder = builder.with_icon(placeholder_icon());
    let icon = builder.build()?;
    Ok(Tray { _icon: icon })
}

fn placeholder_icon() -> Icon {
    const SIZE: u32 = 32;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (dx, dy) = (x as i32 - 16, y as i32 - 16);
            let inside = dx * dx + dy * dy <= 12 * 12;
            rgba.extend_from_slice(&[128, 128, 128, if inside { 255 } else { 0 }]);
        }
    }
    Icon::from_rgba(rgba, SIZE, SIZE).expect("placeholder icon")
}
