use std::collections::HashMap;
use std::f32::consts::PI;

use fontdue::{Font, FontSettings, Metrics};
use tiny_skia::{
    FillRule, LineCap, LineJoin, Mask, Paint, Path, PathBuilder, Pixmap, Stroke, Transform,
};

use crate::state::{
    Action, AppState, HitZone, IslandMode, RectF, Tab, CANVAS_W, COLLAPSED_H, EXPANDED_H, TAB_H,
    TAB_W,
};
use crate::theme::{Color, Palette, Tone};

type GlyphKey = (char, u32, bool);

pub struct Renderer {
    font_reg: Option<Font>,
    font_bold: Option<Font>,
    glyph_cache: HashMap<GlyphKey, (Metrics, Vec<u8>)>,
    pixmap: Option<Pixmap>,
    pm_w: u32,
    pm_h: u32,
    mask: Option<Mask>,
    mask_key: (i32, i32, i32, i32, i32),
}

impl Renderer {
    pub fn new() -> Self {
        let reg_paths = [
            "C:\\Windows\\Fonts\\segoeui.ttf",
            "C:\\Windows\\Fonts\\arial.ttf",
            "C:\\Windows\\Fonts\\tahoma.ttf",
        ];
        let bold_paths = [
            "C:\\Windows\\Fonts\\segoeuib.ttf",
            "C:\\Windows\\Fonts\\arialbd.ttf",
            "C:\\Windows\\Fonts\\tahomabd.ttf",
        ];

        let font_reg = reg_paths.iter().find_map(|p| {
            let bytes = std::fs::read(p).ok()?;
            let font = Font::from_bytes(bytes.as_slice(), FontSettings::default()).ok();
            drop(bytes);
            font
        });
        let font_bold = bold_paths
            .iter()
            .find_map(|p| {
                let bytes = std::fs::read(p).ok()?;
                let font = Font::from_bytes(bytes.as_slice(), FontSettings::default()).ok();
                drop(bytes);
                font
            })
            .or_else(|| font_reg.clone());

        Self {
            font_reg,
            font_bold,
            glyph_cache: HashMap::with_capacity(256),
            pixmap: None,
            pm_w: 0,
            pm_h: 0,
            mask: None,
            mask_key: (-1, -1, -1, -1, -1),
        }
    }

    fn ensure_pixmap(&mut self, w: u32, h: u32) -> Option<&mut Pixmap> {
        let w = w.max(4);
        let h = h.max(4);
        if self.pixmap.is_none() || self.pm_w != w || self.pm_h != h {
            self.pixmap = Pixmap::new(w, h);
            self.pm_w = w;
            self.pm_h = h;
        }
        if let Some(pm) = self.pixmap.as_mut() {
            pm.fill(tiny_skia::Color::TRANSPARENT);
            return Some(pm);
        }
        None
    }

    /// Renders onto the reusable full-canvas Pixmap of exact physical size (canvas_w x canvas_h).
    /// Returns raw premultiplied RGBA bytes for LayeredSurface::present().
    pub fn render(&mut self, state: &mut AppState, canvas_w_px: u32, canvas_h_px: u32) -> Option<&[u8]> {
        let s = state.dpi_scale.clamp(0.75, 4.0);
        let pal = Palette::from(state.tone, state.dark);

        let iw = state.w_spring.value.clamp(120.0, CANVAS_W - 8.0);
        let ih = state.h_spring.value.clamp(26.0, 240.0);
        let ir = state.r_spring.value.min(ih * 0.5).max(10.0);

        // Center pill horizontally at the top of the fixed transparent canvas
        let ox = ((CANVAS_W - iw) * 0.5).round();
        let oy = 2.0f32;
        state.current_pill_rect = RectF::new(ox, oy, iw, ih);

        state.hit_zones.clear();
        state.vol_slider_rect = None;
        state.bri_slider_rect = None;

        // Avoid borrowing self while drawing text: detach pixmap temporarily
        self.ensure_pixmap(canvas_w_px, canvas_h_px)?;
        let mut pm = self.pixmap.take()?;

        // Subtle outer drop shadow (strictly clipped within transparent canvas margin)
        fill_rounded_rect(
            &mut pm,
            (ox * s).round(),
            ((oy + 2.0) * s).round(),
            (iw * s).round(),
            (ih * s).round(),
            ir * s,
            Color::rgba(0, 0, 0, if pal.is_dark { 85 } else { 38 }),
        );

        // Main solid matte M3 Expressive pill body
        fill_rounded_rect(
            &mut pm,
            (ox * s).round(),
            (oy * s).round(),
            (iw * s).round(),
            (ih * s).round(),
            ir * s,
            pal.bg,
        );

        // Subtle decorative M3 Expressive ornaments STRICTLY clipped inside the pill via persistent Mask
        if ih > 96.0 {
            let mx = (ox * s).round();
            let my = (oy * s).round();
            let mw = (iw * s).round();
            let mh = (ih * s).round();
            let mr = ir * s;
            let key = (mx as i32, my as i32, mw as i32, mh as i32, mr.round() as i32);
            let need_realloc = self
                .mask
                .as_ref()
                .map(|m| m.width() != pm.width() || m.height() != pm.height())
                .unwrap_or(true);
            if need_realloc {
                self.mask = Mask::new(pm.width(), pm.height());
                self.mask_key = (-1, -1, -1, -1, -1);
            }
            if let Some(mut mask) = self.mask.take() {
                if self.mask_key != key {
                    mask.clear();
                    if let Some(clip_path) = rounded_rect_path(mx, my, mw, mh, mr) {
                        mask.fill_path(&clip_path, FillRule::Winding, true, Transform::identity());
                    }
                    self.mask_key = key;
                }
                self.draw_bg_decor(&mut pm, ox, oy, iw, ih, s, state.anim_time, &pal, &mask);
                self.mask = Some(mask);
            }
        }

        let t = ((ih - COLLAPSED_H) / (EXPANDED_H - COLLAPSED_H)).clamp(0.0, 1.0);
        let collapsed_alpha = (1.0 - t * 2.4).clamp(0.0, 1.0);
        let expanded_alpha = ((t - 0.42) * 1.9).clamp(0.0, 1.0);

        match state.mode {
            IslandMode::ToastPower if ih < 64.0 => {
                self.draw_toast_power(&mut pm, ox, oy, iw, ih, s, state, &pal);
            }
            IslandMode::ToastVolume if ih < 64.0 => {
                self.draw_toast_volume(&mut pm, ox, oy, iw, ih, s, state, &pal);
            }
            _ => {
                if expanded_alpha > 0.01 {
                    self.draw_expanded(&mut pm, ox, oy, iw, ih, s, expanded_alpha, state, &pal);
                } else if collapsed_alpha > 0.01 {
                    self.draw_collapsed(&mut pm, ox, oy, iw, ih, s, collapsed_alpha, state, &pal);
                }
            }
        }

        // Draw crisp hairline pill border LAST on top of all content/decor
        let bw = (1.2 * s).max(1.0);
        stroke_rounded_rect(
            &mut pm,
            (ox * s).round() + bw * 0.5,
            (oy * s).round() + bw * 0.5,
            (iw * s).round() - bw,
            (ih * s).round() - bw,
            (ir * s - bw * 0.5).max(1.0),
            bw,
            pal.bg_border,
        );

        self.pixmap = Some(pm);
        self.pixmap.as_ref().map(|p| p.data())
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_bg_decor(
        &self,
        pm: &mut Pixmap,
        ox: f32,
        oy: f32,
        iw: f32,
        ih: f32,
        s: f32,
        t: f32,
        pal: &Palette,
        mask: &Mask,
    ) {
        let subtle = pal.primary_soft.with_alpha(if pal.is_dark { 22 } else { 26 });
        let spark_col = pal.primary_soft.with_alpha(if pal.is_dark { 34 } else { 42 });
        draw_scallop_masked(
            pm,
            (ox + 28.0) * s,
            (oy + ih - 32.0) * s,
            16.0 * s,
            0.16,
            10,
            t * 0.22,
            subtle,
            mask,
        );
        draw_rotated_round_square_masked(
            pm,
            (ox + iw - 30.0) * s,
            (oy + ih - 34.0) * s,
            11.0 * s,
            3.5 * s,
            0.35 + (t * 0.15).sin() * 0.10,
            subtle,
            mask,
        );
        draw_sparkle_masked(
            pm,
            (ox + iw - 54.0) * s,
            (oy + 46.0) * s,
            4.5 * s,
            spark_col,
            mask,
        );
        draw_sparkle_masked(
            pm,
            (ox + 42.0) * s,
            (oy + 46.0) * s,
            3.8 * s,
            spark_col,
            mask,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_collapsed(
        &mut self,
        pm: &mut Pixmap,
        ox: f32,
        oy: f32,
        iw: f32,
        ih: f32,
        s: f32,
        alpha: f32,
        state: &mut AppState,
        pal: &Palette,
    ) {
        let a = |c: Color| c.with_alpha((c.a as f32 * alpha).round().clamp(0.0, 255.0) as u8);
        let cy = oy + ih * 0.5;
        draw_scallop(
            pm,
            (ox + 16.0) * s,
            cy * s,
            8.5 * s,
            0.18,
            8,
            state.anim_time * 0.55,
            a(pal.primary),
        );
        if state.media_playing {
            draw_icon_note(pm, (ox + 16.0) * s, cy * s, 3.2 * s, a(pal.on_primary));
        } else {
            fill_circle(pm, (ox + 16.0) * s, cy * s, 2.3 * s, a(pal.on_primary));
        }

        let label = if state.timer.running {
            fmt_mmss(state.timer.remaining_secs)
        } else if state.stopwatch.running {
            fmt_stopwatch(state.stopwatch.elapsed_secs)
        } else if state.media_playing && !state.media_title.starts_with("Нет ") {
            truncate_chars(&state.media_title, 18)
        } else {
            format!("CPU {:.0}%", state.metrics.cpu_pct)
        };
        self.draw_text(
            pm,
            &label,
            (ox + 31.0) * s,
            (cy - 5.8) * s,
            11.0 * s,
            true,
            a(pal.text),
            (iw - 78.0) * s,
        );

        let right_text = if state.metrics.has_battery {
            format!("{}%", state.metrics.battery_pct)
        } else {
            "60".to_string()
        };
        let badge_w = 34.0;
        let badge_h = 16.0;
        fill_rounded_rect(
            pm,
            ((ox + iw - badge_w - 7.0) * s).round(),
            ((cy - badge_h * 0.5) * s).round(),
            (badge_w * s).round(),
            (badge_h * s).round(),
            badge_h * 0.5 * s,
            a(pal.surface_alt),
        );
        self.draw_text_centered(
            pm,
            &right_text,
            (ox + iw - badge_w * 0.5 - 7.0) * s,
            (cy - 4.8) * s,
            9.2 * s,
            true,
            a(pal.primary_soft),
        );

        state.hit_zones.push(HitZone {
            rect: RectF::new(ox, oy, iw, ih),
            action: Action::ExpandToggle,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_toast_power(
        &mut self,
        pm: &mut Pixmap,
        ox: f32,
        oy: f32,
        iw: f32,
        ih: f32,
        s: f32,
        state: &mut AppState,
        pal: &Palette,
    ) {
        let cy = oy + ih * 0.5;
        let badge_col = if state.toast_power_connected {
            Color::rgb(0x2F, 0xB3, 0x6D)
        } else {
            pal.primary
        };
        draw_scallop(pm, (ox + 19.0) * s, cy * s, 10.5 * s, 0.16, 10, state.anim_time * 0.7, badge_col);
        draw_icon_bolt(pm, (ox + 19.0) * s, cy * s, 4.4 * s, Color::rgb(0xFF, 0xFF, 0xFF));

        let title = if state.toast_power_connected {
            "Зарядка подключена"
        } else {
            "Работа от батареи"
        };
        self.draw_text(
            pm,
            title,
            (ox + 36.0) * s,
            (cy - 6.0) * s,
            11.4 * s,
            true,
            pal.text,
            (iw - 86.0) * s,
        );

        let pct = format!("{}%", state.metrics.battery_pct);
        fill_rounded_rect(
            pm,
            ((ox + iw - 46.0) * s).round(),
            ((cy - 9.5) * s).round(),
            (38.0 * s).round(),
            (19.0 * s).round(),
            9.5 * s,
            pal.surface_alt,
        );
        self.draw_text_centered(
            pm,
            &pct,
            (ox + iw - 27.0) * s,
            (cy - 5.0) * s,
            9.8 * s,
            true,
            badge_col,
        );

        state.hit_zones.push(HitZone {
            rect: RectF::new(ox, oy, iw, ih),
            action: Action::ExpandToggle,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_toast_volume(
        &mut self,
        pm: &mut Pixmap,
        ox: f32,
        oy: f32,
        iw: f32,
        ih: f32,
        s: f32,
        state: &mut AppState,
        pal: &Palette,
    ) {
        let cy = oy + ih * 0.5;
        let vol = if state.muted { 0.0 } else { state.volume.clamp(0.0, 1.0) };
        fill_circle(pm, (ox + 19.0) * s, cy * s, 10.0 * s, pal.surface_alt);
        draw_icon_speaker(pm, (ox + 19.0) * s, cy * s, 4.8 * s, pal.primary, state.muted);

        let bar_x = ox + 37.0;
        let bar_w = iw - 86.0;
        let bar_h = 8.0;
        fill_rounded_rect(
            pm,
            (bar_x * s).round(),
            ((cy - bar_h * 0.5) * s).round(),
            (bar_w * s).round(),
            (bar_h * s).round(),
            bar_h * 0.5 * s,
            pal.track,
        );
        if vol > 0.01 {
            fill_rounded_rect(
                pm,
                (bar_x * s).round(),
                ((cy - bar_h * 0.5) * s).round(),
                ((bar_w * vol).max(bar_h) * s).round(),
                (bar_h * s).round(),
                bar_h * 0.5 * s,
                pal.primary,
            );
        }

        let txt = if state.muted {
            "Без".to_string()
        } else {
            format!("{}%", (vol * 100.0).round() as i32)
        };
        self.draw_text_centered(
            pm,
            &txt,
            (ox + iw - 26.0) * s,
            (cy - 5.2) * s,
            10.2 * s,
            true,
            pal.text,
        );

        state.hit_zones.push(HitZone {
            rect: RectF::new(ox, oy, iw, ih),
            action: Action::ExpandToggle,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_expanded(
        &mut self,
        pm: &mut Pixmap,
        ox: f32,
        oy: f32,
        iw: f32,
        ih: f32,
        s: f32,
        alpha: f32,
        state: &mut AppState,
        pal: &Palette,
    ) {
        let a = |c: Color| c.with_alpha((c.a as f32 * alpha).round().clamp(0.0, 255.0) as u8);

        // Header bar: 5 tabs with smooth sliding pill + "Тон" button on the top-right
        let hy = oy + 10.0;

        // Draw inactive tab pills background
        for tab in Tab::ALL {
            let tx = ox + tab.target_offset_x();
            fill_rounded_rect(
                pm,
                (tx * s).round(),
                (hy * s).round(),
                (TAB_W * s).round(),
                (TAB_H * s).round(),
                TAB_H * 0.5 * s,
                a(pal.surface),
            );
            state.hit_zones.push(HitZone {
                rect: RectF::new(tx, hy, TAB_W, TAB_H),
                action: Action::SelectTab(tab),
            });
        }

        // Smooth sliding active pill indicator
        let slide_x = ox + state.tab_x_spring.value;
        fill_rounded_rect(
            pm,
            (slide_x * s).round(),
            (hy * s).round(),
            (TAB_W * s).round(),
            (TAB_H * s).round(),
            TAB_H * 0.5 * s,
            a(pal.primary),
        );

        // Tab labels drawn on top of sliding pill
        for tab in Tab::ALL {
            let tx = ox + tab.target_offset_x();
            let active = state.tab == tab;
            self.draw_text_centered(
                pm,
                tab.label_ru(),
                (tx + TAB_W * 0.5) * s,
                (hy + 5.8) * s,
                10.4 * s,
                active,
                a(if active { pal.on_primary } else { pal.text_muted }),
            );
        }

        // Right-aligned "Тон" button
        let tone_w = 58.0;
        let tone_x = ox + iw - tone_w - 14.0;
        fill_rounded_rect(
            pm,
            (tone_x * s).round(),
            (hy * s).round(),
            (tone_w * s).round(),
            (TAB_H * s).round(),
            TAB_H * 0.5 * s,
            a(if state.tone_menu_open {
                pal.surface_active
            } else {
                pal.surface_alt
            }),
        );
        fill_circle(pm, (tone_x + 12.0) * s, (hy + TAB_H * 0.5) * s, 4.5 * s, a(state.tone.dot_color()));
        self.draw_text(
            pm,
            "Тон",
            (tone_x + 21.0) * s,
            (hy + 5.8) * s,
            10.4 * s,
            true,
            a(pal.text),
            34.0 * s,
        );
        state.hit_zones.push(HitZone {
            rect: RectF::new(tone_x, hy, tone_w, TAB_H),
            action: Action::ToggleToneMenu,
        });

        // Content area (fits neatly inside 480x210!)
        let cx = ox + 14.0;
        let cy = oy + 41.0;
        let cw = iw - 28.0;
        let ch = ih - 68.0; // generous breathing room above footer

        match state.tab {
            Tab::Player => self.draw_tab_player(pm, cx, cy, cw, ch, s, alpha, state, pal),
            Tab::Controls => self.draw_tab_controls(pm, cx, cy, cw, ch, s, alpha, state, pal),
            Tab::Stats => self.draw_tab_stats(pm, cx, cy, cw, ch, s, alpha, state, pal),
            Tab::Shelf => self.draw_tab_shelf(pm, cx, cy, cw, ch, s, alpha, state, pal),
            Tab::Timer => self.draw_tab_timer(pm, cx, cy, cw, ch, s, alpha, state, pal),
        }

        // Minimal footer
        self.draw_text(
            pm,
            "ПКМ: меню · Esc: свернуть",
            (ox + 16.0) * s,
            (oy + ih - 16.5) * s,
            8.6 * s,
            false,
            a(pal.text_muted),
            180.0 * s,
        );
        let fps_label = if state.target_fps <= 15 {
            format!("15 FPS · {}", state.low_fps_reason)
        } else {
            "60 FPS".to_string()
        };
        let fps_w = if state.target_fps <= 15 { 132.0 } else { 44.0 };
        fill_rounded_rect(
            pm,
            ((ox + iw - fps_w - 14.0) * s).round(),
            ((oy + ih - 18.0) * s).round(),
            (fps_w * s).round(),
            (13.0 * s).round(),
            6.5 * s,
            a(pal.surface),
        );
        self.draw_text_centered(
            pm,
            &fps_label,
            (ox + iw - fps_w * 0.5 - 14.0) * s,
            (oy + ih - 15.8) * s,
            8.2 * s,
            true,
            a(if state.target_fps <= 15 {
                pal.primary
            } else {
                pal.text_muted
            }),
        );

        // Overlay "Тон" floating menu
        if state.tone_menu_open {
            self.draw_tone_menu(pm, ox + iw - 164.0, hy + 28.0, s, state, pal);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_tone_menu(
        &mut self,
        pm: &mut Pixmap,
        x: f32,
        y: f32,
        s: f32,
        state: &mut AppState,
        pal: &Palette,
    ) {
        let w = 150.0;
        let h = 158.0;
        fill_rounded_rect(pm, (x * s).round(), ((y + 2.0) * s).round(), (w * s).round(), (h * s).round(), 16.0 * s, Color::rgba(0, 0, 0, 95));
        fill_rounded_rect(pm, (x * s).round(), (y * s).round(), (w * s).round(), (h * s).round(), 16.0 * s, pal.menu_bg);
        stroke_rounded_rect(pm, (x * s).round() + 0.6, (y * s).round() + 0.6, (w * s).round() - 1.2, (h * s).round() - 1.2, 15.4 * s, (1.2 * s).max(1.0), pal.bg_border);

        let mut ry = y + 8.0;
        for tone in Tone::ALL {
            let selected = state.tone == tone;
            if selected {
                fill_rounded_rect(pm, ((x + 7.0) * s).round(), (ry * s).round(), ((w - 14.0) * s).round(), (21.0 * s).round(), 10.5 * s, pal.surface_alt);
            }
            fill_circle(pm, (x + 19.0) * s, (ry + 10.5) * s, 5.0 * s, tone.dot_color());
            if selected {
                fill_circle(pm, (x + 19.0) * s, (ry + 10.5) * s, 2.0 * s, Color::rgb(255, 255, 255));
            }
            self.draw_text(pm, tone.name_ru(), (x + 31.0) * s, (ry + 4.5) * s, 10.6 * s, selected, pal.text, 108.0 * s);
            state.hit_zones.push(HitZone {
                rect: RectF::new(x + 7.0, ry, w - 14.0, 21.0),
                action: Action::SetTone(tone),
            });
            ry += 22.0;
        }

        // Light / Dark toggle pill
        let ty = y + h - 32.0;
        let hw = (w - 20.0) * 0.5;
        fill_rounded_rect(pm, ((x + 7.0) * s).round(), (ty * s).round(), ((w - 14.0) * s).round(), (24.0 * s).round(), 12.0 * s, pal.surface);
        if !state.dark {
            fill_rounded_rect(pm, ((x + 9.0) * s).round(), ((ty + 2.0) * s).round(), (hw * s).round(), (20.0 * s).round(), 10.0 * s, pal.primary);
        }
        self.draw_text_centered(
            pm,
            "Светлая",
            (x + 9.0 + hw * 0.5) * s,
            (ty + 6.0) * s,
            9.5 * s,
            !state.dark,
            if !state.dark { pal.on_primary } else { pal.text_muted },
        );
        state.hit_zones.push(HitZone {
            rect: RectF::new(x + 9.0, ty + 2.0, hw, 20.0),
            action: Action::SetDark(false),
        });

        let dx = x + 11.0 + hw;
        if state.dark {
            fill_rounded_rect(pm, (dx * s).round(), ((ty + 2.0) * s).round(), (hw * s).round(), (20.0 * s).round(), 10.0 * s, pal.primary);
        }
        self.draw_text_centered(
            pm,
            "Тёмная",
            (dx + hw * 0.5) * s,
            (ty + 6.0) * s,
            9.5 * s,
            state.dark,
            if state.dark { pal.on_primary } else { pal.text_muted },
        );
        state.hit_zones.push(HitZone {
            rect: RectF::new(dx, ty + 2.0, hw, 20.0),
            action: Action::SetDark(true),
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_tab_player(
        &mut self,
        pm: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        s: f32,
        alpha: f32,
        state: &mut AppState,
        pal: &Palette,
    ) {
        let a = |c: Color| c.with_alpha((c.a as f32 * alpha).round().clamp(0.0, 255.0) as u8);
        fill_rounded_rect(pm, (x * s).round(), (y * s).round(), (w * s).round(), (h * s).round(), 20.0 * s, a(pal.surface));

        let badge_cx = x + 50.0;
        let badge_cy = y + 58.0;
        let rot = if state.media_playing { state.anim_time * 0.65 } else { 0.0 };
        draw_scallop(pm, badge_cx * s, badge_cy * s, 32.0 * s, 0.14, 10, rot, a(pal.primary));
        draw_scallop(pm, badge_cx * s, badge_cy * s, 18.0 * s, 0.12, 8, -rot * 1.1, a(pal.primary_soft));
        draw_icon_note(pm, badge_cx * s, badge_cy * s, 8.5 * s, a(pal.on_primary));

        let tx = x + 96.0;
        self.draw_text(
            pm,
            &truncate_chars(&state.media_title, 28),
            tx * s,
            (y + 20.0) * s,
            14.5 * s,
            true,
            a(pal.text),
            (w - 114.0) * s,
        );
        self.draw_text(
            pm,
            &truncate_chars(&state.media_artist, 34),
            tx * s,
            (y + 42.0) * s,
            11.0 * s,
            false,
            a(pal.text_muted),
            (w - 114.0) * s,
        );

        // Wavy sinusoidal progress bar
        draw_wavy_progress(
            pm,
            tx * s,
            (y + 74.0) * s,
            (w - 114.0) * s,
            state.media_progress,
            if state.media_playing { state.wave_phase } else { 0.0 },
            (if state.media_playing { 3.4 } else { 0.0 }) * s,
            s,
            a(pal.primary),
            a(pal.track),
        );

        // Transport buttons
        let by = y + h - 30.0;
        let bcx = tx + (w - 114.0) * 0.5;
        fill_rounded_rect(pm, ((bcx - 84.0) * s).round(), ((by - 15.0) * s).round(), (46.0 * s).round(), (30.0 * s).round(), 15.0 * s, a(pal.surface_alt));
        draw_icon_prev(pm, (bcx - 61.0) * s, by * s, 5.8 * s, a(pal.text));
        state.hit_zones.push(HitZone {
            rect: RectF::new(bcx - 84.0, by - 15.0, 46.0, 30.0),
            action: Action::MediaPrev,
        });

        draw_scallop(pm, bcx * s, by * s, 21.0 * s, 0.13, 8, if state.media_playing { state.anim_time * 0.45 } else { 0.0 }, a(pal.primary));
        if state.media_playing {
            draw_icon_pause(pm, bcx * s, by * s, 6.8 * s, a(pal.on_primary));
        } else {
            draw_icon_play(pm, (bcx + 1.0) * s, by * s, 6.8 * s, a(pal.on_primary));
        }
        state.hit_zones.push(HitZone {
            rect: RectF::new(bcx - 23.0, by - 21.0, 46.0, 42.0),
            action: Action::MediaPlayPause,
        });

        fill_rounded_rect(pm, ((bcx + 38.0) * s).round(), ((by - 15.0) * s).round(), (46.0 * s).round(), (30.0 * s).round(), 15.0 * s, a(pal.surface_alt));
        draw_icon_next(pm, (bcx + 61.0) * s, by * s, 5.8 * s, a(pal.text));
        state.hit_zones.push(HitZone {
            rect: RectF::new(bcx + 38.0, by - 15.0, 46.0, 30.0),
            action: Action::MediaNext,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_tab_controls(
        &mut self,
        pm: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        _h: f32,
        s: f32,
        alpha: f32,
        state: &mut AppState,
        pal: &Palette,
    ) {
        let a = |c: Color| c.with_alpha((c.a as f32 * alpha).round().clamp(0.0, 255.0) as u8);
        let gap = 8.0;
        let tw = (w - gap * 2.0) / 3.0;
        let th = 56.0;

        self.draw_toggle_tile(
            pm, x, y, tw, th, s, alpha,
            "Wi-Fi", if state.wifi_on { "Вкл" } else { "Выкл" },
            state.wifi_on, pal,
            |pm, cx, cy, col| draw_icon_wifi(pm, cx, cy, 7.2 * s, col),
        );
        state.hit_zones.push(HitZone { rect: RectF::new(x, y, tw, th), action: Action::ToggleWifi });

        let bx = x + tw + gap;
        self.draw_toggle_tile(
            pm, bx, y, tw, th, s, alpha,
            "Bluetooth", if state.bt_on { "Вкл" } else { "Выкл" },
            state.bt_on, pal,
            |pm, cx, cy, col| draw_icon_bt(pm, cx, cy, 6.8 * s, col),
        );
        state.hit_zones.push(HitZone { rect: RectF::new(bx, y, tw, th), action: Action::ToggleBluetooth });

        let mx = bx + tw + gap;
        self.draw_toggle_tile(
            pm, mx, y, tw, th, s, alpha,
            "Замутить всё", if state.muted { "Заглушено" } else { "Звук вкл" },
            state.muted, pal,
            |pm, cx, cy, col| draw_icon_speaker(pm, cx, cy, 6.8 * s, col, state.muted),
        );
        state.hit_zones.push(HitZone { rect: RectF::new(mx, y, tw, th), action: Action::ToggleMuteAll });

        // Slider 1: Volume
        let sy1 = y + th + 12.0;
        let vol_rect = RectF::new(x, sy1, w, 36.0);
        self.draw_expressive_slider(
            pm, &vol_rect, s, alpha, "Громкость",
            if state.muted { 0.0 } else { state.volume }, pal,
            |pm, cx, cy, col| draw_icon_speaker(pm, cx, cy, 6.2 * s, col, state.muted),
        );
        state.vol_slider_rect = Some(vol_rect);
        state.hit_zones.push(HitZone { rect: vol_rect, action: Action::SliderVolume });

        // Slider 2: Brightness
        let sy2 = sy1 + 44.0;
        let bri_rect = RectF::new(x, sy2, w, 36.0);
        self.draw_expressive_slider(
            pm, &bri_rect, s, alpha, "Яркость", state.brightness, pal,
            |pm, cx, cy, col| draw_icon_sun(pm, cx, cy, 6.2 * s, col),
        );
        state.bri_slider_rect = Some(bri_rect);
        state.hit_zones.push(HitZone { rect: bri_rect, action: Action::SliderBrightness });
        let _ = a;
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_toggle_tile<F: FnOnce(&mut Pixmap, f32, f32, Color)>(
        &mut self,
        pm: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        s: f32,
        alpha: f32,
        title: &str,
        sub: &str,
        active: bool,
        pal: &Palette,
        icon: F,
    ) {
        let a = |c: Color| c.with_alpha((c.a as f32 * alpha).round().clamp(0.0, 255.0) as u8);
        let bg = a(if active { pal.primary } else { pal.surface });
        let fg = a(if active { pal.on_primary } else { pal.text });
        let muted = a(if active { pal.on_primary.with_alpha(200) } else { pal.text_muted });
        fill_rounded_rect(pm, (x * s).round(), (y * s).round(), (w * s).round(), (h * s).round(), 18.0 * s, bg);
        icon(pm, (x + 21.0) * s, (y + h * 0.5) * s, fg);
        self.draw_text(pm, title, (x + 37.0) * s, (y + 13.5) * s, 11.0 * s, true, fg, (w - 44.0) * s);
        self.draw_text(pm, sub, (x + 37.0) * s, (y + 30.5) * s, 9.6 * s, false, muted, (w - 44.0) * s);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_expressive_slider<F: FnOnce(&mut Pixmap, f32, f32, Color)>(
        &mut self,
        pm: &mut Pixmap,
        rect: &RectF,
        s: f32,
        alpha: f32,
        label: &str,
        value: f32,
        pal: &Palette,
        icon: F,
    ) {
        let a = |c: Color| c.with_alpha((c.a as f32 * alpha).round().clamp(0.0, 255.0) as u8);
        let v = value.clamp(0.0, 1.0);
        fill_rounded_rect(
            pm,
            (rect.x * s).round(),
            (rect.y * s).round(),
            (rect.w * s).round(),
            (rect.h * s).round(),
            rect.h * 0.5 * s,
            a(pal.surface),
        );
        let pad = 3.0;
        let inner_w = rect.w - pad * 2.0;
        let inner_h = rect.h - pad * 2.0;
        let fill_w = (inner_w * v).max(inner_h);
        if v > 0.01 {
            fill_rounded_rect(
                pm,
                ((rect.x + pad) * s).round(),
                ((rect.y + pad) * s).round(),
                (fill_w * s).round(),
                (inner_h * s).round(),
                inner_h * 0.5 * s,
                a(pal.primary),
            );
        }
        let icon_col = a(if v > 0.14 { pal.on_primary } else { pal.text });
        icon(pm, (rect.x + 21.0) * s, (rect.y + rect.h * 0.5) * s, icon_col);

        let text_col = a(if v > 0.35 { pal.on_primary } else { pal.text });
        self.draw_text(pm, label, (rect.x + 39.0) * s, (rect.y + 11.5) * s, 11.2 * s, true, text_col, 140.0 * s);

        let pct = format!("{}%", (v * 100.0).round() as i32);
        let pct_col = a(if v > 0.90 { pal.on_primary } else { pal.text });
        self.draw_text_centered(pm, &pct, (rect.x + rect.w - 26.0) * s, (rect.y + 12.0) * s, 10.6 * s, true, pct_col);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_tab_stats(
        &mut self,
        pm: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        s: f32,
        alpha: f32,
        state: &mut AppState,
        pal: &Palette,
    ) {
        let gap = 8.0;
        let cw = (w - gap) * 0.5;
        let ch = (h - gap) * 0.5;

        let mut cpu_data = [0.0f32; crate::state::HISTORY_LEN];
        let mut gpu_data = [0.0f32; crate::state::HISTORY_LEN];
        let mut net_data = [0.0f32; crate::state::HISTORY_LEN];
        let mut bat_data = [0.0f32; crate::state::HISTORY_LEN];
        state.metrics.cpu_hist.copy_ordered(&mut cpu_data);
        state.metrics.gpu_hist.copy_ordered(&mut gpu_data);
        state.metrics.net_hist.copy_ordered(&mut net_data);
        state.metrics.bat_hist.copy_ordered(&mut bat_data);

        let cpu_val = format!("{:.0}%", state.metrics.cpu_pct);
        let gpu_val = format!("{:.0}%", state.metrics.gpu_pct);
        let net_val = format!("↓{:.0} ↑{:.0} КБ/с", state.metrics.net_rx_kbps, state.metrics.net_tx_kbps);
        let bat_val = if state.metrics.has_battery {
            if state.metrics.battery_charging {
                format!("{}% · заряд", state.metrics.battery_pct)
            } else {
                format!("{}%", state.metrics.battery_pct)
            }
        } else {
            "Сеть 220V".to_string()
        };
        let bat_col = if state.metrics.battery_charging {
            Color::rgb(0x2F, 0xB3, 0x6D)
        } else {
            pal.primary
        };

        self.draw_spark_card(pm, x, y, cw, ch, s, alpha, "CPU", &cpu_val, &cpu_data, 100.0, pal.primary, pal);
        self.draw_spark_card(pm, x + cw + gap, y, cw, ch, s, alpha, "GPU", &gpu_val, &gpu_data, 100.0, pal.primary_soft, pal);
        self.draw_spark_card(pm, x, y + ch + gap, cw, ch, s, alpha, "Сеть", &net_val, &net_data, state.metrics.net_peak_kbps.max(64.0), Color::rgb(0x3B, 0x82, 0xF6), pal);
        self.draw_spark_card(pm, x + cw + gap, y + ch + gap, cw, ch, s, alpha, "Батарея", &bat_val, &bat_data, 100.0, bat_col, pal);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_spark_card(
        &mut self,
        pm: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        s: f32,
        alpha: f32,
        title: &str,
        value: &str,
        data: &[f32],
        max_val: f32,
        line_col: Color,
        pal: &Palette,
    ) {
        let a = |c: Color| c.with_alpha((c.a as f32 * alpha).round().clamp(0.0, 255.0) as u8);
        fill_rounded_rect(pm, (x * s).round(), (y * s).round(), (w * s).round(), (h * s).round(), 16.0 * s, a(pal.surface));
        self.draw_text(pm, title, (x + 12.0) * s, (y + 6.0) * s, 9.8 * s, true, a(pal.text_muted), 72.0 * s);
        self.draw_text_right(pm, value, (x + w - 12.0) * s, (y + 6.0) * s, 9.8 * s, true, a(pal.text));

        let gx = x + 10.0;
        let gy = y + 26.0;
        let gw = w - 20.0;
        let gh = h - 34.0;
        if gw < 10.0 || gh < 8.0 || data.len() < 2 {
            return;
        }
        fill_rounded_rect(pm, (gx * s).round(), (gy * s).round(), (gw * s).round(), (gh * s).round(), 6.0 * s, a(pal.bg.with_alpha(120)));

        let denom = max_val.max(1.0);
        let step = (gw * s) / (data.len() - 1) as f32;
        let mut pb_line = PathBuilder::new();
        let mut pb_fill = PathBuilder::new();
        let gys = gy * s;
        let ghs = gh * s;
        let gxs = gx * s;

        for (i, &val) in data.iter().enumerate() {
            let norm = (val / denom).clamp(0.0, 1.0);
            let px = gxs + i as f32 * step;
            let py = gys + ghs - norm * (ghs - 3.0 * s) - 1.5 * s;
            if i == 0 {
                pb_line.move_to(px, py);
                pb_fill.move_to(px, gys + ghs);
                pb_fill.line_to(px, py);
            } else {
                pb_line.line_to(px, py);
                pb_fill.line_to(px, py);
            }
        }
        pb_fill.line_to(gxs + gw * s, gys + ghs);
        pb_fill.close();

        if let Some(p) = pb_fill.finish() {
            let mut paint = Paint::default();
            paint.set_color(a(line_col.with_alpha(52)).to_skia());
            paint.anti_alias = true;
            pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
        }
        if let Some(p) = pb_line.finish() {
            let mut paint = Paint::default();
            paint.set_color(a(line_col).to_skia());
            paint.anti_alias = true;
            let stroke = Stroke {
                width: (1.6 * s).max(1.2),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Default::default()
            };
            pm.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_tab_shelf(
        &mut self,
        pm: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        s: f32,
        alpha: f32,
        state: &mut AppState,
        pal: &Palette,
    ) {
        let a = |c: Color| c.with_alpha((c.a as f32 * alpha).round().clamp(0.0, 255.0) as u8);
        let gap = 8.0;
        let hw = (w - gap) * 0.5;

        // Left: Drag-and-Drop Shelf
        fill_rounded_rect(pm, (x * s).round(), (y * s).round(), (hw * s).round(), (h * s).round(), 16.0 * s, a(pal.surface));
        self.draw_text(pm, "Полка (Drag & Drop)", (x + 11.0) * s, (y + 8.0) * s, 10.2 * s, true, a(pal.text), (hw - 62.0) * s);
        if !state.shelf.is_empty() {
            fill_rounded_rect(pm, ((x + hw - 52.0) * s).round(), ((y + 6.0) * s).round(), (44.0 * s).round(), (16.0 * s).round(), 8.0 * s, a(pal.surface_alt));
            self.draw_text_centered(pm, "Очист.", (x + hw - 30.0) * s, (y + 8.8) * s, 8.6 * s, true, a(pal.danger));
            state.hit_zones.push(HitZone {
                rect: RectF::new(x + hw - 52.0, y + 6.0, 44.0, 16.0),
                action: Action::ClearShelf,
            });
        }

        if state.shelf.is_empty() {
            stroke_rounded_rect(pm, ((x + 10.0) * s).round(), ((y + 28.0) * s).round(), ((hw - 20.0) * s).round(), ((h - 38.0) * s).round(), 12.0 * s, (1.2 * s).max(1.0), a(pal.bg_border));
            draw_icon_file(pm, (x + hw * 0.5) * s, (y + h * 0.5 - 3.0) * s, 10.0 * s, a(pal.primary_soft));
            self.draw_text_centered(pm, "Перетащите файлы сюда", (x + hw * 0.5) * s, (y + h * 0.5 + 16.0) * s, 9.6 * s, false, a(pal.text_muted));
        } else {
            let mut ry = y + 27.0;
            let items: Vec<String> = state.shelf.iter().take(4).map(|it| it.display_name.clone()).collect();
            for (i, name) in items.iter().enumerate() {
                fill_rounded_rect(pm, ((x + 9.0) * s).round(), (ry * s).round(), ((hw - 18.0) * s).round(), (23.0 * s).round(), 10.0 * s, a(pal.surface_alt));
                self.draw_text(pm, &truncate_chars(name, 20), (x + 16.0) * s, (ry + 5.5) * s, 9.8 * s, false, a(pal.text), (hw - 56.0) * s);
                state.hit_zones.push(HitZone {
                    rect: RectF::new(x + 9.0, ry, hw - 44.0, 23.0),
                    action: Action::OpenShelfItem(i),
                });
                draw_icon_close(pm, (x + hw - 20.0) * s, (ry + 11.5) * s, 3.8 * s, a(pal.danger));
                state.hit_zones.push(HitZone {
                    rect: RectF::new(x + hw - 32.0, ry, 24.0, 23.0),
                    action: Action::RemoveShelfItem(i),
                });
                ry += 27.0;
            }
        }

        // Right: Clipboard History
        let rx = x + hw + gap;
        fill_rounded_rect(pm, (rx * s).round(), (y * s).round(), (hw * s).round(), (h * s).round(), 16.0 * s, a(pal.surface));
        self.draw_text(pm, "Буфер обмена", (rx + 11.0) * s, (y + 8.0) * s, 10.2 * s, true, a(pal.text), (hw - 62.0) * s);
        if !state.clipboard_history.is_empty() {
            fill_rounded_rect(pm, ((rx + hw - 52.0) * s).round(), ((y + 6.0) * s).round(), (44.0 * s).round(), (16.0 * s).round(), 8.0 * s, a(pal.surface_alt));
            self.draw_text_centered(pm, "Очист.", (rx + hw - 30.0) * s, (y + 8.8) * s, 8.6 * s, true, a(pal.danger));
            state.hit_zones.push(HitZone {
                rect: RectF::new(rx + hw - 52.0, y + 6.0, 44.0, 16.0),
                action: Action::ClearClipboardHistory,
            });
        }

        if state.clipboard_history.is_empty() {
            self.draw_text_centered(pm, "История пуста", (rx + hw * 0.5) * s, (y + h * 0.5 - 3.0) * s, 10.2 * s, false, a(pal.text_muted));
        } else {
            let mut ry = y + 27.0;
            let clips: Vec<String> = state.clipboard_history.iter().take(4).cloned().collect();
            for (i, clip) in clips.iter().enumerate() {
                fill_rounded_rect(pm, ((rx + 9.0) * s).round(), (ry * s).round(), ((hw - 18.0) * s).round(), (23.0 * s).round(), 10.0 * s, a(pal.surface_alt));
                let single = clip.replace(['\r', '\n'], " ");
                self.draw_text(pm, &truncate_chars(&single, 24), (rx + 16.0) * s, (ry + 5.5) * s, 9.6 * s, false, a(pal.text), (hw - 32.0) * s);
                state.hit_zones.push(HitZone {
                    rect: RectF::new(rx + 9.0, ry, hw - 18.0, 23.0),
                    action: Action::CopyClipItem(i),
                });
                ry += 27.0;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_tab_timer(
        &mut self,
        pm: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        s: f32,
        alpha: f32,
        state: &mut AppState,
        pal: &Palette,
    ) {
        let a = |c: Color| c.with_alpha((c.a as f32 * alpha).round().clamp(0.0, 255.0) as u8);
        let gap = 8.0;
        let lw = w * 0.58 - gap * 0.5;
        let rw = w - lw - gap;

        // Left: Countdown Timer
        fill_rounded_rect(pm, (x * s).round(), (y * s).round(), (lw * s).round(), (h * s).round(), 16.0 * s, a(pal.surface));
        self.draw_text(pm, "Таймер", (x + 12.0) * s, (y + 8.0) * s, 10.0 * s, true, a(pal.text_muted), 70.0 * s);

        let time_col = if state.timer.finished_flash > 0.1 { pal.primary } else { pal.text };
        self.draw_text(pm, &fmt_mmss(state.timer.remaining_secs), (x + 12.0) * s, (y + 22.0) * s, 21.0 * s, true, a(time_col), 160.0 * s);

        draw_wavy_progress(
            pm,
            (x + 12.0) * s,
            (y + 58.0) * s,
            (lw - 24.0) * s,
            state.timer.progress(),
            if state.timer.running { state.wave_phase } else { 0.0 },
            (if state.timer.running { 3.2 } else { 1.0 }) * s,
            s,
            a(pal.primary),
            a(pal.track),
        );

        let presets: [(&str, Action); 4] = [
            ("1м", Action::TimerPreset(60)),
            ("5м", Action::TimerPreset(300)),
            ("15м", Action::TimerPreset(900)),
            ("+1м", Action::TimerAddMinute),
        ];
        let pw = (lw - 24.0 - 15.0) / 4.0;
        let mut px = x + 12.0;
        let py = y + 76.0;
        for (lbl, act) in presets {
            fill_rounded_rect(pm, (px * s).round(), (py * s).round(), (pw * s).round(), (23.0 * s).round(), 11.5 * s, a(pal.surface_alt));
            self.draw_text_centered(pm, lbl, (px + pw * 0.5) * s, (py + 6.0) * s, 9.8 * s, true, a(pal.text));
            state.hit_zones.push(HitZone { rect: RectF::new(px, py, pw, 23.0), action: act });
            px += pw + 5.0;
        }

        let by = y + h - 34.0;
        let bw = (lw - 29.0) * 0.62;
        fill_rounded_rect(pm, ((x + 12.0) * s).round(), (by * s).round(), (bw * s).round(), (26.0 * s).round(), 13.0 * s, a(pal.primary));
        self.draw_text_centered(
            pm,
            if state.timer.running { "Пауза" } else { "Старт" },
            (x + 12.0 + bw * 0.5) * s,
            (by + 7.2) * s,
            10.6 * s,
            true,
            a(pal.on_primary),
        );
        state.hit_zones.push(HitZone { rect: RectF::new(x + 12.0, by, bw, 26.0), action: Action::TimerStartPause });

        let rbx = x + 17.0 + bw;
        let rbw = lw - 29.0 - bw;
        fill_rounded_rect(pm, (rbx * s).round(), (by * s).round(), (rbw * s).round(), (26.0 * s).round(), 13.0 * s, a(pal.surface_alt));
        self.draw_text_centered(pm, "Сброс", (rbx + rbw * 0.5) * s, (by + 7.2) * s, 10.2 * s, true, a(pal.text));
        state.hit_zones.push(HitZone { rect: RectF::new(rbx, by, rbw, 26.0), action: Action::TimerReset });

        // Right: Stopwatch
        let sx = x + lw + gap;
        fill_rounded_rect(pm, (sx * s).round(), (y * s).round(), (rw * s).round(), (h * s).round(), 16.0 * s, a(pal.surface));
        self.draw_text(pm, "Секундомер", (sx + 12.0) * s, (y + 8.0) * s, 10.0 * s, true, a(pal.text_muted), 110.0 * s);

        draw_scallop(
            pm,
            (sx + rw * 0.5) * s,
            (y + 62.0) * s,
            28.0 * s,
            0.12,
            10,
            if state.stopwatch.running { state.anim_time * 0.8 } else { 0.0 },
            a(pal.surface_alt),
        );
        self.draw_text_centered(
            pm,
            &fmt_stopwatch(state.stopwatch.elapsed_secs),
            (sx + rw * 0.5) * s,
            (y + 53.5) * s,
            15.5 * s,
            true,
            a(pal.text),
        );

        let sbw = (rw - 29.0) * 0.58;
        fill_rounded_rect(pm, ((sx + 12.0) * s).round(), (by * s).round(), (sbw * s).round(), (26.0 * s).round(), 13.0 * s, a(pal.primary));
        self.draw_text_centered(
            pm,
            if state.stopwatch.running { "Пауза" } else { "Старт" },
            (sx + 12.0 + sbw * 0.5) * s,
            (by + 7.2) * s,
            10.4 * s,
            true,
            a(pal.on_primary),
        );
        state.hit_zones.push(HitZone { rect: RectF::new(sx + 12.0, by, sbw, 26.0), action: Action::SwStartPause });

        let srx = sx + 17.0 + sbw;
        let srw = rw - 29.0 - sbw;
        fill_rounded_rect(pm, (srx * s).round(), (by * s).round(), (srw * s).round(), (26.0 * s).round(), 13.0 * s, a(pal.surface_alt));
        self.draw_text_centered(pm, "Сброс", (srx + srw * 0.5) * s, (by + 7.2) * s, 10.0 * s, true, a(pal.text));
        state.hit_zones.push(HitZone { rect: RectF::new(srx, by, srw, 26.0), action: Action::SwReset });
    }

    fn rasterize_cached(&mut self, ch: char, size_px: f32, bold: bool) -> Option<(Metrics, &[u8])> {
        let size_key = (size_px.max(4.0) * 4.0).round() as u32;
        let key = (ch, size_key, bold);
        if !self.glyph_cache.contains_key(&key) {
            let font = if bold {
                self.font_bold.as_ref()
            } else {
                self.font_reg.as_ref()
            }?;
            let (metrics, bitmap) = font.rasterize(ch, size_key as f32 * 0.25);
            if self.glyph_cache.len() >= 512 {
                self.glyph_cache.clear();
            }
            self.glyph_cache.insert(key, (metrics, bitmap));
        }
        self.glyph_cache
            .get(&key)
            .map(|(m, b)| (*m, b.as_slice()))
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(
        &mut self,
        pm: &mut Pixmap,
        text: &str,
        x: f32,
        y: f32,
        size: f32,
        bold: bool,
        color: Color,
        max_w: f32,
    ) {
        if color.a == 0 {
            return;
        }
        let mut pen_x = x.round();
        let start_x = pen_x;
        let baseline = (y + size * 0.90).round();
        let pm_w = pm.width() as i32;
        let pm_h = pm.height() as i32;
        let data = pm.data_mut();
        let data_len = data.len();

        for ch in text.chars() {
            let Some((metrics, bitmap)) = self.rasterize_cached(ch, size, bold) else {
                continue;
            };
            if pen_x - start_x + metrics.advance_width > max_w {
                break;
            }
            let gx = pen_x.round() as i32 + metrics.xmin;
            let gy = baseline as i32 - metrics.height as i32 - metrics.ymin;

            for row in 0..metrics.height {
                let dy = gy + row as i32;
                if dy < 0 || dy >= pm_h {
                    continue;
                }
                for col in 0..metrics.width {
                    let dx = gx + col as i32;
                    if dx < 0 || dx >= pm_w {
                        continue;
                    }
                    let b_idx = row * metrics.width + col;
                    if b_idx >= bitmap.len() {
                        continue;
                    }
                    let cov = bitmap[b_idx] as f32 / 255.0;
                    if cov <= 0.005 {
                        continue;
                    }
                    let sa = (color.a as f32 / 255.0) * cov;
                    let idx = ((dy * pm_w + dx) * 4) as usize;
                    if idx + 4 <= data_len {
                        blend_premul_pixel(&mut data[idx..idx + 4], color.r, color.g, color.b, sa);
                    }
                }
            }
            pen_x += metrics.advance_width;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text_centered(
        &mut self,
        pm: &mut Pixmap,
        text: &str,
        cx: f32,
        y: f32,
        size: f32,
        bold: bool,
        color: Color,
    ) {
        let mut total_w = 0.0f32;
        for ch in text.chars() {
            if let Some((metrics, _)) = self.rasterize_cached(ch, size, bold) {
                total_w += metrics.advance_width;
            }
        }
        self.draw_text(
            pm,
            text,
            (cx - total_w * 0.5).round(),
            y.round(),
            size,
            bold,
            color,
            total_w + 16.0,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text_right(
        &mut self,
        pm: &mut Pixmap,
        text: &str,
        right_x: f32,
        y: f32,
        size: f32,
        bold: bool,
        color: Color,
    ) {
        let mut total_w = 0.0f32;
        for ch in text.chars() {
            if let Some((metrics, _)) = self.rasterize_cached(ch, size, bold) {
                total_w += metrics.advance_width;
            }
        }
        self.draw_text(
            pm,
            text,
            (right_x - total_w).round(),
            y.round(),
            size,
            bold,
            color,
            total_w + 16.0,
        );
    }
}

fn blend_premul_pixel(dst: &mut [u8], sr: u8, sg: u8, sb: u8, sa: f32) {
    let inv = 1.0 - sa;
    let pr = (sr as f32) * sa;
    let pg = (sg as f32) * sa;
    let pb = (sb as f32) * sa;
    let da = dst[3] as f32 / 255.0;
    dst[0] = (pr + dst[0] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    dst[1] = (pg + dst[1] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    dst[2] = (pb + dst[2] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    dst[3] = ((sa + da * inv) * 255.0).round().clamp(0.0, 255.0) as u8;
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let k = r * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn fill_rounded_rect(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, color: Color) {
    if color.a == 0 {
        return;
    }
    if let Some(p) = rounded_rect_path(x, y, w, h, r) {
        let mut paint = Paint::default();
        paint.set_color(color.to_skia());
        paint.anti_alias = true;
        pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

#[allow(clippy::too_many_arguments)]
fn stroke_rounded_rect(
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    width: f32,
    color: Color,
) {
    if color.a == 0 {
        return;
    }
    if let Some(p) = rounded_rect_path(x, y, w, h, r) {
        let mut paint = Paint::default();
        paint.set_color(color.to_skia());
        paint.anti_alias = true;
        let stroke = Stroke {
            width,
            ..Default::default()
        };
        pm.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
    }
}

fn fill_circle(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, color: Color) {
    fill_rounded_rect(pm, cx - r, cy - r, r * 2.0, r * 2.0, r, color);
}

#[allow(clippy::too_many_arguments)]
fn draw_scallop(
    pm: &mut Pixmap,
    cx: f32,
    cy: f32,
    radius: f32,
    amp_ratio: f32,
    lobes: usize,
    rotation: f32,
    color: Color,
) {
    if color.a == 0 {
        return;
    }
    let steps = 64;
    let mut pb = PathBuilder::new();
    for i in 0..=steps {
        let theta = (i as f32 / steps as f32) * 2.0 * PI;
        let r = radius * (1.0 + amp_ratio * (lobes as f32 * theta).cos());
        let a = theta + rotation;
        let px = cx + r * a.cos();
        let py = cy + r * a.sin();
        if i == 0 {
            pb.move_to(px, py);
        } else {
            pb.line_to(px, py);
        }
    }
    pb.close();
    if let Some(p) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(color.to_skia());
        paint.anti_alias = true;
        pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
}


#[allow(clippy::too_many_arguments)]
fn draw_scallop_masked(
    pm: &mut Pixmap,
    cx: f32,
    cy: f32,
    radius: f32,
    amp_ratio: f32,
    lobes: usize,
    rotation: f32,
    color: Color,
    mask: &Mask,
) {
    if color.a == 0 {
        return;
    }
    let steps = 64;
    let mut pb = PathBuilder::new();
    for i in 0..=steps {
        let theta = (i as f32 / steps as f32) * 2.0 * PI;
        let r = radius * (1.0 + amp_ratio * (lobes as f32 * theta).cos());
        let a = theta + rotation;
        let px = cx + r * a.cos();
        let py = cy + r * a.sin();
        if i == 0 {
            pb.move_to(px, py);
        } else {
            pb.line_to(px, py);
        }
    }
    pb.close();
    if let Some(p) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(color.to_skia());
        paint.anti_alias = true;
        pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), Some(mask));
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_rotated_round_square_masked(
    pm: &mut Pixmap,
    cx: f32,
    cy: f32,
    half: f32,
    corner: f32,
    angle_rad: f32,
    color: Color,
    mask: &Mask,
) {
    if color.a == 0 {
        return;
    }
    if let Some(p) = rounded_rect_path(-half, -half, half * 2.0, half * 2.0, corner) {
        let mut paint = Paint::default();
        paint.set_color(color.to_skia());
        paint.anti_alias = true;
        let tf = Transform::from_rotate(angle_rad.to_degrees()).post_translate(cx, cy);
        pm.fill_path(&p, &paint, FillRule::Winding, tf, Some(mask));
    }
}

fn draw_sparkle_masked(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, color: Color, mask: &Mask) {
    if color.a == 0 {
        return;
    }
    let inner = r * 0.28;
    let mut pb = PathBuilder::new();
    pb.move_to(cx, cy - r);
    pb.quad_to(cx + inner, cy - inner, cx + r, cy);
    pb.quad_to(cx + inner, cy + inner, cx, cy + r);
    pb.quad_to(cx - inner, cy + inner, cx - r, cy);
    pb.quad_to(cx - inner, cy - inner, cx, cy - r);
    pb.close();
    if let Some(p) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(color.to_skia());
        paint.anti_alias = true;
        pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), Some(mask));
    }
}

fn draw_rotated_round_square(
    pm: &mut Pixmap,
    cx: f32,
    cy: f32,
    half: f32,
    corner: f32,
    angle_rad: f32,
    color: Color,
) {
    if color.a == 0 {
        return;
    }
    if let Some(p) = rounded_rect_path(-half, -half, half * 2.0, half * 2.0, corner) {
        let mut paint = Paint::default();
        paint.set_color(color.to_skia());
        paint.anti_alias = true;
        let tf = Transform::from_rotate(angle_rad.to_degrees()).post_translate(cx, cy);
        pm.fill_path(&p, &paint, FillRule::Winding, tf, None);
    }
}

fn draw_sparkle(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, color: Color) {
    if color.a == 0 {
        return;
    }
    let inner = r * 0.28;
    let mut pb = PathBuilder::new();
    pb.move_to(cx, cy - r);
    pb.quad_to(cx + inner, cy - inner, cx + r, cy);
    pb.quad_to(cx + inner, cy + inner, cx, cy + r);
    pb.quad_to(cx - inner, cy + inner, cx - r, cy);
    pb.quad_to(cx - inner, cy - inner, cx, cy - r);
    pb.close();
    if let Some(p) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(color.to_skia());
        paint.anti_alias = true;
        pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_wavy_progress(
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    progress: f32,
    phase: f32,
    amp: f32,
    s: f32,
    active_col: Color,
    track_col: Color,
) {
    let p = progress.clamp(0.0, 1.0);
    let active_w = w * p;

    if active_w < w - 3.0 * s {
        let mut pb = PathBuilder::new();
        pb.move_to(x + active_w + 3.0 * s, y);
        pb.line_to(x + w, y);
        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(track_col.to_skia());
            paint.anti_alias = true;
            let stroke = Stroke {
                width: (3.6 * s).max(2.0),
                line_cap: LineCap::Round,
                ..Default::default()
            };
            pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }

    if active_w > 2.5 * s {
        let mut pb = PathBuilder::new();
        let segs = ((active_w / (2.5 * s)).ceil() as usize).clamp(8, 240);
        for i in 0..=segs {
            let lx = (i as f32 / segs as f32) * active_w;
            let wy = y + ((lx / s) * 0.17 - phase).sin() * amp;
            if i == 0 {
                pb.move_to(x + lx, wy);
            } else {
                pb.line_to(x + lx, wy);
            }
        }
        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(active_col.to_skia());
            paint.anti_alias = true;
            let stroke = Stroke {
                width: (3.6 * s).max(2.0),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Default::default()
            };
            pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }

    fill_rounded_rect(pm, x + active_w - 2.0 * s, y - 7.0 * s, 4.0 * s, 14.0 * s, 2.0 * s, active_col);
}

fn draw_icon_play(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx - r * 0.65, cy - r * 0.85);
    pb.line_to(cx + r * 0.85, cy);
    pb.line_to(cx - r * 0.65, cy + r * 0.85);
    pb.close();
    if let Some(p) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(col.to_skia());
        paint.anti_alias = true;
        pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

fn draw_icon_pause(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    fill_rounded_rect(pm, cx - r * 0.68, cy - r * 0.82, r * 0.45, r * 1.64, r * 0.22, col);
    fill_rounded_rect(pm, cx + r * 0.23, cy - r * 0.82, r * 0.45, r * 1.64, r * 0.22, col);
}

fn draw_icon_next(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    draw_icon_play(pm, cx - r * 0.25, cy, r * 0.72, col);
    fill_rounded_rect(pm, cx + r * 0.45, cy - r * 0.68, r * 0.34, r * 1.36, r * 0.17, col);
}

fn draw_icon_prev(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx + r * 0.65, cy - r * 0.68);
    pb.line_to(cx - r * 0.35, cy);
    pb.line_to(cx + r * 0.65, cy + r * 0.68);
    pb.close();
    if let Some(p) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(col.to_skia());
        paint.anti_alias = true;
        pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
    fill_rounded_rect(pm, cx - r * 0.72, cy - r * 0.68, r * 0.34, r * 1.36, r * 0.17, col);
}

fn draw_icon_note(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    fill_circle(pm, cx - r * 0.32, cy + r * 0.45, r * 0.38, col);
    fill_rounded_rect(pm, cx - r * 0.05, cy - r * 0.72, r * 0.24, r * 1.18, r * 0.12, col);
    fill_rounded_rect(pm, cx - r * 0.05, cy - r * 0.72, r * 0.68, r * 0.26, r * 0.12, col);
}

fn draw_icon_wifi(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    let stroke = Stroke {
        width: (r * 0.25).max(1.2),
        line_cap: LineCap::Round,
        ..Default::default()
    };
    let mut paint = Paint::default();
    paint.set_color(col.to_skia());
    paint.anti_alias = true;
    for scale in [0.55f32, 0.95f32] {
        let rr = r * scale;
        let mut pb = PathBuilder::new();
        pb.move_to(cx - rr, cy + r * 0.15 - rr * 0.35);
        pb.quad_to(cx, cy - rr * 1.05, cx + rr, cy + r * 0.15 - rr * 0.35);
        if let Some(p) = pb.finish() {
            pm.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
        }
    }
    fill_circle(pm, cx, cy + r * 0.45, r * 0.24, col);
}

fn draw_icon_bt(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx - r * 0.45, cy - r * 0.4);
    pb.line_to(cx + r * 0.48, cy + r * 0.42);
    pb.line_to(cx, cy + r * 0.92);
    pb.line_to(cx, cy - r * 0.92);
    pb.line_to(cx + r * 0.48, cy - r * 0.42);
    pb.line_to(cx - r * 0.45, cy + r * 0.4);
    if let Some(p) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(col.to_skia());
        paint.anti_alias = true;
        let stroke = Stroke {
            width: (r * 0.24).max(1.2),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        pm.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
    }
}

fn draw_icon_speaker(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color, muted: bool) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx - r * 0.8, cy - r * 0.35);
    pb.line_to(cx - r * 0.35, cy - r * 0.35);
    pb.line_to(cx + r * 0.18, cy - r * 0.8);
    pb.line_to(cx + r * 0.18, cy + r * 0.8);
    pb.line_to(cx - r * 0.35, cy + r * 0.35);
    pb.line_to(cx - r * 0.8, cy + r * 0.35);
    pb.close();
    if let Some(p) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(col.to_skia());
        paint.anti_alias = true;
        pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
    let stroke = Stroke {
        width: (r * 0.24).max(1.2),
        line_cap: LineCap::Round,
        ..Default::default()
    };
    let mut paint = Paint::default();
    paint.set_color(col.to_skia());
    paint.anti_alias = true;
    if muted {
        let mut pb = PathBuilder::new();
        pb.move_to(cx + r * 0.4, cy - r * 0.38);
        pb.line_to(cx + r * 0.95, cy + r * 0.38);
        pb.move_to(cx + r * 0.95, cy - r * 0.38);
        pb.line_to(cx + r * 0.4, cy + r * 0.38);
        if let Some(p) = pb.finish() {
            pm.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
        }
    } else {
        let mut pb = PathBuilder::new();
        pb.move_to(cx + r * 0.48, cy - r * 0.45);
        pb.quad_to(cx + r * 0.95, cy, cx + r * 0.48, cy + r * 0.45);
        if let Some(p) = pb.finish() {
            pm.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
        }
    }
}

fn draw_icon_sun(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    fill_circle(pm, cx, cy, r * 0.46, col);
    let mut pb = PathBuilder::new();
    for i in 0..8 {
        let a = (i as f32) * PI * 0.25;
        pb.move_to(cx + a.cos() * r * 0.72, cy + a.sin() * r * 0.72);
        pb.line_to(cx + a.cos() * r * 1.0, cy + a.sin() * r * 1.0);
    }
    if let Some(p) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(col.to_skia());
        paint.anti_alias = true;
        let stroke = Stroke {
            width: (r * 0.24).max(1.2),
            line_cap: LineCap::Round,
            ..Default::default()
        };
        pm.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
    }
}

fn draw_icon_bolt(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx + r * 0.15, cy - r);
    pb.line_to(cx - r * 0.65, cy + r * 0.08);
    pb.line_to(cx + r * 0.05, cy + r * 0.08);
    pb.line_to(cx - r * 0.15, cy + r);
    pb.line_to(cx + r * 0.65, cy - r * 0.08);
    pb.line_to(cx - r * 0.05, cy - r * 0.08);
    pb.close();
    if let Some(p) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(col.to_skia());
        paint.anti_alias = true;
        pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

fn draw_icon_file(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    stroke_rounded_rect(pm, cx - r * 0.65, cy - r * 0.85, r * 1.3, r * 1.7, r * 0.25, (r * 0.18).max(1.2), col);
    fill_rounded_rect(pm, cx - r * 0.35, cy - r * 0.25, r * 0.7, (r * 0.18).max(1.2), 1.0, col);
    fill_rounded_rect(pm, cx - r * 0.35, cy + r * 0.15, r * 0.7, (r * 0.18).max(1.2), 1.0, col);
}

fn draw_icon_close(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx - r, cy - r);
    pb.line_to(cx + r, cy + r);
    pb.move_to(cx + r, cy - r);
    pb.line_to(cx - r, cy + r);
    if let Some(p) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(col.to_skia());
        paint.anti_alias = true;
        let stroke = Stroke {
            width: (r * 0.45).max(1.2),
            line_cap: LineCap::Round,
            ..Default::default()
        };
        pm.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn fmt_mmss(secs: f32) -> String {
    let s = secs.ceil().max(0.0) as u64;
    format!("{:02}:{:02}", s / 60, s % 60)
}

fn fmt_stopwatch(secs: f32) -> String {
    let total_ds = (secs.max(0.0) * 10.0) as u64;
    let ds = total_ds % 10;
    let total_s = total_ds / 10;
    format!("{:02}:{:02}.{}", total_s / 60, total_s % 60, ds)
}
