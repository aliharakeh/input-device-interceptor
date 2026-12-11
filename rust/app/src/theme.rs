//! The "Signal" theme: a rune-kit `Kit` derived from three seed colours per scheme
//! (`Kit::from_palette`) plus overrides for radii, the type scale, frosted popups and the
//! status colours rune-kit does not name (mapped / blocked / default still runs / info).
//!
//! Everything visual that is not a rune-kit component default lives here: the views only read
//! [`Theme`] (`kit`, `status`, `ty`, springs), never raw colours or sizes.

use rune::{Color, Spring, TextStyle};
use rune_kit::{Kit, PaletteSeed, Radius};

/// Seed, surface and status colours for one scheme, as `#RRGGBB`.
struct Scheme {
    bg: &'static str,
    fg: &'static str,
    accent: &'static str,
    surface: &'static str,
    raised: &'static str,
    muted: &'static str,
    mapped: &'static str,
    blocked: &'static str,
    default_runs: &'static str,
    info: &'static str,
}

const DARK: Scheme = Scheme {
    bg: "#0D1015",
    fg: "#E7ECF3",
    accent: "#3EE6C1",
    surface: "#141922",
    raised: "#1A2130",
    muted: "#8A94A6",
    mapped: "#4ADE80",
    blocked: "#FB7185",
    default_runs: "#FBBF24",
    info: "#7AA2FF",
};

const LIGHT: Scheme = Scheme {
    bg: "#F6F7F9",
    fg: "#121722",
    accent: "#0FA987",
    surface: "#FFFFFF",
    raised: "#EEF1F5",
    muted: "#5B6576",
    mapped: "#16A34A",
    blocked: "#E11D48",
    default_runs: "#B45309",
    info: "#3B63D9",
};

/// Corner radii: controls 8, cards 14, the signal tile 20.
pub const RADIUS_CONTROL: f32 = 8.0;
pub const RADIUS_CARD: f32 = 14.0;
pub const RADIUS_TILE: f32 = 20.0;

pub fn color(hex: &str) -> Color {
    rune::color::hex(hex).unwrap_or_else(|| panic!("theme colour {hex} is not #RRGGBB"))
}

/// Status colours rune-kit has no token for, plus the two surfaces the plan names.
#[derive(Clone, Copy, Debug)]
pub struct Status {
    pub accent: Color,
    pub mapped: Color,
    pub blocked: Color,
    pub default_runs: Color,
    pub info: Color,
    pub surface: Color,
    pub raised: Color,
}

/// The type scale: Inter 12 / 13 / 15 / 20 / 28; JetBrains Mono for codes.
#[derive(Clone, Copy, Debug)]
pub struct TypeScale {
    pub caption: TextStyle,
    pub body: TextStyle,
    pub body_medium: TextStyle,
    pub title: TextStyle,
    pub heading: TextStyle,
    pub display: TextStyle,
    pub mono: TextStyle,
    pub mono_small: TextStyle,
    pub mono_display: TextStyle,
}

impl TypeScale {
    fn new() -> Self {
        Self {
            caption: TextStyle::new(12.0, 440.0).lh(16.0),
            body: TextStyle::new(13.0, 420.0).lh(20.0),
            body_medium: TextStyle::new(13.0, 560.0).lh(20.0),
            title: TextStyle::new(15.0, 600.0).lh(22.0),
            heading: TextStyle::new(20.0, 620.0).lh(28.0),
            display: TextStyle::new(28.0, 640.0).lh(34.0),
            mono: TextStyle::new(12.0, 440.0).lh(18.0).mono(),
            mono_small: TextStyle::new(11.0, 440.0).lh(16.0).mono(),
            mono_display: TextStyle::new(28.0, 560.0).lh(34.0).mono(),
        }
    }
}

/// One scheme: the kit, the extra colours and the type scale.
pub struct Theme {
    pub kit: Kit,
    pub status: Status,
    pub ty: TypeScale,
    pub dark: bool,
}

impl Theme {
    /// A bouncy spring for pulses and the signal tile.
    pub fn snappy() -> Spring {
        Spring::new(0.22, 0.25)
    }

    /// Chip colours for a status colour: `(fill, ink, border)`.
    pub fn chip(&self, c: Color) -> (Color, Color, Color) {
        (c.alpha(if self.dark { 0.16 } else { 0.12 }), c, c.alpha(0.45))
    }
}

/// Both schemes, built once (deriving a kit is OKLab math, not free per frame).
pub struct Themes {
    dark: Theme,
    light: Theme,
}

impl Themes {
    pub fn new() -> Self {
        Self {
            dark: build(&DARK, true),
            light: build(&LIGHT, false),
        }
    }

    pub fn get(&self, dark: bool) -> &Theme {
        if dark { &self.dark } else { &self.light }
    }
}

impl Default for Themes {
    fn default() -> Self {
        Self::new()
    }
}

fn build(s: &Scheme, dark: bool) -> Theme {
    let mut kit = Kit::from_palette(PaletteSeed {
        bg: color(s.bg),
        fg: color(s.fg),
        accent: color(s.accent),
    });
    // Surfaces: page `bg`, cards `surface`, raised controls `raised`.
    kit.c.bg_base = color(s.bg);
    kit.c.layer_01 = color(s.surface);
    kit.c.surface_raised = color(s.raised);
    kit.c.text_muted = color(s.muted);
    kit.c.text_weak = color(s.muted);
    kit.c.text_accent = color(s.accent);
    // Switch knobs: the palette derives them from the text colour, which is near-black in the light
    // scheme. A light knob reads on both the off track and the accent track in both schemes.
    if !dark {
        kit.c.knob = color("#FFFFFF");
        kit.c.knob_on = color("#FFFFFF");
        kit.c.layer_04 = color("#B8C0CC");
    } else {
        kit.c.knob = color("#E7ECF3");
        kit.c.knob_on = color("#F6F9FC");
    }
    // Radii: 8 controls, 14 cards, 20 for the signal tile.
    kit.radius = Radius {
        xs: 4.0,
        sm: 6.0,
        md: RADIUS_CONTROL,
        lg: RADIUS_CARD,
        xl: RADIUS_TILE,
    };
    // Type: Inter 12/13/15/20/28.
    let ty = TypeScale::new();
    kit.ty.ui = ty.body;
    kit.ty.ui_medium = ty.body_medium;
    kit.ty.ui_compact = ty.body.lh(16.0);
    kit.ty.small = ty.caption;
    kit.ty.small_medium = TextStyle::new(12.0, 560.0).lh(16.0);
    kit.ty.mono = ty.mono;
    // Frosted popups (menus, selects, comboboxes, tooltips).
    // Popups stay fully opaque: the frosted backdrop let the rows underneath show through.
    kit.metrics.popup_backdrop = None;
    let status = Status {
        accent: color(s.accent),
        mapped: color(s.mapped),
        blocked: color(s.blocked),
        default_runs: color(s.default_runs),
        info: color(s.info),
        surface: color(s.surface),
        raised: color(s.raised),
    };
    Theme { kit, status, ty, dark }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_schemes_parse_and_derive_the_right_appearance() {
        let themes = Themes::new();
        assert!(themes.get(true).kit.dark, "dark seed derives a dark kit");
        assert!(!themes.get(false).kit.dark, "light seed derives a light kit");
        assert_eq!(themes.get(true).status.accent, color("#3EE6C1"));
        assert_eq!(themes.get(false).status.accent, color("#0FA987"));
        assert_eq!(themes.get(true).kit.radius.lg, RADIUS_CARD);
    }

    #[test]
    fn status_colours_follow_the_plan_table() {
        let t = Themes::new();
        assert_eq!(t.get(true).status.mapped, color("#4ADE80"));
        assert_eq!(t.get(true).status.blocked, color("#FB7185"));
        assert_eq!(t.get(false).status.default_runs, color("#B45309"));
        assert_eq!(t.get(false).status.info, color("#3B63D9"));
    }
}
