//! Crisp DPI-independent vector toolbar icon buttons drawn via `egui::Painter`.

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, Response, Rounding, Sense, Stroke, Ui};

#[derive(Clone, Copy)]
pub enum IconKind {
    Open,
    Save,
    Detect,
    Read,
    Blank,
    Erase,
    Write,
    Verify,
    Auto,
    Stop,
}

/// Renders an icon-above-label toolbar button (similar to XTW-5 / AsProgrammer).
pub fn icon_button(
    ui: &mut Ui,
    kind: IconKind,
    label: &str,
    enabled: bool,
    dark: bool,
    accent: Option<Color32>,
) -> Response {
    let desired = vec2(62.0, 48.0);
    let (rect, response) = ui.allocate_exact_size(desired, if enabled { Sense::click() } else { Sense::hover() });

    if ui.is_rect_visible(rect) {
        let hovered = enabled && response.hovered();
        let active = enabled && response.is_pointer_button_down_on();

        let (bg, border, text_col) = if let Some(acc) = accent {
            if !enabled {
                let d_bg = if dark { Color32::from_rgb(48, 52, 60) } else { Color32::from_rgb(228, 231, 236) };
                let d_tx = if dark { Color32::from_rgb(100, 106, 118) } else { Color32::from_rgb(150, 155, 165) };
                (d_bg, Color32::TRANSPARENT, d_tx)
            } else {
                let mult = if active { 0.82 } else if hovered { 1.12 } else { 1.0 };
                let c = Color32::from_rgb(
                    (acc.r() as f32 * mult).min(255.0) as u8,
                    (acc.g() as f32 * mult).min(255.0) as u8,
                    (acc.b() as f32 * mult).min(255.0) as u8,
                );
                (c, Color32::TRANSPARENT, Color32::WHITE)
            }
        } else if dark {
            let bg = if !enabled {
                Color32::from_rgb(42, 45, 52)
            } else if active {
                Color32::from_rgb(65, 72, 86)
            } else if hovered {
                Color32::from_rgb(56, 62, 74)
            } else {
                Color32::from_rgb(46, 50, 58)
            };
            let bdr = if hovered { Color32::from_rgb(95, 130, 185) } else { Color32::from_rgb(66, 72, 84) };
            let tx = if enabled { Color32::from_rgb(230, 234, 242) } else { Color32::from_rgb(105, 112, 125) };
            (bg, bdr, tx)
        } else {
            let bg = if !enabled {
                Color32::from_rgb(236, 238, 242)
            } else if active {
                Color32::from_rgb(214, 224, 238)
            } else if hovered {
                Color32::from_rgb(230, 238, 250)
            } else {
                Color32::WHITE
            };
            let bdr = if hovered { Color32::from_rgb(70, 130, 210) } else { Color32::from_rgb(210, 216, 224) };
            let tx = if enabled { Color32::from_rgb(30, 36, 46) } else { Color32::from_rgb(150, 156, 166) };
            (bg, bdr, tx)
        };

        let p = ui.painter();
        p.rect(rect, Rounding::same(5.0), bg, Stroke::new(1.0_f32, border));

        // Icon drawing box (22x20 centered in upper half)
        let cx = rect.center().x;
        let cy = rect.top() + 16.0;
        let icon_rect = Rect::from_center_size(pos2(cx, cy), vec2(20.0, 18.0));
        let stroke_col = if accent.is_some() && enabled {
            Color32::WHITE
        } else if !enabled {
            text_col
        } else {
            icon_color(kind, dark)
        };
        draw_icon(p, kind, icon_rect, stroke_col, bg);

        // Label at bottom
        p.text(
            pos2(cx, rect.bottom() - 9.0),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(11.5),
            text_col,
        );
    }

    response
}

fn icon_color(kind: IconKind, dark: bool) -> Color32 {
    match kind {
        IconKind::Open => if dark { Color32::from_rgb(245, 195, 80) } else { Color32::from_rgb(215, 150, 20) },
        IconKind::Save => if dark { Color32::from_rgb(130, 175, 250) } else { Color32::from_rgb(45, 105, 195) },
        IconKind::Detect => if dark { Color32::from_rgb(100, 195, 255) } else { Color32::from_rgb(25, 118, 210) },
        IconKind::Read => if dark { Color32::from_rgb(90, 210, 185) } else { Color32::from_rgb(15, 140, 115) },
        IconKind::Blank => if dark { Color32::from_rgb(185, 195, 210) } else { Color32::from_rgb(90, 100, 115) },
        IconKind::Erase => if dark { Color32::from_rgb(245, 145, 115) } else { Color32::from_rgb(205, 85, 50) },
        IconKind::Write => if dark { Color32::from_rgb(195, 145, 255) } else { Color32::from_rgb(130, 65, 200) },
        IconKind::Verify => if dark { Color32::from_rgb(105, 215, 130) } else { Color32::from_rgb(35, 145, 65) },
        IconKind::Auto => Color32::WHITE,
        IconKind::Stop => Color32::WHITE,
    }
}

fn draw_icon(p: &egui::Painter, kind: IconKind, r: Rect, col: Color32, bg: Color32) {
    let s = Stroke::new(1.7_f32, col);
    let thin = Stroke::new(1.3_f32, col);
    match kind {
        IconKind::Open => {
            // Folder outline + tab
            let tab = Rect::from_min_max(pos2(r.left() + 1.0, r.top() + 2.0), pos2(r.left() + 9.0, r.top() + 6.0));
            let body = Rect::from_min_max(pos2(r.left() + 1.0, r.top() + 5.0), pos2(r.right() - 1.0, r.bottom() - 1.0));
            p.rect_filled(tab, Rounding::same(1.5), col);
            p.rect_stroke(body, Rounding::same(2.0), s);
            p.line_segment([pos2(r.left() + 3.0, r.top() + 9.0), pos2(r.right() - 3.0, r.top() + 9.0)], thin);
        }
        IconKind::Save => {
            // Floppy disk
            let body = r.shrink2(vec2(2.0, 1.0));
            p.rect_stroke(body, Rounding::same(2.0), s);
            let top = Rect::from_min_max(pos2(body.left() + 3.0, body.top()), pos2(body.right() - 4.0, body.top() + 6.0));
            p.rect_stroke(top, Rounding::same(0.5), thin);
            let lbl = Rect::from_min_max(pos2(body.left() + 3.0, body.bottom() - 6.0), pos2(body.right() - 3.0, body.bottom()));
            p.rect_stroke(lbl, Rounding::same(0.5), thin);
        }
        IconKind::Detect => {
            // Magnifying glass
            let c = pos2(r.center().x - 2.0, r.center().y - 1.5);
            p.circle_stroke(c, 5.5, s);
            p.line_segment([pos2(c.x + 4.0, c.y + 4.0), pos2(r.right() - 2.0, r.bottom() - 1.0)], Stroke::new(2.2_f32, col));
        }
        IconKind::Read => {
            // Chip + down arrow (read from chip)
            let chip = Rect::from_min_max(pos2(r.left() + 3.0, r.top() + 1.0), pos2(r.right() - 3.0, r.top() + 8.0));
            p.rect_stroke(chip, Rounding::same(1.5), thin);
            let cx = r.center().x;
            p.line_segment([pos2(cx, r.top() + 8.0), pos2(cx, r.bottom() - 2.0)], s);
            p.line_segment([pos2(cx - 4.0, r.bottom() - 6.0), pos2(cx, r.bottom() - 2.0)], s);
            p.line_segment([pos2(cx + 4.0, r.bottom() - 6.0), pos2(cx, r.bottom() - 2.0)], s);
        }
        IconKind::Blank => {
            // Empty square (blank page/memory)
            let box_r = r.shrink2(vec2(3.0, 2.0));
            p.rect_stroke(box_r, Rounding::same(2.0), s);
            p.text(box_r.center(), Align2::CENTER_CENTER, "FF", FontId::monospace(8.5), col);
        }
        IconKind::Erase => {
            // Tilted eraser block + baseline
            let pts = vec![
                pos2(r.left() + 7.0, r.top() + 2.0),
                pos2(r.right() - 2.0, r.top() + 7.0),
                pos2(r.center().x + 1.0, r.bottom() - 2.0),
                pos2(r.left() + 3.0, r.bottom() - 2.0),
                pos2(r.left() + 2.0, r.center().y + 1.0),
            ];
            p.add(egui::Shape::closed_line(pts, s));
            p.line_segment([pos2(r.left() + 2.0, r.bottom() - 1.0), pos2(r.right() - 2.0, r.bottom() - 1.0)], thin);
        }
        IconKind::Write => {
            // Up arrow into chip (write to chip)
            let chip = Rect::from_min_max(pos2(r.left() + 3.0, r.bottom() - 8.0), pos2(r.right() - 3.0, r.bottom() - 1.0));
            p.rect_stroke(chip, Rounding::same(1.5), thin);
            let cx = r.center().x;
            p.line_segment([pos2(cx, r.top() + 2.0), pos2(cx, r.bottom() - 8.0)], s);
            p.line_segment([pos2(cx - 4.0, r.top() + 6.0), pos2(cx, r.top() + 2.0)], s);
            p.line_segment([pos2(cx + 4.0, r.top() + 6.0), pos2(cx, r.top() + 2.0)], s);
        }
        IconKind::Verify => {
            // Circle + checkmark
            p.circle_stroke(r.center(), 7.5, thin);
            p.line_segment([pos2(r.center().x - 3.8, r.center().y + 0.2), pos2(r.center().x - 1.0, r.center().y + 3.2)], s);
            p.line_segment([pos2(r.center().x - 1.0, r.center().y + 3.2), pos2(r.center().x + 4.2, r.center().y - 3.0)], s);
        }
        IconKind::Auto => {
            // Play / Lightning triangle
            let pts = vec![
                pos2(r.left() + 5.0, r.top() + 2.0),
                pos2(r.right() - 3.0, r.center().y),
                pos2(r.left() + 5.0, r.bottom() - 2.0),
            ];
            p.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
        }
        IconKind::Stop => {
            // Stop square inside circle
            p.circle_stroke(r.center(), 7.5, s);
            let sq = Rect::from_center_size(r.center(), vec2(6.5, 6.5));
            p.rect_filled(sq, Rounding::same(1.0), col);
            let _ = bg;
        }
    }
}
