//! Tells you a weigh-in was saved, so you know you can step off: a Windows notification and a chime.

/// What to show, decided by the recorder so it can be tested anywhere.
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    /// None when notifications are off and only the chime should play.
    pub text: Option<(String, String)>,
    pub sound: bool,
}

#[cfg_attr(not(windows), allow(unused_variables))]
pub fn show(n: &Notice) -> Result<(), String> {
    #[cfg(windows)]
    {
        if n.sound {
            win::chime();
        }
        if let Some((title, body)) = &n.text {
            win::toast(title, body).map_err(|e| format!("notification: {} ({:#010x})", e.message(), e.code().0))?;
        }
    }
    Ok(())
}

fn toast_xml(title: &str, body: &str) -> String {
    let safe = |s: &str| -> String {
        let s = s.chars().filter(|c| !c.is_control()).collect::<String>();
        s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
    };
    // Silent, because the app plays its own chime.
    format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual>\
         <audio silent=\"true\"/></toast>",
        safe(title),
        safe(body)
    )
}

#[cfg(windows)]
pub use win::setup;

#[cfg(windows)]
mod win {
    use eframe::egui;
    use std::path::Path;
    use std::sync::{Mutex, OnceLock};
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
    use windows::core::{HSTRING, PCWSTR, Result, w};

    /// Has to match the key that installer/scale.nsi removes.
    const APP_ID: PCWSTR = w!("ScaleApp");
    static CTX: OnceLock<egui::Context> = OnceLock::new();
    /// Clicks only arrive while the notification object is alive.
    static LAST: Mutex<Option<ToastNotification>> = Mutex::new(None);

    /// Windows shows notifications only from apps it knows, by name and icon.
    pub fn setup(ctx: &egui::Context, folder: &Path) -> std::result::Result<(), String> {
        let _ = CTX.set(ctx.clone());
        let icon = folder.join("icon.png");
        std::fs::write(&icon, include_bytes!("../assets/icon-128.png")).map_err(|e| e.to_string())?;
        for (name, value) in
            [(w!("DisplayName"), HSTRING::from("Scale")), (w!("IconUri"), HSTRING::from(icon.as_path()))]
        {
            let wide: Vec<u16> = value.iter().copied().chain([0]).collect();
            let key = w!("Software\\Classes\\AppUserModelId\\ScaleApp");
            let size = (wide.len() * 2) as u32;
            let result =
                unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_SZ.0, Some(wide.as_ptr().cast()), size) };
            result.ok().map_err(|e| e.message().to_string())?;
        }
        Ok(())
    }

    pub fn toast(title: &str, body: &str) -> Result<()> {
        let xml = XmlDocument::new()?;
        xml.LoadXml(&HSTRING::from(super::toast_xml(title, body)))?;
        let toast = ToastNotification::CreateToastNotification(&xml)?;
        toast.Activated(&TypedEventHandler::new(|_, _| {
            crate::tray::Tray::ask_to_open();
            if let Some(ctx) = CTX.get() {
                ctx.request_repaint();
            }
            Ok(())
        }))?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from_wide(unsafe { APP_ID.as_wide() }))?
            .Show(&toast)?;
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(toast);
        Ok(())
    }

    pub fn chime() {
        static WAV: &[u8] = include_bytes!("../assets/chime.wav");
        // With SND_MEMORY the "name" is the sound itself, which must outlive the call.
        let _ = unsafe { PlaySoundW(PCWSTR(WAV.as_ptr().cast()), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT) };
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_cannot_break_the_notification() {
        let x = super::toast_xml("72.40 kg", "Saved to <Tom & \"Jo\">\n");
        assert!(x.contains("<text>Saved to &lt;Tom &amp; \"Jo\"&gt;</text>"), "{x}");
    }
}
