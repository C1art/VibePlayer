use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
};

use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, FontTweak,
    Stroke, TextStyle, Vec2, Visuals,
};
use serde::{Deserialize, Serialize};

/// Behind everything.
pub const BACKGROUND: Color32 = Color32::from_rgb(10, 10, 12);
/// Bars, side panels and windows.
pub const PANEL: Color32 = Color32::from_rgb(24, 24, 28);
/// Controls that lie on a panel.
pub const PANEL_RAISED: Color32 = Color32::from_rgb(34, 34, 40);
/// Places to type or draw in.
pub const FIELD: Color32 = Color32::from_rgb(16, 16, 20);
pub const HOVER: Color32 = Color32::from_rgb(48, 48, 58);
pub const BORDER: Color32 = Color32::from_rgb(52, 52, 62);
/// The empty part of a slider.
pub const TRACK: Color32 = Color32::from_rgba_premultiplied(70, 70, 80, 200);
pub const TEXT: Color32 = Color32::from_rgb(236, 236, 240);
pub const TEXT_DIM: Color32 = Color32::from_rgb(160, 160, 172);
pub const DANGER: Color32 = Color32::from_rgb(255, 99, 99);
pub const WARNING: Color32 = Color32::from_rgb(255, 196, 61);
pub const SUCCESS: Color32 = Color32::from_rgb(88, 214, 141);

const DARK_TEXT: Color32 = Color32::from_rgb(16, 16, 20);

/// The accent color, which the app icon follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorTheme {
    Teal,
    Ocean,
    Mint,
    Amber,
    Coral,
    Purple,
    Graphite,
}

impl ColorTheme {
    pub const ALL: [Self; 7] = [
        Self::Teal,
        Self::Ocean,
        Self::Mint,
        Self::Amber,
        Self::Coral,
        Self::Purple,
        Self::Graphite,
    ];

    /// The name of its icon files.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Teal => "teal",
            Self::Ocean => "ocean",
            Self::Mint => "mint",
            Self::Amber => "amber",
            Self::Coral => "coral",
            Self::Purple => "purple",
            Self::Graphite => "graphite",
        }
    }

    pub const fn accent(self) -> Color32 {
        match self {
            Self::Teal => Color32::from_rgb(20, 184, 166),
            Self::Ocean => Color32::from_rgb(59, 130, 246),
            Self::Mint => Color32::from_rgb(52, 211, 153),
            Self::Amber => Color32::from_rgb(245, 158, 11),
            Self::Coral => Color32::from_rgb(242, 84, 91),
            Self::Purple => Color32::from_rgb(124, 92, 255),
            Self::Graphite => Color32::from_rgb(230, 230, 234),
        }
    }

    /// Lighter, for hovered controls and for text and lines on dark ground.
    const fn accent_soft(self) -> Color32 {
        match self {
            Self::Teal => Color32::from_rgb(94, 234, 212),
            Self::Ocean => Color32::from_rgb(147, 197, 253),
            Self::Mint => Color32::from_rgb(110, 231, 183),
            Self::Amber => Color32::from_rgb(252, 211, 77),
            Self::Coral => Color32::from_rgb(252, 165, 165),
            Self::Purple => Color32::from_rgb(160, 140, 255),
            Self::Graphite => Color32::WHITE,
        }
    }

    const fn on_accent(self) -> Color32 {
        match self {
            Self::Ocean | Self::Coral | Self::Purple => Color32::WHITE,
            Self::Teal | Self::Mint | Self::Amber | Self::Graphite => DARK_TEXT,
        }
    }
}

/// The theme in use, as its position in [`ColorTheme::ALL`]. Read while painting, so it is kept
/// where every control can reach it.
static CURRENT: AtomicU8 = AtomicU8::new(0);

fn current() -> ColorTheme {
    let index = usize::from(CURRENT.load(Ordering::Relaxed));
    ColorTheme::ALL
        .get(index)
        .copied()
        .unwrap_or(ColorTheme::Teal)
}

pub fn accent() -> Color32 {
    current().accent()
}

pub fn accent_soft() -> Color32 {
    current().accent_soft()
}

/// Text and icons on the accent color.
pub fn on_accent() -> Color32 {
    current().on_accent()
}

/// Styles the whole interface. Call it again to switch the theme.
pub fn apply(context: &Context, theme: ColorTheme) {
    let index = (0..)
        .zip(ColorTheme::ALL)
        .find_map(|(index, other)| (other == theme).then_some(index));
    CURRENT.store(index.unwrap_or(0), Ordering::Relaxed);
    context.set_theme(egui::Theme::Dark);
    context.set_visuals(visuals());
    context.global_style_mut(|style| {
        style.spacing.item_spacing = Vec2::new(8.0, 8.0);
        style.spacing.button_padding = Vec2::new(10.0, 4.0);
        style.spacing.interact_size.y = 26.0;
        style.spacing.slider_rail_height = 4.0;
        style.spacing.menu_margin = egui::Margin::same(8);
        let proportional = |size| FontId::new(size, FontFamily::Proportional);
        style.text_styles = [
            (TextStyle::Small, proportional(12.0)),
            (TextStyle::Body, proportional(14.0)),
            (TextStyle::Button, proportional(14.0)),
            (TextStyle::Heading, proportional(18.0)),
            (
                TextStyle::Monospace,
                FontId::new(13.5, FontFamily::Monospace),
            ),
        ]
        .into();
    });
}

fn visuals() -> Visuals {
    let mut visuals = Visuals::dark();
    visuals.panel_fill = BACKGROUND;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = FIELD;
    visuals.text_edit_bg_color = Some(FIELD);
    visuals.faint_bg_color = PANEL_RAISED;
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.menu_corner_radius = CornerRadius::same(10);
    visuals.window_stroke = Stroke::new(1.0, BORDER);
    visuals.selection.bg_fill = accent();
    visuals.selection.stroke = Stroke::new(1.0, on_accent());
    visuals.hyperlink_color = accent_soft();
    visuals.warn_fg_color = WARNING;
    visuals.error_fg_color = DANGER;
    visuals.weak_text_color = Some(TEXT_DIM);

    let widgets = &mut visuals.widgets;
    for (state, fill, text) in [
        (&mut widgets.noninteractive, PANEL, TEXT),
        (&mut widgets.inactive, PANEL_RAISED, TEXT),
        (&mut widgets.hovered, HOVER, TEXT),
        (&mut widgets.active, HOVER, TEXT),
        // Windows use this one for their title, which should look like the rest of them.
        (&mut widgets.open, PANEL, TEXT),
    ] {
        state.corner_radius = CornerRadius::same(8);
        state.weak_bg_fill = fill;
        state.bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, BORDER);
        state.fg_stroke = Stroke::new(1.0, text);
        state.expansion = 0.0;
    }
    widgets.active.bg_stroke = Stroke::new(1.0, accent());
    visuals
}

/// The interface font of Windows, which also covers more languages. An app with an icon font adds
/// it to the result.
pub fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    if let Some(folder) = std::env::var_os("WINDIR")
        && let Ok(bytes) = std::fs::read(Path::new(&folder).join("Fonts").join("segoeui.ttf"))
    {
        // Its lines have more room above the letters than below, so text would sit too low.
        let tweak = FontTweak {
            y_offset_factor: -0.065,
            ..FontTweak::default()
        };
        let font = Arc::new(FontData::from_owned(bytes).tweak(tweak));
        fonts.font_data.insert("system".into(), font);
        if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
            family.insert(0, "system".into());
        }
    }
    fonts
}
