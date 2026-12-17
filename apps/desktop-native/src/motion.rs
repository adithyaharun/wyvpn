use std::time::Duration;

use gpui_kit::component::{Icon, Sizable, Size};
use gpui_kit::{
    Animation, AnimationExt as _, App, ElementId, IntoElement, ParentElement as _, RenderOnce,
    Transformation, Window, div, percentage,
};

use crate::icons::IconName;
#[cfg(target_os = "linux")]
use crate::runtime;

const SHEET_ENTER: Duration = Duration::from_millis(180);
const SHEET_LEAVE: Duration = Duration::from_millis(140);
#[cfg(target_os = "linux")]
const GSETTINGS_TIMEOUT: Duration = Duration::from_millis(500);
const SPIN_PERIOD: Duration = Duration::from_secs(1);

#[cfg(not(target_os = "linux"))]
pub fn refresh(cx: &mut App) {
    cx.set_reduce_motion(system_prefers_reduced_motion());
}

#[cfg(target_os = "linux")]
pub fn refresh(cx: &mut App) {
    let read = runtime::spawn(cx, read_gsettings());
    cx.spawn(async move |cx| {
        if let Ok(Some(reduce)) = read.await {
            cx.update(|cx| cx.set_reduce_motion(reduce));
        }
    })
    .detach();
}

pub fn sheet_duration(leaving: bool, cx: &App) -> Duration {
    match (cx.reduce_motion(), leaving) {
        (true, _) => Duration::ZERO,
        (false, true) => SHEET_LEAVE,
        (false, false) => SHEET_ENTER,
    }
}

#[derive(IntoElement)]
pub struct Spinner {
    id: ElementId,
    size: Size,
}

impl Spinner {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            size: Size::Medium,
        }
    }
}

impl Sizable for Spinner {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl RenderOnce for Spinner {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div().child(
            Icon::new(IconName::LoaderCircle)
                .with_size(self.size)
                .with_animation(
                    self.id,
                    Animation::new(SPIN_PERIOD).repeat(),
                    |icon, delta| icon.transform(Transformation::rotate(percentage(delta))),
                ),
        )
    }
}

#[cfg(target_os = "macos")]
fn system_prefers_reduced_motion() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

#[cfg(target_os = "windows")]
fn system_prefers_reduced_motion() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut animations: i32 = 1;
    // SAFETY: the buffer is a live BOOL, which is what this query writes.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&raw mut animations).cast(),
            0,
        )
    };
    read != 0 && animations == 0
}

#[cfg(target_os = "linux")]
async fn read_gsettings() -> Option<bool> {
    let output = tokio::process::Command::new("/usr/bin/gsettings")
        .args(["get", "org.gnome.desktop.interface", "enable-animations"])
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(GSETTINGS_TIMEOUT, output)
        .await
        .ok()?
        .ok()?;
    Some(animations_disabled(&String::from_utf8_lossy(
        &output.stdout,
    )))
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn system_prefers_reduced_motion() -> bool {
    false
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn animations_disabled(gsettings_output: &str) -> bool {
    gsettings_output.trim() == "false"
}
