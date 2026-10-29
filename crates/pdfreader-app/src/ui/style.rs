//! Global visual style.

pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    super::icons::add_to_fonts(&mut fonts);
    ctx.set_fonts(fonts);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(6.0, 5.0);
        style.spacing.button_padding = egui::vec2(7.0, 3.0);
        style.spacing.interact_size.y = 24.0;
        style.visuals.window_corner_radius = egui::CornerRadius::same(8);
        style.visuals.menu_corner_radius = egui::CornerRadius::same(6);
    });
}

/// Accent used for selection, current search hit and focus outlines.
pub const ACCENT: egui::Color32 = egui::Color32::from_rgb(37, 99, 235);
pub const HIT: egui::Color32 = egui::Color32::from_rgba_premultiplied(120, 100, 0, 90);
pub const HIT_CURRENT: egui::Color32 = egui::Color32::from_rgba_premultiplied(160, 70, 0, 130);
pub const SELECTION: egui::Color32 = egui::Color32::from_rgba_premultiplied(20, 60, 140, 90);
