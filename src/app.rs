//! The window.

use crate::body::{self, Person};
use crate::db::{Db, Profile, Row};
use crate::dial::dial;
use crate::link::{Phase, Shared};
use crate::notify::{self, Notice};
use crate::trend::trend;
use chrono::{DateTime, Datelike, Local, Months, NaiveDate, TimeZone};
use eframe::egui::{self, Align2, Color32, CornerRadius, FontFamily, FontId, Margin, RichText, Sense, Stroke, vec2};
use egui_plot::{GridInput, GridMark, HoverPosition, Line, Plot, PlotPoints, Points};
use std::collections::HashSet;
use std::path::PathBuf;

const DAY: f64 = 86_400.0;

#[derive(Clone, Copy, PartialEq)]
enum View {
    Unassigned,
    Person(i64),
}

#[derive(Clone, Copy, PartialEq)]
enum Metric {
    Weight,
    Fat,
    Muscle,
    Water,
    Bone,
    Energy,
}

impl Metric {
    const ALL: [(Metric, &str); 6] = [
        (Metric::Weight, "Weight"),
        (Metric::Fat, "Body fat"),
        (Metric::Muscle, "Muscle mass"),
        (Metric::Water, "Water"),
        (Metric::Bone, "Bone"),
        (Metric::Energy, "Resting energy"),
    ];

    fn hint(self) -> &'static str {
        match self {
            Metric::Weight => "BMI is weight over height squared.",
            Metric::Fat => "Estimated from weight, resistance, height and sex.",
            Metric::Muscle => "Estimate of all that isn't fat or bone, so organs and water count too.",
            Metric::Water => "Estimated from weight, resistance, height and sex.",
            Metric::Bone => "Estimate: 5 % of all that isn't fat.",
            Metric::Energy => "Estimate of what the body burns in a day at rest.",
        }
    }

    /// Fat, muscle, water and bone come as a share of the weight, or in kg with `mass`.
    fn of(self, row: &Row, p: &Person, mass: bool) -> Option<f64> {
        let kg = row.reading.kg;
        let c = || body::composition(kg, row.reading.r1, local(row.unix).year(), p);
        let share = |pct: f64| if mass { kg * pct / 100.0 } else { pct };
        match self {
            Metric::Weight => Some(kg),
            Metric::Fat => c().map(|c| share(c.fat_pct)),
            Metric::Muscle => c().map(|c| share(c.muscle_pct)),
            Metric::Water => c().map(|c| share(c.water_pct)),
            Metric::Bone => c().map(|c| share(c.bone_pct)),
            Metric::Energy => c().map(|c| c.bmr_kcal),
        }
    }

    fn has_mass(self) -> bool {
        !matches!(self, Metric::Weight | Metric::Energy)
    }

    fn unit(self, mass: bool) -> &'static str {
        match self {
            Metric::Weight => "kg",
            Metric::Energy => "kcal",
            _ if mass => "kg",
            _ => "%",
        }
    }

    fn number(self, v: f64) -> String {
        let decimals = match self {
            Metric::Weight => 2,
            Metric::Energy => 0,
            _ => 1,
        };
        format!("{v:.decimals$}")
    }

    fn show(self, v: f64, mass: bool) -> String {
        format!("{} {}", self.number(v), self.unit(mass))
    }
}

struct ProfileForm {
    id: Option<i64>,
    name: String,
    // Empty until filled in: a wrong guess here would quietly skew every estimate.
    male: Option<bool>,
    birth_year: String,
    height_cm: String,
    /// Readings to hand over once the person exists.
    then_assign: Vec<i64>,
}

impl ProfileForm {
    fn person(&self) -> Option<Person> {
        let birth_year = self.birth_year.trim().parse().ok().filter(|y| (1900..=Local::now().year()).contains(y))?;
        let height_cm = self.height_cm.trim().replace(',', ".").parse().ok().filter(|h| (80.0..=230.0).contains(h))?;
        Some(Person { male: self.male?, birth_year, height_cm })
    }
}

enum Dialog {
    Profile(ProfileForm),
    Settings,
    DeleteReadings(Vec<i64>),
    DeleteProfile(i64, String),
}

struct Colors {
    ink: Color32,
    muted: Color32,
    line: Color32,
    surface: Color32,
    side: Color32,
    hover: Color32,
    picked: Color32,
    accent: Color32,
    good: Color32,
    warn: Color32,
}

fn colors(dark: bool) -> Colors {
    let c = |h: u32| Color32::from_rgb((h >> 16) as u8, (h >> 8) as u8, h as u8);
    if dark {
        Colors {
            ink: c(0xefefef),
            muted: c(0x9c9c9c),
            line: c(0x303030),
            surface: c(0x191919),
            side: c(0x212121),
            hover: c(0x2a2a2a),
            picked: c(0x40261b),
            accent: c(0xe8703f),
            good: c(0x0aac23),
            warn: c(0xfbb315),
        }
    } else {
        Colors {
            ink: c(0x191919),
            muted: c(0x666666),
            line: c(0xe4e4e4),
            surface: c(0xffffff),
            side: c(0xf5f5f5),
            hover: c(0xebebeb),
            picked: c(0xf9e2d8),
            accent: c(0xc4471c),
            good: c(0x0aac23),
            warn: c(0xfbb315),
        }
    }
}

fn local(unix: i64) -> DateTime<Local> {
    Local.timestamp_opt(unix, 0).single().unwrap_or_else(Local::now)
}

/// The year only when it isn't this one.
fn day(unix: i64) -> String {
    let t = local(unix);
    t.format(if t.year() == Local::now().year() { "%-d %b" } else { "%-d %b %Y" }).to_string()
}

fn when(unix: i64) -> String {
    let t = local(unix);
    let day = match (Local::now().date_naive() - t.date_naive()).num_days() {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ => day(unix),
    };
    format!("{day}, {}", t.format("%H:%M"))
}

fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// Segoe UI when Windows has it, so the app looks at home.
fn setup_style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut bold = fonts.families[&FontFamily::Proportional].clone();
    for (name, file) in [("regular", "segoeui.ttf"), ("semibold", "seguisb.ttf")] {
        if let Ok(data) = std::fs::read(format!("C:\\Windows\\Fonts\\{file}")) {
            fonts.font_data.insert(name.into(), egui::FontData::from_owned(data).into());
            if name == "regular" {
                fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, name.into());
            }
            bold.insert(0, name.into());
        }
    }
    fonts.families.insert(FontFamily::Name("bold".into()), bold);
    ctx.set_fonts(fonts);
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        ctx.style_mut_of(theme, |s| {
            let c = colors(theme == egui::Theme::Dark);
            s.visuals.panel_fill = c.surface;
            s.visuals.window_fill = c.surface;
            s.visuals.override_text_color = Some(c.ink);
            s.visuals.selection.bg_fill = c.picked;
            s.visuals.selection.stroke = Stroke::new(1.0, c.ink);
            for w in [&mut s.visuals.widgets.inactive, &mut s.visuals.widgets.hovered, &mut s.visuals.widgets.active] {
                w.corner_radius = CornerRadius::same(6);
            }
            s.spacing.button_padding = vec2(10.0, 5.0);
            s.spacing.item_spacing = vec2(8.0, 6.0);
            for (style, size) in
                [(egui::TextStyle::Body, 14.0), (egui::TextStyle::Button, 14.0), (egui::TextStyle::Small, 12.0)]
            {
                s.text_styles.insert(style, FontId::proportional(size));
            }
        });
    }
}

pub struct App {
    db: Db,
    shared: Shared,
    folder: PathBuf,
    profiles: Vec<Profile>,
    rows: Vec<Row>,
    version: u64,
    view: View,
    picked: HashSet<i64>,
    metric: Metric,
    /// Show fat, water and muscle in kg instead of %.
    mass: bool,
    range_days: Option<i64>,
    dialog: Option<Dialog>,
    problem: Option<String>,
    /// Go to the tray as soon as there is one.
    hide: bool,
    #[cfg(windows)]
    tray: Option<crate::tray::Tray>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, db: Db, shared: Shared, folder: PathBuf, hidden: bool) -> Self {
        setup_style(&cc.egui_ctx);
        let mut app = Self {
            mass: db.setting("mass", false),
            db,
            shared,
            folder,
            profiles: Vec::new(),
            rows: Vec::new(),
            version: 0,
            view: View::Unassigned,
            picked: HashSet::new(),
            metric: Metric::Weight,
            range_days: Some(90),
            dialog: None,
            problem: None,
            hide: hidden,
            #[cfg(windows)]
            tray: crate::tray::Tray::new(&cc.egui_ctx),
        };
        app.reload();
        if let Some(p) = app.profiles.first() {
            app.view = View::Person(p.id);
        }
        #[cfg(feature = "screenshot")]
        match std::env::var("SCALE_SHOT").as_deref() {
            Ok("inbox") => {
                app.view = View::Unassigned;
                app.picked = app.rows.iter().filter(|r| r.profile.is_none()).map(|r| r.id).skip(1).collect();
            }
            Ok("dialog") => app.new_person(Vec::new()),
            Ok("settings") => app.dialog = Some(Dialog::Settings),
            Ok("live") => app.shared.update(|s| (s.phase, s.live_kg) = (Phase::Connected, Some(79.6))),
            Ok("empty") => (app.profiles, app.rows, app.view) = (Vec::new(), Vec::new(), View::Unassigned),
            Ok("light") => cc.egui_ctx.set_theme(egui::Theme::Light),
            Ok("fat") => (app.metric, app.mass) = (Metric::Muscle, true),
            _ => {}
        }
        app
    }

    fn reload(&mut self) {
        match self.db.profiles().and_then(|p| Ok((p, self.db.rows()?))) {
            Ok((profiles, rows)) => (self.profiles, self.rows) = (profiles, rows),
            Err(e) => self.problem = Some(format!("Could not read the readings: {e}")),
        }
        let known: HashSet<i64> = self.rows.iter().map(|r| r.id).collect();
        self.picked.retain(|id| known.contains(id));
        if let View::Person(id) = self.view
            && !self.profiles.iter().any(|p| p.id == id)
        {
            self.view = View::Unassigned;
        }
    }

    fn done<T>(&mut self, result: rusqlite::Result<T>) -> Option<T> {
        let value = result.map_err(|e| self.problem = Some(format!("Could not save that: {e}"))).ok();
        self.reload();
        value
    }

    fn assign(&mut self, ids: &[i64], to: Option<i64>) {
        let r = self.db.assign(ids, to);
        self.done(r);
        self.picked.clear();
    }

    fn new_person(&mut self, then_assign: Vec<i64>) {
        self.dialog = Some(Dialog::Profile(ProfileForm {
            id: None,
            name: String::new(),
            male: None,
            birth_year: String::new(),
            height_cm: String::new(),
            then_assign,
        }));
    }

    fn go(&mut self, view: View) {
        if self.view != view {
            self.view = view;
            self.picked.clear();
        }
    }

    fn sidebar(&mut self, ui: &mut egui::Ui, c: &Colors) {
        ui.add_space(4.0);
        ui.label(RichText::new("People").font(bold(13.0)).color(c.muted));
        let mut go = None;
        for p in &self.profiles {
            let kg = p.latest_kg.map(|k| format!("{k:.2} kg")).unwrap_or_default();
            if nav(ui, c, self.view == View::Person(p.id), &p.name, &kg).clicked() {
                go = Some(View::Person(p.id));
            }
        }
        if nav(ui, c, false, "Add person…", "").clicked() {
            self.new_person(Vec::new());
        }
        ui.add_space(12.0);
        let waiting = self.rows.iter().filter(|r| r.profile.is_none()).count();
        if nav(
            ui,
            c,
            self.view == View::Unassigned,
            "Unassigned",
            &(if waiting > 0 { waiting.to_string() } else { String::new() }),
        )
        .clicked()
        {
            go = Some(View::Unassigned);
        }
        if let Some(v) = go {
            self.go(v);
        }

        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            if nav(ui, c, false, "Settings", "").clicked() {
                self.dialog = Some(Dialog::Settings);
            }
            ui.add_space(6.0);
            let s = self.shared.get();
            let (dot, text, hint) = match s.phase {
                Phase::Searching => (c.good, "Waiting for the scale", "Step on it and it will connect by itself."),
                Phase::Connecting => (c.warn, "Connecting…", "Stay on the scale."),
                Phase::Connected => (c.good, "Connected", ""),
                Phase::NoBluetooth => (c.warn, "Bluetooth is off", "Turn it on in Windows settings. Retrying."),
                Phase::Unsupported => (c.warn, "No Bluetooth here", "The scale only connects on Windows."),
                Phase::Demo => (c.warn, "Demo", "Made-up readings, nothing is saved."),
            };
            ui.add(egui::Label::new(RichText::new(hint).small().color(c.muted)).wrap());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(10.0, 16.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 4.0, dot);
                ui.label(text);
            });
        });
    }

    fn main(&mut self, ui: &mut egui::Ui, c: &Colors) {
        let status = self.shared.get();
        let live = status.live_kg.filter(|_| status.phase == Phase::Connected);
        if let Some(kg) = live {
            ui.horizontal(|ui| {
                dial(ui, kg);
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.add_space(8.0);
                    ui.label(RichText::new(format!("{kg:.2} kg")).font(bold(52.0)));
                    ui.label(RichText::new("On the scale now. Stay still until it settles.").color(c.muted));
                });
            });
            ui.add_space(12.0);
        }
        let now = Local::now().timestamp();
        if let Some((text, at)) = &status.news
            && now - at < 10
        {
            strip(ui, c.side, |ui| {
                ui.label(text);
            });
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        }
        if let Some(p) = self.problem.clone() {
            strip(ui, c.side, |ui| {
                ui.label(RichText::new(format!("⚠ {p}")));
                if ui.button("Dismiss").clicked() {
                    self.problem = None;
                }
            });
        }

        let person = match self.view {
            View::Person(id) => self.profiles.iter().find(|p| p.id == id).cloned(),
            View::Unassigned => None,
        };
        let shown: Vec<Row> =
            self.rows.iter().filter(|r| r.profile == person.as_ref().map(|p| p.id)).copied().collect();
        match &person {
            Some(p) => self.summary(ui, c, p, &shown, live.is_none()),
            None if self.profiles.is_empty() && shown.is_empty() => {
                ui.add_space(24.0);
                ui.label(RichText::new("Add yourself, then step on the scale").font(bold(24.0)));
                ui.label(
                    RichText::new(
                        "Your weigh-ins show up here by themselves. Go barefoot to get body fat and muscle too.",
                    )
                    .color(c.muted),
                );
                ui.add_space(8.0);
                if primary(ui, true, "Add person").clicked() {
                    self.new_person(Vec::new());
                }
                return;
            }
            None => {
                ui.label(RichText::new("Unassigned").font(bold(20.0)));
                ui.label(
                    RichText::new(
                        "Weigh-ins that could be anyone's. Tick the ones that belong together, then pick the person.",
                    )
                    .color(c.muted),
                );
                ui.add_space(8.0);
            }
        }
        if shown.is_empty() {
            ui.add_space(24.0);
            let hint = match &person {
                None => "Nothing waiting.",
                Some(_) => "No weigh-ins yet. Step on the scale, or give this person some from Unassigned.",
            };
            ui.label(RichText::new(hint).color(c.muted));
            return;
        }
        self.actions(ui, c, &shown);
        self.table(ui, c, person.as_ref(), &shown);
    }

    fn summary(&mut self, ui: &mut egui::Ui, c: &Colors, p: &Profile, shown: &[Row], resting: bool) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(&p.name).font(bold(20.0)));
            if ui.add(egui::Button::new(RichText::new("Edit").color(c.muted)).frame(false)).clicked() {
                self.dialog = Some(Dialog::Profile(ProfileForm {
                    id: Some(p.id),
                    name: p.name.clone(),
                    male: Some(p.person.male),
                    birth_year: p.person.birth_year.to_string(),
                    height_cm: p.person.height_cm.to_string(),
                    then_assign: Vec::new(),
                }));
            }
            // In sight, because every estimate depends on these being right.
            let sex = if p.person.male { "Male" } else { "Female" };
            let text = format!("{sex}, born {}, {} cm", p.person.birth_year, p.person.height_cm);
            ui.label(RichText::new(text).color(c.muted));
        });
        let Some(last) = shown.first() else { return };
        // While someone is weighing, the dial and the big number are theirs.
        if resting {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_min_height(crate::dial::SIZE.y);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{:.2}", last.reading.kg)).font(bold(52.0)));
                        ui.label(RichText::new("kg").size(20.0).color(c.muted));
                    });
                    let mut text = when(last.unix);
                    if let Some(prev) = shown.get(1) {
                        let d = last.reading.kg - prev.reading.kg;
                        let date = day(prev.unix);
                        text += &if d.abs() < 0.005 {
                            format!(". Same as on {date}")
                        } else {
                            format!(". {:.2} kg {} than on {date}", d.abs(), if d < 0.0 { "less" } else { "more" })
                        };
                    }
                    ui.label(RichText::new(text).color(c.muted));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| dial(ui, last.reading.kg));
            });
        }
        // The latest reading may be weight only, so show the last one that has the rest.
        let full = shown.iter().find(|r| Metric::Fat.of(r, &p.person, false).is_some());
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let width = ui.available_width() / Metric::ALL.len() as f32;
            for (m, name) in Metric::ALL {
                let row = if m == Metric::Weight { Some(last) } else { full };
                let value = row.and_then(|r| m.of(r, &p.person, false));
                let below = match (m, row) {
                    (Metric::Weight, _) => {
                        format!("BMI {:.1}", body::bmi(last.reading.kg, &p.person))
                    }
                    (_, Some(r)) if m.has_mass() => {
                        m.of(r, &p.person, true).map(|v| m.show(v, true)).unwrap_or_default()
                    }
                    _ => String::new(),
                };
                let value = value.map_or("–".into(), |v| m.show(v, false));
                if tab(ui, c, width, self.metric == m, [name, &value, &below]).on_hover_text(m.hint()).clicked() {
                    self.metric = m;
                }
            }
        });
        match full {
            Some(r) if r.unix != last.unix => {
                let text = format!("All but the weight are from {}. Step on barefoot to update them.", when(r.unix));
                ui.label(RichText::new(text).small().color(c.muted));
            }
            None => {
                ui.label(RichText::new("Step on barefoot to get the rest.").small().color(c.muted));
            }
            _ => {}
        }
        ui.add_space(6.0);
        self.chart(ui, c, p, shown);
        ui.add_space(8.0);
    }

    fn chart(&mut self, ui: &mut egui::Ui, c: &Colors, p: &Profile, shown: &[Row]) {
        let now = Local::now().timestamp();
        let from = self.range_days.map_or(i64::MIN, |d| now - d * DAY as i64);
        let (metric, mass) = (self.metric, self.mass && self.metric.has_mass());
        let pts: Vec<[f64; 2]> = shown
            .iter()
            .rev()
            .filter(|r| r.unix >= from)
            .filter_map(|r| metric.of(r, &p.person, mass).map(|v| [r.unix as f64, v]))
            .collect();
        let line = trend(&pts);
        ui.horizontal(|ui| {
            if let [first, .., last] = line.as_slice() {
                let (a, b) = (metric.number(first[1]), metric.show(last[1], mass));
                let since = day(first[0] as i64);
                let text = if a == metric.number(last[1]) {
                    format!("Steady at {b} since {since}")
                } else {
                    format!("Trend: {a} to {b} since {since}")
                };
                ui.label(text).on_hover_text("Dots are single weigh-ins. The line evens out daily ups and downs.");
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let ranges = [(Some(30), "Month"), (Some(90), "3 months"), (Some(365), "Year"), (None, "All")];
                segments(ui, c, &mut self.range_days, &ranges);
                ui.add_space(8.0);
                let mut unit = self.mass;
                segments(ui, c, &mut unit, &[(false, "%"), (true, "kg")]);
                if unit != self.mass {
                    self.mass = unit;
                    let r = self.db.set_setting("mass", unit);
                    self.done(r);
                }
            });
        });
        if pts.is_empty() {
            ui.allocate_ui(vec2(ui.available_width(), 190.0), |ui| {
                ui.set_min_height(190.0);
                ui.centered_and_justified(|ui| {
                    ui.label(RichText::new("Nothing to show for this period").color(c.muted))
                });
            });
            return;
        }
        let (lo, hi) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), q| (a.min(q[1]), b.max(q[1])));
        // Never zoom in so far that a normal daily wobble looks dramatic.
        let least = if metric == Metric::Energy { 100.0 } else { 3.0 };
        let pad = ((least - (hi - lo)) / 2.0).max((hi - lo) * 0.1);
        let left = if from == i64::MIN { pts[0][0] } else { from as f64 };
        let gap = ((now as f64 - left) * 0.02).max(DAY / 4.0);
        let few = pts.len() <= 120;
        Plot::new(("chart", metric as u8, mass, self.range_days, p.id))
            .height(190.0)
            .show_background(false)
            .allow_drag(false)
            .allow_zoom(false)
            .allow_scroll(false)
            .allow_boxed_zoom(false)
            .allow_axis_zoom_drag(false)
            .allow_double_click_reset(false)
            .show_grid([false, true])
            .grid_color(c.line)
            .grid_fade(0.0)
            .grid_spacing(40.0..=60.0)
            .cursor_color(c.muted)
            .x_grid_spacer(date_marks)
            .x_axis_formatter(|m, _| {
                let f = if m.step_size >= 28.0 * DAY { "%b %Y" } else { "%-d %b" };
                local(m.value as i64).format(f).to_string()
            })
            .y_axis_formatter(|m, _| format!("{:.*}", if m.step_size < 0.99 { 1 } else { 0 }, m.value))
            .label_formatter(move |h| match h {
                HoverPosition::NearDataPoint { position, .. } => {
                    Some(format!("{}\n{}", metric.show(position.y, mass), when(position.x as i64)))
                }
                HoverPosition::Elsewhere { .. } => None,
            })
            .show(ui, |plot| {
                plot.set_plot_bounds_x(left - gap..=now as f64 + gap);
                plot.set_plot_bounds_y(lo - pad..=hi + pad);
                plot.points(
                    Points::new("dots", PlotPoints::from(pts)).color(c.muted.gamma_multiply(0.7)).radius(if few {
                        3.0
                    } else {
                        2.0
                    }),
                );
                plot.line(Line::new("trend", PlotPoints::from(line)).color(c.accent).width(3.0).allow_hover(false));
            });
    }

    fn actions(&mut self, ui: &mut egui::Ui, c: &Colors, shown: &[Row]) {
        ui.horizontal(|ui| {
            ui.set_min_height(30.0);
            let mut all = !shown.is_empty() && shown.iter().all(|r| self.picked.contains(&r.id));
            if ui.checkbox(&mut all, "").on_hover_text("Select all").changed() {
                self.picked = if all { shown.iter().map(|r| r.id).collect() } else { HashSet::new() };
            }
            let mut ids: Vec<i64> = self.picked.iter().copied().collect();
            ids.sort_unstable();
            if ids.is_empty() {
                ui.label(
                    RichText::new(if shown.len() == 1 {
                        "1 weigh-in".into()
                    } else {
                        format!("{} weigh-ins", shown.len())
                    })
                    .color(c.muted),
                );
            } else {
                ui.label(format!("{} selected", ids.len()));
                // With a few people, one click each. The menu is for moving and for crowds.
                let direct = self.view == View::Unassigned && self.profiles.len() <= 4;
                if direct {
                    ui.label(RichText::new("Whose?").color(c.muted));
                    for p in self.profiles.clone() {
                        if ui.button(&p.name).clicked() {
                            self.assign(&ids, Some(p.id));
                        }
                    }
                    if ui.button("New person…").clicked() {
                        self.new_person(ids.clone());
                    }
                    ui.add_space(12.0);
                }
                let menu = |ui: &mut egui::Ui| {
                    for p in self.profiles.clone() {
                        if self.view != View::Person(p.id) && ui.button(&p.name).clicked() {
                            self.assign(&ids, Some(p.id));
                            ui.close();
                        }
                    }
                    if self.view != View::Unassigned && ui.button("Nobody (unassigned)").clicked() {
                        self.assign(&ids, None);
                        ui.close();
                    }
                    if ui.button("New person…").clicked() {
                        self.new_person(ids.clone());
                        ui.close();
                    }
                };
                if !direct {
                    ui.menu_button("Move to…", menu);
                }
                if ui.button("Delete").clicked() {
                    self.dialog = Some(Dialog::DeleteReadings(ids));
                }
            }
        });
    }

    fn table(&mut self, ui: &mut egui::Ui, c: &Colors, person: Option<&Profile>, shown: &[Row]) {
        // Left edge of each column, as a fraction of the width.
        const COLS: [f32; 6] = [0.05, 0.28, 0.42, 0.55, 0.71, 0.84];
        let heads = if person.is_some() {
            ["When", "Weight", "Body fat", "Muscle mass", "Water", ""]
        } else {
            ["When", "Weight", "Resistance", "", "", ""]
        };
        let row = |ui: &mut egui::Ui, sense| ui.allocate_exact_size(vec2(ui.available_width(), 28.0), sense);
        let cell = |ui: &egui::Ui, r: egui::Rect, i: usize, text: &str, color| {
            let at = egui::pos2(r.left() + r.width() * COLS[i], r.center().y);
            ui.painter().text(at, Align2::LEFT_CENTER, text, FontId::proportional(14.0), color);
        };
        let (r, _) = row(ui, Sense::hover());
        for (i, h) in heads.iter().enumerate() {
            cell(ui, r, i, h, c.muted);
        }
        ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0, c.line));
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, 28.0, shown.len(), |ui, visible| {
            for x in &shown[visible] {
                let (r, resp) = row(ui, Sense::click());
                let on = self.picked.contains(&x.id);
                if on || resp.hovered() {
                    ui.painter().rect_filled(r, 4.0, if on { c.picked } else { c.hover });
                }
                let mut ticked = on;
                let tick = egui::Rect::from_center_size(egui::pos2(r.left() + 12.0, r.center().y), vec2(20.0, 20.0));
                // In a child, so it doesn't move where the next row starts.
                let boxed =
                    ui.new_child(egui::UiBuilder::new().max_rect(tick)).add(egui::Checkbox::without_text(&mut ticked));
                let label = format!("{:.2} kg, {}", x.reading.kg, when(x.unix));
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, &label));
                if resp.clicked() || boxed.clicked() {
                    if on {
                        self.picked.remove(&x.id)
                    } else {
                        self.picked.insert(x.id)
                    };
                }
                cell(ui, r, 0, &when(x.unix), c.ink);
                cell(ui, r, 1, &format!("{:.2} kg", x.reading.kg), c.ink);
                if let Some(p) = person {
                    for (i, m) in [Metric::Fat, Metric::Muscle, Metric::Water].into_iter().enumerate() {
                        match m.of(x, &p.person, self.mass) {
                            Some(v) => cell(ui, r, i + 2, &m.show(v, self.mass), c.ink),
                            None => cell(ui, r, i + 2, "–", c.muted),
                        }
                    }
                } else {
                    let ohm = x.reading.r1.map_or("–".into(), |o| format!("{o} Ω"));
                    cell(ui, r, 2, &ohm, c.ink);
                }
                if x.stored {
                    cell(ui, r, 5, "from memory", c.muted);
                    resp.on_hover_text("Taken while the app wasn't connected, collected from the scale later.");
                }
            }
        });
    }

    /// True when it should close.
    fn settings(&mut self, ui: &mut egui::Ui, c: &Colors) -> bool {
        for (key, label, hint) in [
            ("notify", "Show notifications", "The weight and whose it is, when a weigh-in is saved."),
            ("sound", "Play a sound", "A chime when a weigh-in is saved, so you know you can step off."),
            ("tray", "Close to tray", "Closing the window keeps the app listening, next to the clock."),
            ("auto_assign", "Assign automatically", "When the weight is within 3 kg of exactly one person's last one."),
        ] {
            let mut on = self.db.setting(key, true);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                if ui.checkbox(&mut on, label).changed() {
                    let r = self.db.set_setting(key, on);
                    self.done(r);
                    // Turning one on gives a sample of it.
                    let text = (key == "notify")
                        .then(|| ("72.40 kg".into(), "This is what a saved weigh-in looks like.".into()));
                    if on
                        && matches!(key, "sound" | "notify")
                        && let Err(e) = notify::show(&Notice { text, sound: key == "sound" })
                    {
                        self.problem = Some(e);
                    }
                }
                ui.horizontal(|ui| {
                    ui.add_space(18.0);
                    ui.add(egui::Label::new(RichText::new(hint).small().color(c.muted)).wrap());
                });
            });
        }
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("Export CSV").on_hover_text("Every weigh-in of every person").clicked() {
                self.export();
            }
            if ui.button("Open data folder").clicked() {
                open_folder(&self.folder);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| primary(ui, true, "Done").clicked())
                .inner
        })
        .inner
    }

    fn dialogs(&mut self, ctx: &egui::Context, c: &Colors) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let mut keep = true;
        let modal = egui::Modal::new(egui::Id::unique("dialog"));
        let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(Margin::same(18));
        let modal = modal.frame(frame).show(ctx, |ui| {
            ui.set_width(360.0);
            ui.spacing_mut().item_spacing.y = 10.0;
            match &mut dialog {
                Dialog::Profile(f) => {
                    ui.label(RichText::new(if f.id.is_some() { "Edit person" } else { "Add person" }).font(bold(18.0)));
                    egui::Grid::new("form").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                        ui.label("Name");
                        let name = ui.add(egui::TextEdit::singleline(&mut f.name).desired_width(200.0));
                        if f.name.is_empty() && ui.memory(|m| m.focused().is_none()) {
                            name.request_focus();
                        }
                        ui.end_row();
                        ui.label("Sex");
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut f.male, Some(true), "Male");
                            ui.radio_value(&mut f.male, Some(false), "Female");
                        });
                        ui.end_row();
                        ui.label("Birth year");
                        ui.add(egui::TextEdit::singleline(&mut f.birth_year).desired_width(70.0));
                        ui.end_row();
                        ui.label("Height in cm");
                        ui.add(egui::TextEdit::singleline(&mut f.height_cm).desired_width(70.0));
                        ui.end_row();
                    });
                    let bad =
                        !f.birth_year.is_empty() && !f.height_cm.is_empty() && f.male.is_some() && f.person().is_none();
                    if bad {
                        ui.label(
                            RichText::new("Check the birth year (like 1990) and the height in cm (like 172).")
                                .color(c.accent),
                        );
                    }
                    ui.label(
                        RichText::new("Used only for the estimates, and kept on this PC. They are meant for adults.")
                            .small()
                            .weak(),
                    );
                    ui.horizontal(|ui| {
                        let person = f.person().filter(|_| !f.name.trim().is_empty());
                        let save = primary(ui, person.is_some(), "Save");
                        let save =
                            save.on_disabled_hover_text("Fill in all four first. Height is in cm, from 80 to 230.");
                        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if let Some(person) = person.filter(|_| save.clicked() || enter) {
                            let saved = self.db.save_profile(f.id, f.name.trim(), &person);
                            if let Some(id) = self.done(saved) {
                                if !f.then_assign.is_empty() {
                                    self.assign(&f.then_assign, Some(id));
                                }
                                self.go(View::Person(id));
                                keep = false;
                            }
                        }
                        keep &= !ui.button("Cancel").clicked();
                    });
                    if let Some(id) = f.id
                        && ui.add(egui::Button::new(RichText::new("Remove this person…").weak()).frame(false)).clicked()
                    {
                        self.dialog = Some(Dialog::DeleteProfile(id, f.name.clone()));
                        keep = false;
                    }
                }
                Dialog::Settings => {
                    ui.label(RichText::new("Settings").font(bold(18.0)));
                    keep &= !self.settings(ui, c);
                }
                Dialog::DeleteReadings(ids) => {
                    let what = if ids.len() == 1 { "this weigh-in".into() } else { format!("{} weigh-ins", ids.len()) };
                    ui.label(RichText::new(format!("Delete {what}?")).font(bold(18.0)));
                    ui.label("This can't be undone.");
                    ui.horizontal(|ui| {
                        if ui.button("Delete").clicked() {
                            let r = self.db.delete_readings(ids);
                            self.done(r);
                            keep = false;
                        }
                        keep &= !ui.button("Cancel").clicked();
                    });
                }
                Dialog::DeleteProfile(id, name) => {
                    ui.label(RichText::new(format!("Remove {name}?")).font(bold(18.0)));
                    ui.label("Their weigh-ins are kept and go back to Unassigned.");
                    ui.horizontal(|ui| {
                        if ui.button("Remove").clicked() {
                            let r = self.db.delete_profile(*id);
                            self.done(r);
                            keep = false;
                        }
                        keep &= !ui.button("Cancel").clicked();
                    });
                }
            }
        });
        if keep && !modal.should_close() {
            self.dialog = Some(dialog);
        }
    }

    fn export(&mut self) {
        #[cfg(windows)]
        let path = rfd::FileDialog::new().set_file_name("weight.csv").add_filter("CSV", &["csv"]).save_file();
        #[cfg(not(windows))]
        let path = Some(self.folder.join("weight.csv"));
        if let Some(path) = path
            && let Err(e) = std::fs::write(&path, csv(&self.profiles, &self.rows))
        {
            self.problem = Some(format!("Could not write {}: {e}", path.display()));
        }
    }
}

impl eframe::App for App {
    /// Also runs while the window is hidden in the tray.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let version = self.shared.get().version;
        if version != self.version {
            self.version = version;
            self.reload();
        }
        #[cfg(windows)]
        if let Some(tray) = &self.tray {
            if std::mem::take(&mut self.hide) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
            tray.run(ctx, self.db.setting("tray", true));
        }
        #[cfg(not(windows))]
        let _ = ctx;
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let c = colors(ui.visuals().dark_mode);
        let side = egui::Frame::new().fill(c.side).inner_margin(Margin::same(12));
        egui::Panel::left("people")
            .exact_size(220.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(side)
            .show(ui, |ui| self.sidebar(ui, &c));
        let main = egui::Frame::new().fill(c.surface).inner_margin(Margin::symmetric(24, 16));
        egui::CentralPanel::default().frame(main).show(ui, |ui| self.main(ui, &c));
        self.dialogs(&ui.ctx().clone(), &c);
    }
}

fn strip(ui: &mut egui::Ui, fill: Color32, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().fill(fill).corner_radius(8).inner_margin(Margin::symmetric(14, 8)).show(ui, |ui| {
        ui.horizontal(|ui| {
            add(ui);
            ui.add_space(ui.available_width());
        });
    });
    ui.add_space(6.0);
}

fn primary(ui: &mut egui::Ui, on: bool, text: &str) -> egui::Response {
    let button = egui::Button::new(RichText::new(text).color(Color32::WHITE)).fill(Color32::from_rgb(0xc4, 0x47, 0x1c));
    ui.add_enabled(on, button)
}

/// A few choices in one tray, so it is clear which belong together. Reads left to right in any layout.
fn segments<T: PartialEq + Copy>(ui: &mut egui::Ui, c: &Colors, value: &mut T, choices: &[(T, &str)]) {
    let font = FontId::proportional(13.0);
    let texts: Vec<_> =
        choices.iter().map(|(_, t)| ui.painter().layout_no_wrap(t.to_string(), font.clone(), c.ink)).collect();
    let width: f32 = texts.iter().map(|t| t.size().x + 20.0).sum();
    let (tray, _) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
    ui.painter().rect_filled(tray, 6.0, c.side);
    let mut x = tray.left();
    for ((v, name), text) in choices.iter().zip(texts) {
        let r = egui::Rect::from_min_size(egui::pos2(x, tray.top()), vec2(text.size().x + 20.0, tray.height()));
        x = r.right();
        let resp = ui.interact(r, ui.scope_id().with(("segment", name)), Sense::click());
        let on = *value == *v;
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, *name));
        if on || resp.hovered() || resp.has_focus() {
            ui.painter().rect_filled(r, 6.0, if on { c.picked } else { c.hover });
        }
        ui.painter().galley(r.center() - text.size() / 2.0, text, c.ink);
        if resp.clicked() {
            *value = *v;
        }
    }
}

/// A figure that also picks what the chart shows.
fn tab(ui: &mut egui::Ui, c: &Colors, width: f32, on: bool, [name, value, below]: [&str; 3]) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(width, 66.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, format!("{name}, {value}")));
    let p = ui.painter();
    if resp.hovered() || resp.has_focus() {
        p.rect_filled(r, 6.0, c.hover);
    }
    let x = r.left() + 8.0;
    p.text(
        egui::pos2(x, r.top() + 14.0),
        Align2::LEFT_CENTER,
        name,
        FontId::proportional(12.0),
        if on { c.ink } else { c.muted },
    );
    p.text(egui::pos2(x, r.top() + 33.0), Align2::LEFT_CENTER, value, bold(17.0), c.ink);
    p.text(egui::pos2(x, r.top() + 51.0), Align2::LEFT_CENTER, below, FontId::proportional(12.0), c.muted);
    p.hline(r.x_range(), r.bottom(), Stroke::new(1.0, c.line));
    if on {
        p.hline(r.x_range(), r.bottom(), Stroke::new(3.0, c.accent));
    }
    resp
}

fn nav(ui: &mut egui::Ui, c: &Colors, on: bool, left: &str, right: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, left));
    if on || resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, 6.0, if on { c.picked } else { c.hover });
    }
    let y = r.center().y;
    let value = ui.painter().text(
        egui::pos2(r.right() - 10.0, y),
        Align2::RIGHT_CENTER,
        right,
        FontId::proportional(13.0),
        c.muted,
    );
    let clip = egui::Rect::from_min_max(r.min, egui::pos2(value.left() - 8.0, r.max.y));
    ui.painter().with_clip_rect(clip).text(
        egui::pos2(r.left() + 10.0, y),
        Align2::LEFT_CENTER,
        left,
        FontId::proportional(14.0),
        c.ink,
    );
    resp
}

/// At most about eight marks, on local midnights or the first of a month.
fn date_marks(g: GridInput) -> Vec<GridMark> {
    let (a, b) = g.bounds;
    let days = (b - a) / DAY;
    let midnight = |d: NaiveDate| {
        let t = d.and_hms_opt(0, 0, 0)?;
        Some(Local.from_local_datetime(&t).earliest()?.timestamp() as f64)
    };
    let start = local(a as i64).date_naive();
    let mut marks = Vec::new();
    let mut push = |d: NaiveDate, step: f64| {
        let v = midnight(d).unwrap_or(f64::MAX);
        if v >= a && v <= b {
            marks.push(GridMark { value: v, step_size: step * DAY });
        }
        v <= b
    };
    if let Some(step) = [1, 2, 7, 14].into_iter().find(|s| days / *s as f64 <= 8.0) {
        let mut d = start;
        while push(d, step as f64) {
            d = d + chrono::Days::new(step);
        }
    } else {
        let step = [1, 2, 3, 6, 12, 24, 60].into_iter().find(|s| days / (*s as f64 * 30.4) <= 8.0).unwrap_or(120);
        let mut d = NaiveDate::from_ymd_opt(start.year(), 1, 1).unwrap_or(start);
        while push(d, step as f64 * 30.0) {
            d = d + Months::new(step);
        }
    }
    marks
}

fn csv(profiles: &[Profile], rows: &[Row]) -> String {
    let opt = |v: Option<f64>| v.map(|v| format!("{v:.1}")).unwrap_or_default();
    let mut out = String::from(
        "person,time,weight_kg,bmi,body_fat_pct,water_pct,muscle_mass_pct,body_fat_kg,water_kg,muscle_mass_kg,bone_kg,skeletal_muscle_kg,resistance_1_ohm,resistance_2_ohm\r\n",
    );
    for r in rows.iter().rev() {
        let p = profiles.iter().find(|p| Some(p.id) == r.profile);
        let e = p.and_then(|p| body::composition(r.reading.kg, r.reading.r1, local(r.unix).year(), &p.person));
        let ohm = |o: Option<u16>| o.map(|o| o.to_string()).unwrap_or_default();
        let name = p.map(|p| p.name.as_str()).unwrap_or_default();
        let kg = |pct: f64| r.reading.kg * pct / 100.0;
        out += &format!(
            "\"{}\",{},{:.2},{},{},{},{},{},{},{},{},{},{},{}\r\n",
            name.replace('"', "\"\""),
            local(r.unix).format("%Y-%m-%d %H:%M:%S"),
            r.reading.kg,
            opt(p.map(|p| body::bmi(r.reading.kg, &p.person))),
            opt(e.map(|e| e.fat_pct)),
            opt(e.map(|e| e.water_pct)),
            opt(e.map(|e| e.muscle_pct)),
            opt(e.map(|e| kg(e.fat_pct))),
            opt(e.map(|e| kg(e.water_pct))),
            opt(e.map(|e| kg(e.muscle_pct))),
            opt(e.map(|e| kg(e.bone_pct))),
            opt(e.map(|e| kg(e.skeletal_pct))),
            ohm(r.reading.r1),
            ohm(r.reading.r2),
        );
    }
    out
}

fn open_folder(path: &std::path::Path) {
    let program = if cfg!(windows) { "explorer" } else { "xdg-open" };
    let _ = std::process::Command::new(program).arg(path).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Reading;

    /// The whole flow through real clicks: pick several in the inbox, hand them to someone.
    #[test]
    fn assigns_several_readings_at_once() {
        use egui_kittest::kittest::Queryable;
        let folder = std::env::temp_dir().join(format!("scale-app-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("t.db");
        let _ = std::fs::remove_file(&path);
        let mut db = Db::open(&path).unwrap();
        let person = Person { male: true, birth_year: 1990, height_cm: 178.0 };
        let ana = db.save_profile(None, "Ana", &person).unwrap();
        for (i, kg) in [60.0, 61.0, 75.0].into_iter().enumerate() {
            db.save_reading(1_798_000_000 + i as i64 * 86_400, Reading { kg, r1: Some(500), r2: None }, i == 0)
                .unwrap();
        }
        let mut h = egui_kittest::Harness::builder().with_size(vec2(980.0, 760.0)).build_eframe(|cc| {
            let shared = Shared::new(cc.egui_ctx.clone(), Phase::Searching);
            App::new(cc, Db::open(&path).unwrap(), shared, folder.clone(), false)
        });
        h.get_by_label("Unassigned").click();
        h.run_steps(3);
        h.get_by_label_contains("60.00 kg,").click();
        h.run_steps(3);
        h.get_by_label_contains("61.00 kg,").click();
        h.run_steps(3);
        h.get_by_label("2 selected");
        h.get_all_by_label("Ana").last().unwrap().click();
        h.run_steps(3);
        let owned: Vec<f64> =
            db.rows().unwrap().iter().filter(|r| r.profile == Some(ana)).map(|r| r.reading.kg).collect();
        assert_eq!(owned, [61.0, 60.0]);
        db.assign(&[], None).unwrap();
        // Windows doesn't delete open files.
        drop((h, db));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_person_needs_real_details() {
        let form = |male, year: &str, height: &str| {
            let (birth_year, height_cm) = (year.into(), height.into());
            ProfileForm { id: None, name: "A".into(), male, birth_year, height_cm, then_assign: vec![] }.person()
        };
        assert_eq!(form(None, "1990", "178"), None);
        assert_eq!(form(Some(true), "", "178"), None);
        assert_eq!(form(Some(true), "1990", "1.78"), None, "metres");
        let p = Person { male: false, birth_year: 1990, height_cm: 164.5 };
        assert_eq!(form(Some(false), " 1990", "164,5"), Some(p));
    }

    #[test]
    fn date_marks_stay_readable_at_every_range() {
        let now = 1_798_675_200.0; // 31 Dec 2026
        for days in [0.5, 1.0, 5.0, 30.0, 90.0, 365.0, 2000.0, 9000.0] {
            let m = date_marks(GridInput { bounds: (now - days * DAY, now), base_step_size: 1.0 });
            assert!(m.len() <= 10, "{days} days gave {} marks", m.len());
            assert!(days < 1.0 || !m.is_empty(), "{days} days gave none");
        }
    }

    #[test]
    fn csv_has_a_line_per_reading_and_quotes_names() {
        let person = Person { male: true, birth_year: 1990, height_cm: 178.0 };
        let p = Profile { id: 1, name: "A \"B\", C".into(), person, latest_kg: None };
        let row = |profile, r1| Row {
            id: 1,
            unix: 1_798_675_200,
            reading: Reading { kg: 72.40, r1, r2: None },
            stored: false,
            profile,
        };
        let out = csv(&[p], &[row(Some(1), Some(540)), row(None, None)]);
        let lines: Vec<_> = out.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[1].starts_with("\"\",") && lines[1].ends_with(",72.40,,,,,,,,,,,"), "{}", lines[1]);
        assert!(
            lines[2].starts_with("\"A \"\"B\"\", C\",")
                && lines[2].ends_with(",72.40,22.9,21.2,56.1,74.9,15.3,40.6,54.2,2.9,29.9,540,"),
            "{}",
            lines[2]
        );
    }
}
