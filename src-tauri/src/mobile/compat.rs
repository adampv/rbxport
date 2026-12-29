//! Tauri compiles window chrome and the menu bar out on mobile. These traits put
//! the missing methods back as no-ops, so the desktop call sites stay untouched.
use tauri::{App, AppHandle, Builder, Runtime, WebviewWindow};

pub trait WindowCompat {
    fn unminimize(&self) -> tauri::Result<()>;
    fn hide_menu(&self) -> tauri::Result<()>;
}
impl<R: Runtime> WindowCompat for WebviewWindow<R> {
    fn unminimize(&self) -> tauri::Result<()> { Ok(()) }
    fn hide_menu(&self) -> tauri::Result<()> { Ok(()) }
}

pub trait AppMenuCompat {
    fn set_menu(&mut self, menu: ()) -> tauri::Result<()>;
}
impl<R: Runtime> AppMenuCompat for App<R> {
    fn set_menu(&mut self, _menu: ()) -> tauri::Result<()> { Ok(()) }
}

pub struct NoMenuEvent;
impl NoMenuEvent {
    #[allow(clippy::unused_self, reason = "called as a method")]
    pub fn id(&self) -> &'static str { "" }
}
pub trait BuilderCompat<R: Runtime>: Sized {
    fn on_menu_event<F: Fn(&AppHandle<R>, NoMenuEvent) + Send + Sync + 'static>(self, _f: F) -> Self { self }
}
impl<R: Runtime> BuilderCompat<R> for Builder<R> {}
