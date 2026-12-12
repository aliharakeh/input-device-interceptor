//! The app's own icons: 16-point line glyphs, tinted by the control that draws them.

use rune::Icon;

macro_rules! glyph {
    ($name:ident, $id:literal, $body:literal) => {
        pub static $name: Icon = Icon {
            name: $id,
            view: 16.0,
            body: $body,
        };
    };
}

glyph!(
    MORE,
    "idi-more",
    r#"<circle cx="3.5" cy="8" r="1.25" fill="currentColor"/><circle cx="8" cy="8" r="1.25" fill="currentColor"/><circle cx="12.5" cy="8" r="1.25" fill="currentColor"/>"#
);
glyph!(
    COPY,
    "idi-copy",
    r#"<rect x="5.5" y="5.5" width="7" height="7.5" rx="1.5" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M10.5 3.5H5A1.5 1.5 0 0 0 3.5 5V10.5" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" fill="none"/>"#
);
glyph!(
    CLEAR,
    "idi-clear",
    r#"<path d="M3.5 4.5H12.5M6.5 4.5V3.25h3V4.5M5 4.5L5.5 12.5h5L11 4.5" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
glyph!(
    PAUSE,
    "idi-pause",
    r#"<rect x="4.5" y="3.5" width="2.5" height="9" rx="0.8" fill="currentColor"/><rect x="9" y="3.5" width="2.5" height="9" rx="0.8" fill="currentColor"/>"#
);
glyph!(
    PLAY,
    "idi-play",
    r#"<path d="M5 3.5L12 8L5 12.5Z" fill="currentColor" stroke="currentColor" stroke-width="1" stroke-linejoin="round"/>"#
);
glyph!(
    SETTINGS,
    "idi-settings",
    r#"<path d="M3 5H13M3 11H13" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/><circle cx="6" cy="5" r="1.7" fill="currentColor"/><circle cx="10.5" cy="11" r="1.7" fill="currentColor"/>"#
);
glyph!(
    CHEVRON,
    "idi-chevron",
    r#"<path d="M6 4L10 8L6 12" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
glyph!(
    KEYBOARD,
    "idi-keyboard",
    r#"<rect x="2" y="4" width="12" height="8" rx="1.8" stroke="currentColor" stroke-width="1.1" fill="none"/><path d="M4.5 7H5.5M7.5 7H8.5M10.5 7H11.5M5 9.5H11" stroke="currentColor" stroke-width="1.1" stroke-linecap="round"/>"#
);
glyph!(
    CLOSE,
    "idi-close",
    r#"<path d="M4 4L12 12M12 4L4 12" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/>"#
);
glyph!(
    EYE,
    "idi-eye",
    r#"<path d="M1.75 8S4 3.75 8 3.75 14.25 8 14.25 8 12 12.25 8 12.25 1.75 8 1.75 8Z" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round" fill="none"/><circle cx="8" cy="8" r="2" stroke="currentColor" stroke-width="1.2" fill="none"/>"#
);
glyph!(
    EYE_OFF,
    "idi-eye-off",
    r#"<path d="M1.75 8S4 3.75 8 3.75 14.25 8 14.25 8 12 12.25 8 12.25 1.75 8 1.75 8Z" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round" fill="none"/><path d="M2.5 2.5L13.5 13.5" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/>"#
);
