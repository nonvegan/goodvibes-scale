//! Closing the window hides it here, so weigh-ins are still caught.

use eframe::egui::{self, ViewportCommand};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

static OPEN: AtomicBool = AtomicBool::new(false);
static QUIT: AtomicBool = AtomicBool::new(false);

pub struct Tray(TrayIcon);

impl Tray {
    /// None if Windows refuses the icon. Closing the window then really quits.
    pub fn new(ctx: &egui::Context) -> Option<Self> {
        let (open, quit) = (MenuItem::new("Open", true, None), MenuItem::new("Quit", true, None));
        let menu = Menu::with_items(&[&open, &quit]).ok()?;
        let (open_id, quit_id, menu_ctx, click_ctx) = (open.id().clone(), quit.id().clone(), ctx.clone(), ctx.clone());
        MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
            if e.id == open_id {
                OPEN.store(true, Ordering::Relaxed);
            } else if e.id == quit_id {
                QUIT.store(true, Ordering::Relaxed);
            }
            menu_ctx.request_repaint();
        })));
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                OPEN.store(true, Ordering::Relaxed);
                click_ctx.request_repaint();
            }
        }));
        let png = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon-32.png")).ok()?;
        let icon = Icon::from_rgba(png.rgba, png.width, png.height).ok()?;
        TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip("Scale: listening for weigh-ins")
            .with_icon(icon)
            .build()
            .ok()
            .map(Self)
    }

    /// `keep`: closing the window hides it instead of quitting.
    pub fn run(&self, ctx: &egui::Context, keep: bool) {
        if QUIT.load(Ordering::Relaxed) {
            let _ = self.0.set_visible(false);
            // Every save is already committed, and this works with the window hidden.
            std::process::exit(0);
        }
        if keep && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
        if OPEN.swap(false, Ordering::Relaxed) {
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
    }

    /// Another copy was started: show this one instead.
    pub fn ask_to_open() {
        OPEN.store(true, Ordering::Relaxed);
    }
}
