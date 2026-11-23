//! Badges (M2): aggregate unread counts with `pingilot_core::badges`, render the
//! taskbar overlay (`Window::set_overlay_icon`, tiny-skia + ab_glyph, cached by
//! `(Overlay, size_px)`), update the tray icon/tooltip, and format the window
//! title. SPEC "Unread counts, badges and tray".

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};
use pingilot_core::badges::{Overlay, Unread, overlay as badge_overlay};
use tauri::image::Image;
use tauri::{AppHandle, Emitter as _, Manager as _};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Transform};

use crate::state::AppState;

const BADGE_FONT: &[u8] = include_bytes!("../icons/badge-font.ttf");

/// Choose Windows taskbar overlay size (16, 20, 24, or 32 px) from DPI scale.
pub fn overlay_size_for_scale(scale: f64) -> u32 {
    if scale >= 1.875 {
        32
    } else if scale >= 1.375 {
        24
    } else if scale >= 1.125 {
        20
    } else {
        16
    }
}

/// Format the main window title per SPEC "Badge display". `always_show_service` (the
/// "show service in window title" setting) names the active service even with nothing unread.
pub fn format_window_title(
    total_direct: u32,
    active_service_name: Option<&str>,
    dialog_title: Option<&str>,
    always_show_service: bool,
) -> String {
    let prefix = if total_direct > 0 {
        format!("({total_direct}) Pingilot")
    } else {
        "Pingilot".to_string()
    };
    match (
        active_service_name.map(str::trim).filter(|s| !s.is_empty()),
        dialog_title.map(str::trim).filter(|s| !s.is_empty()),
    ) {
        (Some(svc), Some(dlg)) => format!("{prefix}: {svc}, {dlg}"),
        (Some(svc), None) if total_direct > 0 || always_show_service => format!("{prefix}: {svc}"),
        _ => prefix,
    }
}

pub fn tray_tooltip(total: Unread) -> String {
    if total.direct > 0 {
        format!("Pingilot: {} unread", total.direct)
    } else if total.indirect > 0 {
        "Pingilot: unread activity".to_string()
    } else {
        "Pingilot".to_string()
    }
}

type OverlayCache = Mutex<HashMap<(Overlay, u32), Vec<u8>>>;

fn overlay_cache() -> &'static OverlayCache {
    static CACHE: OnceLock<OverlayCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn unread_tray_cache() -> &'static OnceLock<Vec<u8>> {
    static TRAY_UNREAD: OnceLock<Vec<u8>> = OnceLock::new();
    &TRAY_UNREAD
}

/// Return cached straight-RGBA bytes (`size x size x 4`) for the given overlay,
/// or `None` for `Overlay::None`.
pub fn cached_overlay_rgba(overlay: Overlay, size: u32) -> Option<Vec<u8>> {
    if overlay == Overlay::None {
        return None;
    }
    let cache = overlay_cache();
    if let Ok(guard) = cache.lock()
        && let Some(bytes) = guard.get(&(overlay, size))
    {
        return Some(bytes.clone());
    }
    let rendered = render_overlay_rgba(overlay, size)?;
    if let Ok(mut guard) = cache.lock() {
        guard.insert((overlay, size), rendered.clone());
    }
    Some(rendered)
}

/// Render straight-RGBA bytes (`size x size x 4`) for the taskbar overlay icon.
pub fn render_overlay_rgba(overlay: Overlay, size: u32) -> Option<Vec<u8>> {
    if overlay == Overlay::None || size == 0 {
        return None;
    }
    let mut pixmap = Pixmap::new(size, size)?;
    let center = size as f32 / 2.0;

    let mut red_paint = Paint::default();
    red_paint.set_color(Color::from_rgba8(220, 38, 38, 255));
    red_paint.anti_alias = true;

    let radius = match overlay {
        Overlay::Activity => size as f32 * 0.34,
        Overlay::Count(_) | Overlay::Many => size as f32 * 0.46,
        Overlay::None => return None,
    };
    if let Some(circle) = PathBuilder::from_circle(center, center, radius) {
        pixmap.fill_path(
            &circle,
            &red_paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    match overlay {
        Overlay::Many => {
            let mut white_paint = Paint::default();
            white_paint.set_color(Color::from_rgba8(255, 255, 255, 255));
            white_paint.anti_alias = true;
            if let Some(dot) = PathBuilder::from_circle(center, center, size as f32 * 0.17) {
                pixmap.fill_path(
                    &dot,
                    &white_paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
        Overlay::Count(n) => {
            let text = n.to_string();
            draw_centered_digits(&mut pixmap, size, &text);
        }
        Overlay::Activity | Overlay::None => {}
    }

    Some(pixmap_to_rgba(pixmap))
}

fn pixmap_to_rgba(pixmap: Pixmap) -> Vec<u8> {
    let mut out = Vec::with_capacity(pixmap.data().len());
    for p in pixmap.pixels() {
        let c = p.demultiply();
        out.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    out
}

fn draw_centered_digits(pixmap: &mut Pixmap, size: u32, text: &str) {
    let Ok(font) = FontRef::try_from_slice(BADGE_FONT) else {
        return;
    };
    let font_px = if text.len() == 1 {
        size as f32 * 0.68
    } else {
        size as f32 * 0.56
    };
    let scale = PxScale::from(font_px);
    let scaled = font.as_scaled(scale);

    let mut glyphs = Vec::new();
    let mut pen_x = 0.0_f32;
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;

    for ch in text.chars() {
        let id = scaled.glyph_id(ch);
        let glyph = id.with_scale_and_position(scale, point(pen_x, 0.0));
        pen_x += scaled.h_advance(id);
        if let Some(outlined) = font.outline_glyph(glyph) {
            let b = outlined.px_bounds();
            min_x = min_x.min(b.min.x);
            min_y = min_y.min(b.min.y);
            max_x = max_x.max(b.max.x);
            max_y = max_y.max(b.max.y);
            glyphs.push(outlined);
        }
    }

    if glyphs.is_empty() || !min_x.is_finite() {
        return;
    }

    let center = size as f32 / 2.0;
    let ink_center_x = (min_x + max_x) / 2.0;
    let ink_center_y = (min_y + max_y) / 2.0;
    let offset_x = (center - ink_center_x).round() as i32;
    let offset_y = (center - ink_center_y).round() as i32;

    let stride = size as i32;
    let data = pixmap.data_mut();
    for outlined in glyphs {
        let bounds = outlined.px_bounds();
        let gx0 = bounds.min.x.floor() as i32 + offset_x;
        let gy0 = bounds.min.y.floor() as i32 + offset_y;
        outlined.draw(|rx, ry, cov| {
            if cov <= 0.01 {
                return;
            }
            let px = gx0 + rx as i32;
            let py = gy0 + ry as i32;
            if px < 0 || py < 0 || px >= stride || py >= stride {
                return;
            }
            let idx = ((py * stride + px) * 4) as usize;
            let inv = 1.0 - cov.clamp(0.0, 1.0);
            let add = 255.0 * cov.clamp(0.0, 1.0);
            for c in 0..4 {
                let next = (f32::from(data[idx + c]) * inv + add).round();
                data[idx + c] = next.clamp(0.0, 255.0) as u8;
            }
        });
    }
}

fn unread_tray_icon(base: &Image<'_>) -> Option<Image<'static>> {
    let w = base.width();
    let h = base.height();
    let bytes = unread_tray_cache()
        .get_or_init(|| {
            let Some(mut pixmap) = Pixmap::new(w, h) else {
                return base.rgba().to_vec();
            };
            // Premultiply source RGBA onto pixmap before drawing the corner dot.
            let (src, _) = base.rgba().as_chunks::<4>();
            let (dst, _) = pixmap.data_mut().as_chunks_mut::<4>();
            for (d, s) in dst.iter_mut().zip(src) {
                let a = f32::from(s[3]) / 255.0;
                d[0] = (f32::from(s[0]) * a).round() as u8;
                d[1] = (f32::from(s[1]) * a).round() as u8;
                d[2] = (f32::from(s[2]) * a).round() as u8;
                d[3] = s[3];
            }
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba8(220, 38, 38, 255));
            paint.anti_alias = true;
            let r = (w.min(h) as f32) * 0.24;
            let cx = w as f32 - r - 1.0;
            let cy = h as f32 - r - 1.0;
            if let Some(circle) = PathBuilder::from_circle(cx, cy, r) {
                pixmap.fill_path(
                    &circle,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            pixmap_to_rgba(pixmap)
        })
        .clone();
    Some(Image::new_owned(bytes, w, h))
}

/// Synchronize the taskbar overlay, tray icon/tooltip, main window title,
/// and sidebar UI after any unread, dialog-title, active-service, or DPI change.
pub fn sync_shell_badges(app: &AppHandle) {
    let state = app.state::<AppState>();
    let total = state.total_unread();
    let active_id = state.active();

    let active_name = active_id.and_then(|id| {
        state
            .read_config()
            .services
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.name.clone())
    });
    let dialog_title = active_id.and_then(|id| state.runtime(id).dialog_title);
    let always_show_service = state.read_config().settings.window_title_follows_service;
    let title = format_window_title(
        total.direct,
        active_name.as_deref(),
        dialog_title.as_deref(),
        always_show_service,
    );

    if let Some(window) = app.get_window(crate::app::MAIN_WINDOW) {
        let _ = window.set_title(&title);

        #[cfg(target_os = "windows")]
        {
            let scale = crate::services::manager::runtime::scale_factor()
                .or_else(|| window.scale_factor().ok())
                .unwrap_or(1.0);
            let size = overlay_size_for_scale(scale);
            let overlay_kind = badge_overlay(total);
            let icon = cached_overlay_rgba(overlay_kind, size)
                .map(|rgba| Image::new_owned(rgba, size, size));
            if let Err(err) = window.set_overlay_icon(icon) {
                tracing::warn!(?err, "failed to update taskbar overlay icon");
            }
        }
    }

    if let Some(tray) = app.tray_by_id(crate::app::MAIN_TRAY) {
        let _ = tray.set_tooltip(Some(tray_tooltip(total)));
        if let Some(base) = app.default_window_icon() {
            if total.is_zero() {
                let _ = tray.set_icon(Some(base.clone()));
            } else if let Some(badged) = unread_tray_icon(base) {
                let _ = tray.set_icon(Some(badged));
            }
        }
    }

    let _ = app.emit("service-updated", ());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_size_picks_windows_icon_steps() {
        assert_eq!(overlay_size_for_scale(1.0), 16);
        assert_eq!(overlay_size_for_scale(1.25), 20);
        assert_eq!(overlay_size_for_scale(1.5), 24);
        assert_eq!(overlay_size_for_scale(2.0), 32);
    }

    #[test]
    fn render_overlay_clears_on_none_and_draws_digits_at_100_and_150_dpi() {
        assert!(render_overlay_rgba(Overlay::None, 16).is_none());

        let px16 = render_overlay_rgba(Overlay::Count(3), 16).expect("16px overlay");
        assert_eq!(px16.len(), 16 * 16 * 4);
        assert!(pixels(&px16).iter().any(|p| p[3] > 0 && p[0] > 200));
        assert!(
            pixels(&px16)
                .iter()
                .any(|p| p[0] > 230 && p[1] > 230 && p[2] > 230 && p[3] > 230),
            "expected white glyph pixels inside 16px badge"
        );

        let px24 = render_overlay_rgba(Overlay::Count(42), 24).expect("24px overlay");
        assert_eq!(px24.len(), 24 * 24 * 4);
        assert!(
            pixels(&px24)
                .iter()
                .any(|p| p[0] > 230 && p[1] > 230 && p[2] > 230 && p[3] > 230),
            "expected white glyph pixels inside 24px badge"
        );

        let many = render_overlay_rgba(Overlay::Many, 24).expect("100+ overlay");
        assert_eq!(many.len(), 24 * 24 * 4);
        assert!(
            pixels(&many)
                .iter()
                .any(|p| p[0] > 240 && p[1] > 240 && p[2] > 240)
        );
    }

    /// RGBA bytes as whole pixels.
    fn pixels(rgba: &[u8]) -> &[[u8; 4]] {
        rgba.as_chunks::<4>().0
    }

    #[test]
    fn window_title_and_tray_tooltip_match_spec() {
        assert_eq!(format_window_title(0, None, None, false), "Pingilot");
        assert_eq!(
            format_window_title(0, Some("WhatsApp"), None, false),
            "Pingilot"
        );
        assert_eq!(
            format_window_title(5, Some("WhatsApp"), Some("Alice"), false),
            "(5) Pingilot: WhatsApp, Alice"
        );
        assert_eq!(
            format_window_title(2, Some("Slack"), None, false),
            "(2) Pingilot: Slack"
        );
        assert_eq!(
            format_window_title(0, Some("Slack"), None, true),
            "Pingilot: Slack"
        );
        assert_eq!(format_window_title(0, None, None, true), "Pingilot");
        assert_eq!(tray_tooltip(Unread::ZERO), "Pingilot");
        assert_eq!(
            tray_tooltip(Unread {
                direct: 5,
                indirect: 1
            }),
            "Pingilot: 5 unread"
        );
        assert_eq!(
            tray_tooltip(Unread {
                direct: 0,
                indirect: 2
            }),
            "Pingilot: unread activity"
        );
    }
}
