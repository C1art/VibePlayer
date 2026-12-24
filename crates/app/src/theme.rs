//! VibePlayer's own parts of the look; the shared rest is in `style`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use egui::Color32;
use style::ColorTheme;

const SKY: Color32 = Color32::from_rgb(77, 182, 255);
const GOLD: Color32 = Color32::from_rgb(255, 196, 61);

/// The theme in use, as its position in `ColorTheme::ALL`, for the colors and icon `style` doesn't
/// know.
static CURRENT: AtomicU8 = AtomicU8::new(0);

fn current() -> ColorTheme {
    let index = usize::from(CURRENT.load(Ordering::Relaxed));
    ColorTheme::ALL
        .get(index)
        .copied()
        .unwrap_or(ColorTheme::Teal)
}

/// Styles the interface in `theme`; call again to switch.
pub fn apply(ctx: &egui::Context, theme: ColorTheme) {
    let index = (0..)
        .zip(ColorTheme::ALL)
        .find_map(|(index, other)| (other == theme).then_some(index));
    CURRENT.store(index.unwrap_or(0), Ordering::Relaxed);
    style::apply(ctx, theme);
}

/// Marks the smart cut's re-encoded head; kept apart from the accent.
pub fn smart() -> Color32 {
    match current() {
        ColorTheme::Ocean => Color32::from_rgb(45, 212, 191),
        _ => SKY,
    }
}

/// Marks keyframes on the timeline; kept apart from the accent.
pub fn keyframe() -> Color32 {
    match current() {
        ColorTheme::Amber => Color32::from_rgb(196, 181, 253),
        _ => GOLD,
    }
}

pub fn name(theme: ColorTheme) -> &'static str {
    match theme {
        ColorTheme::Teal => "Teal",
        ColorTheme::Ocean => "Ocean",
        ColorTheme::Mint => "Mint",
        ColorTheme::Amber => "Amber",
        ColorTheme::Coral => "Coral",
        ColorTheme::Purple => "Purple",
        ColorTheme::Graphite => "Graphite",
    }
}

/// The app icon in `theme`'s colors, 64 × 64 RGBA.
fn icon_pixels(theme: ColorTheme) -> &'static [u8] {
    match theme {
        ColorTheme::Teal => include_bytes!("../resources/icons/teal-64.rgba"),
        ColorTheme::Ocean => include_bytes!("../resources/icons/ocean-64.rgba"),
        ColorTheme::Mint => include_bytes!("../resources/icons/mint-64.rgba"),
        ColorTheme::Amber => include_bytes!("../resources/icons/amber-64.rgba"),
        ColorTheme::Coral => include_bytes!("../resources/icons/coral-64.rgba"),
        ColorTheme::Purple => include_bytes!("../resources/icons/purple-64.rgba"),
        ColorTheme::Graphite => include_bytes!("../resources/icons/graphite-64.rgba"),
    }
}

/// The app icon in `theme`'s colors, as the window icon.
pub fn icon(theme: ColorTheme) -> Arc<egui::IconData> {
    Arc::new(egui::IconData {
        rgba: icon_pixels(theme).to_vec(),
        width: 64,
        height: 64,
    })
}

/// The app icon in the current theme, for drawing in the interface.
pub fn icon_texture(ctx: &egui::Context) -> egui::TextureHandle {
    let theme = current();
    let id = egui::Id::unique(("app icon", theme.id()));
    if let Some(texture) = ctx.data(|data| data.get_temp::<egui::TextureHandle>(id)) {
        return texture;
    }
    let image = egui::ColorImage::from_rgba_unmultiplied([64, 64], icon_pixels(theme));
    let texture = ctx.load_texture("app icon", image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
    texture
}

#[cfg(test)]
mod tests {
    use style::ColorTheme;

    #[test]
    fn the_exe_icons_are_in_theme_order() {
        let ids: Vec<&str> = ColorTheme::ALL.iter().map(|theme| theme.id()).collect();
        assert_eq!(ids.join(","), env!("VIBEPLAYER_ICON_ORDER"));
    }
}
