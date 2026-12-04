//! Opening the links of a document: the web in the browser, `mailto:` and the like with the application the system
//! registered for them (eframe sends every url to the browser).

use std::process::Command;

/// True for the schemes that are not a web page: a mail, a phone call, a message
pub fn is_system_scheme(url: &str) -> bool {
    let lower = url.trim_start().to_ascii_lowercase();
    ["mailto:", "tel:", "sms:", "facetime:"].iter().any(|s| lower.starts_with(s))
}

/// Opens `url`: `mailto:` (and `tel:`, `sms:`) by the application of the system, the rest as `Context::open_url` does
/// (a new tab of the browser)
pub fn open_link(ctx: &egui::Context, url: &str) {
    if is_system_scheme(url) {
        #[cfg(target_os = "macos")]
        let _ = Command::new("open").arg(url).spawn();
        #[cfg(windows)]
        let _ = Command::new("rundll32").arg("url.dll,FileProtocolHandler").arg(url).spawn();
        #[cfg(not(any(target_os = "macos", windows)))]
        let _ = Command::new("xdg-open").arg(url).spawn();
    } else {
        ctx.open_url(egui::OpenUrl::new_tab(url));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mail_and_phone_are_not_web_pages() {
        assert!(is_system_scheme("mailto:a@b.c"));
        assert!(is_system_scheme(" MAILTO:a@b.c"));
        assert!(is_system_scheme("tel:+33123"));
        assert!(!is_system_scheme("https://example.org"));
        assert!(!is_system_scheme("a.md"));
    }
}
