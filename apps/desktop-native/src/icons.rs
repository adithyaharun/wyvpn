use std::borrow::Cow;

pub use gpui_kit::assets::IconName;
use gpui_kit::assets::icon_assets;
use gpui_kit::{AssetSource, Result, SharedString};

icon_assets!(
    Lucide,
    [
        BellOff,
        Bug,
        CircleArrowDown,
        ClockAlert,
        CloudDownload,
        Code,
        FilePlus,
        Pencil,
        Plug,
        Power,
        Scale,
        ScrollText,
        ServerOff,
        ShieldAlert,
        ShieldCheck,
        ShieldOff,
        Trash,
        Unplug,
        X,
    ]
);

pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match Lucide.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = Lucide.list(path)?;
        paths.extend(gpui_kit::assets::Assets.list(path)?);
        Ok(paths)
    }
}

#[cfg(test)]
pub const USED: &[IconName] = &[
    IconName::Bell,
    IconName::BellOff,
    IconName::Bug,
    IconName::Check,
    IconName::ChevronDown,
    IconName::ChevronRight,
    IconName::CircleAlert,
    IconName::CircleArrowDown,
    IconName::ClockAlert,
    IconName::CloudDownload,
    IconName::Code,
    IconName::Copy,
    IconName::ExternalLink,
    IconName::FilePlus,
    IconName::Info,
    IconName::LoaderCircle,
    IconName::Minus,
    IconName::Pencil,
    IconName::Plug,
    IconName::Power,
    IconName::RefreshCw,
    IconName::Scale,
    IconName::ScrollText,
    IconName::ServerOff,
    IconName::Settings,
    IconName::ShieldAlert,
    IconName::ShieldCheck,
    IconName::ShieldOff,
    IconName::Star,
    IconName::Trash,
    IconName::TriangleAlert,
    IconName::Unplug,
    IconName::X,
];
