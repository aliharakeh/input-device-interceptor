//! Notification-area icon: Open, Mappings on/off, Quit. A click opens the window.
//!
//! Rune's `Tray` runs on its own thread, so its handler only forwards to the `AppHandle`.
//! Dropping the `Tray` removes the icon.

use rune::{AppHandle, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};

use crate::state::State;

/// The application icon (the same file `app.rc` embeds as icon resource 1).
const APP_ICO: &[u8] = include_bytes!("../assets/App.ico");

pub const MENU_OPEN: &str = "open";
pub const MENU_MAPPINGS: &str = "mappings";
pub const MENU_QUIT: &str = "quit";

pub fn menu(mappings_on: bool) -> Vec<TrayItem> {
    vec![
        TrayItem::action(MENU_OPEN, "Open"),
        TrayItem::check(MENU_MAPPINGS, "Mappings", mappings_on),
        TrayItem::Separator,
        TrayItem::action(MENU_QUIT, "Quit"),
    ]
}

/// Installs the tray icon. Open shows the window, Mappings flips the master switch, Quit runs the Quit flow.
pub fn install(app_id: &str, title: &str, handle: AppHandle<State>) -> Result<Tray, String> {
    let icon = tray_icon()?;
    let spec = TraySpec::new(app_id, title, icon).tooltip(title).menu(menu(true));
    Tray::new(spec, move |event| match event {
        // Windows sends Activate on every primary click (so a double click activates twice); `open` is idempotent.
        TrayEvent::Activate { .. } => handle.open(),
        TrayEvent::Menu(id) if id == MENU_OPEN => handle.open(),
        TrayEvent::Menu(id) if id == MENU_MAPPINGS => handle.update(|s: &mut State, _| {
            let on = !s.mappings_enabled;
            s.set_mappings_enabled(on);
        }),
        TrayEvent::Menu(id) if id == MENU_QUIT => handle.update(|s: &mut State, tx| s.begin_quit(tx)),
        _ => {}
    })
    .map_err(|e| e.to_string())
}

/// Every PNG image of `App.ico` as one multi-size `TrayIcon`.
fn tray_icon() -> Result<TrayIcon, String> {
    let mut images = ico_png_images(APP_ICO)?;
    images.sort_by_key(|(size, _)| *size);
    let mut icons = images
        .into_iter()
        .filter(|(size, _)| *size <= 64)
        .map(|(_, png)| TrayIcon::from_png(png).map_err(|e| e.to_string()));
    let first = icons.next().ok_or("App.ico has no PNG image of 64 px or less")??;
    icons.try_fold(first, |icon, next| Ok(icon.with_representation(next?)))
}

/// `(size, png bytes)` for each PNG-compressed image of an `.ico` file (BMP images are skipped).
fn ico_png_images(ico: &[u8]) -> Result<Vec<(u32, &[u8])>, String> {
    let u16_at = |at: usize| ico.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |at: usize| {
        ico.get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    if u16_at(0) != Some(0) || u16_at(2) != Some(1) {
        return Err("not an .ico file".into());
    }
    let count = usize::from(u16_at(4).ok_or("truncated .ico header")?);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let entry = 6 + 16 * i;
        let width = *ico.get(entry).ok_or("truncated .ico directory")?;
        let size = if width == 0 { 256 } else { u32::from(width) };
        let len = u32_at(entry + 8).ok_or("truncated .ico directory")? as usize;
        let offset = u32_at(entry + 12).ok_or("truncated .ico directory")? as usize;
        let data = ico.get(offset..offset + len).ok_or("truncated .ico image")?;
        if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            out.push((size, data));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_icon_has_png_images_for_the_tray() {
        let sizes: Vec<u32> = ico_png_images(APP_ICO).unwrap().into_iter().map(|(s, _)| s).collect();
        assert!(sizes.contains(&16) && sizes.contains(&32), "sizes: {sizes:?}");
        tray_icon().unwrap();
    }

    #[test]
    fn a_non_ico_is_rejected() {
        assert!(ico_png_images(b"\x89PNG").is_err());
    }

    #[test]
    fn the_menu_has_open_mappings_and_quit() {
        assert_eq!(menu(true).len(), 4);
    }
}
