//! The window of a bathroom scale: the numbers turn behind a needle that stays put.

use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Sense, Shape, Stroke, vec2};
use eframe::epaint::TextShape;

const RUST: Color32 = Color32::from_rgb(0xc4, 0x47, 0x1c);
const CREAM: Color32 = Color32::from_rgb(0xff, 0xf4, 0xe6);
const IRON: Color32 = Color32::from_rgb(0x3a, 0x1a, 0x10);
pub const SIZE: egui::Vec2 = vec2(252.0, 104.0);

pub fn dial(ui: &mut egui::Ui, kg: f64) {
    let (plate, _) = ui.allocate_exact_size(SIZE, Sense::hover());
    // Turns to a new weight, like the real thing.
    let kg = ui.ctx().animate_value_with_time(egui::Id::unique("dial"), kg as f32, 0.5);
    let p = ui.painter().with_clip_rect(plate);
    p.rect_filled(plate, CornerRadius::same(18), RUST);

    const RADIUS: f32 = 210.0;
    const BAND: f32 = 58.0;
    const HALF: f32 = 0.50; // radians to each side of the needle
    const PER_KG: f32 = 0.20;
    let hub = egui::pos2(plate.center().x, plate.top() + 14.0 + RADIUS);
    let at = |angle: f32, r: f32| -> Pos2 { hub + vec2(angle.sin(), -angle.cos()) * r };
    let arc: Vec<Pos2> = (0..=48).map(|i| at(HALF * (i as f32 / 24.0 - 1.0), RADIUS - BAND / 2.0)).collect();
    p.add(Shape::line(arc, Stroke::new(BAND, CREAM)));

    let tenths = |x: f32| (x * 10.0).round() as i32;
    for t in tenths(kg - HALF / PER_KG)..=tenths(kg + HALF / PER_KG) {
        let angle = (t as f32 / 10.0 - kg) * PER_KG;
        if t < 0 || angle.abs() > HALF - 0.02 {
            continue;
        }
        let (len, width) = if t % 10 == 0 {
            (17.0, 2.0)
        } else if t % 5 == 0 {
            (12.0, 1.5)
        } else {
            (7.0, 1.0)
        };
        p.line_segment([at(angle, RADIUS - 5.0), at(angle, RADIUS - 5.0 - len)], Stroke::new(width, IRON));
        if t % 10 == 0 && angle.abs() < HALF - 0.05 {
            let text = p.layout_no_wrap((t / 10).to_string(), FontId::proportional(15.0), IRON);
            let label = TextShape::new(at(angle, RADIUS - 34.0) - text.size() / 2.0, text, IRON);
            p.add(label.with_angle_and_anchor(angle, Align2::CENTER_CENTER));
        }
    }
    let foot = egui::pos2(plate.center().x, plate.bottom() - 12.0);
    // In two parts, so it never covers the number.
    p.line_segment([at(0.0, RADIUS), at(0.0, RADIUS - 24.0)], Stroke::new(3.0, RUST));
    let tip = at(0.0, RADIUS - 45.0);
    p.add(Shape::convex_polygon(vec![tip, foot + vec2(5.0, 0.0), foot - vec2(5.0, 0.0)], RUST, Stroke::NONE));
    p.circle_filled(foot, 7.0, IRON);
}
