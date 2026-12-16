use crate::komet::{
    audio::AppVolume,
    data::{
        Appearance, ColorTheme, Config, METEOR_DURATION_LIMITS, METEOR_SPEED_LIMITS, Material,
        TINT_OPACITY_LIMITS,
    },
    geometry::rounding,
    platform::Theme,
    render::{Color, Font, Frame, Rect, rect, rgba},
    shell::AppAction,
    strings,
};

pub const ROW: f32 = 46.0;
pub const DETAILS_ROW: f32 = 45.0;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Search,
    Appearance,
    Volume,
    Power,
    Lock,
    Restart,
    Shutdown,
    Cancel,
    Confirm,
    Mode,
    ColorTheme,
    Width,
    Input,
    Radius,
    Opacity,
    Blur,
    Rim,
    Beam,
    MeteorSpeed,
    MeteorDuration,
    ShowClock,
    Autostart,
    Admin,
    Mute,
    Level,
    MixerLevel(u64),
    MixerMute(u64),
    App(usize),
    AppDetails(usize),
    AppCommand(AppAction),
    WebSearch,
}
pub const SETTINGS_ROWS: [Action; 14] = [
    Action::Mode,
    Action::ColorTheme,
    Action::Width,
    Action::Input,
    Action::Radius,
    Action::Opacity,
    Action::Blur,
    Action::Rim,
    Action::Beam,
    Action::MeteorSpeed,
    Action::MeteorDuration,
    Action::ShowClock,
    Action::Autostart,
    Action::Admin,
];
impl Action {
    pub fn limits(self) -> Option<(u32, u32)> {
        match self {
            Self::Width => Some((380, 1000)),
            Self::Input => Some((48, 80)),
            Self::Opacity => Some(TINT_OPACITY_LIMITS),
            Self::MeteorSpeed => Some(METEOR_SPEED_LIMITS),
            Self::MeteorDuration => Some(METEOR_DURATION_LIMITS),
            Self::Radius | Self::Blur | Self::Rim | Self::Level | Self::MixerLevel(_) => {
                Some((0, 100))
            }
            _ => None,
        }
    }
    pub fn label(self, cfg: &Config) -> &'static str {
        cfg.text(match self {
            Self::Search => strings::SEARCH,
            Self::Appearance => strings::APPEARANCE,
            Self::Volume | Self::Level => strings::VOLUME,
            Self::Power => strings::POWER,
            Self::Lock => strings::LOCK,
            Self::Restart => strings::RESTART,
            Self::Shutdown => strings::SHUTDOWN,
            Self::Cancel => strings::CANCEL,
            Self::Mode => strings::GLASS,
            Self::ColorTheme => strings::COLOR_THEME,
            Self::Width => strings::WIDTH,
            Self::Input => strings::INPUT_SIZE,
            Self::Radius => strings::RADIUS,
            Self::Opacity => strings::OPACITY,
            Self::Blur => strings::BLUR,
            Self::Rim => strings::RIM,
            Self::Beam => strings::METEORS,
            Self::MeteorSpeed => strings::METEOR_SPEED,
            Self::MeteorDuration => strings::METEOR_DURATION,
            Self::ShowClock => strings::SHOW_CLOCK,
            Self::Autostart => strings::AUTOSTART,
            Self::Admin => strings::ADMIN,
            Self::Mute | Self::MixerMute(_) => strings::MUTE,
            Self::AppDetails(_) => strings::APP_DETAILS,
            Self::AppCommand(AppAction::RunAsAdmin) => strings::ADMIN_SHORT,
            Self::AppCommand(AppAction::OpenLocation) => strings::LOCATION_SHORT,
            Self::AppCommand(AppAction::Uninstall) => strings::UNINSTALL,
            _ => return "",
        })
    }

    pub fn mixer_id(self) -> Option<u64> {
        match self {
            Self::MixerLevel(id) | Self::MixerMute(id) => Some(id),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Search,
    Settings,
    Volume,
    Power,
    Confirm(Action),
}

pub struct Layout {
    pub width: f32,
    pub bar: f32,
    pub height: f32,
    pub clock: Option<Rect>,
    pub mixer_empty: Option<Rect>,
    pub controls: Vec<(Action, Rect)>,
}
impl Layout {
    pub fn make(
        width: f32,
        prefs: &Appearance,
        panel: Panel,
        hits: &[usize],
        apps: &[crate::komet::data::App],
        details: Option<usize>,
        web_search: bool,
        power: f32,
        settings_scroll: f32,
        mixer: Option<&[AppVolume]>,
    ) -> Self {
        let bar = prefs.input_size as f32;
        let mut controls = Vec::with_capacity(20);
        let size = (bar * 0.57).min(38.0);
        let y = (bar - size) / 2.0;
        let gap = 5.0;
        let step = size + gap;
        let power_x = width - 12.0 - size;
        let appearance_x = power_x - step - step * 3.0 * power;
        let volume_x = appearance_x - step;
        let clock_width = 88.0;
        let search_right = volume_x - 9.0;
        let clock = (prefs.show_clock && search_right - clock_width - 8.0 >= 118.0).then(|| {
            rect(
                search_right - clock_width,
                (bar - 40.0) / 2.0,
                clock_width,
                40.0,
            )
        });
        let search_right = clock.map_or(search_right, |area| area.left - 8.0);
        controls.push((
            Action::Search,
            rect(13.0, 8.0, (search_right - 13.0).max(30.0), bar - 16.0),
        ));
        controls.push((Action::Volume, rect(volume_x, y, size, size)));
        controls.push((Action::Appearance, rect(appearance_x, y, size, size)));
        if power > 0.001 {
            for (distance, action) in [
                (3.0, Action::Lock),
                (2.0, Action::Restart),
                (1.0, Action::Shutdown),
            ] {
                let x = power_x - distance * step * power;
                controls.push((action, rect(x, y, size, size)));
            }
        }
        controls.push((Action::Power, rect(power_x, y, size, size)));
        let mut mixer_empty = None;
        let height = match panel {
            Panel::Search if web_search => {
                controls.push((
                    Action::WebSearch,
                    rect(10.0, bar + 3.0, width - 20.0, ROW - 3.0),
                ));
                bar + 9.0 + ROW
            }
            Panel::Search if !hits.is_empty() => {
                let mut y = bar + 3.0 - settings_scroll;
                for (i, &index) in hits.iter().enumerate() {
                    let app = &apps[index];
                    controls.push((Action::App(i), rect(10.0, y, width - 20.0, ROW - 3.0)));
                    if app.is_page() {
                        y += ROW;
                        continue;
                    }
                    controls.push((
                        Action::AppDetails(i),
                        rect(width - 47.0, y + (ROW - 3.0 - 30.0) / 2.0, 30.0, 30.0),
                    ));
                    y += ROW;
                    if details == Some(i) {
                        let count = if app.builtin { 2 } else { 3 };
                        let button_width = (width - 24.0) / count as f32 - 8.0;
                        for (index, command) in [
                            AppAction::RunAsAdmin,
                            AppAction::OpenLocation,
                            AppAction::Uninstall,
                        ]
                        .into_iter()
                        .take(count)
                        .enumerate()
                        {
                            let x = 16.0 + index as f32 * (button_width + 8.0);
                            controls.push((
                                Action::AppCommand(command),
                                rect(x, y + 3.0, button_width, 33.0),
                            ));
                        }
                        y += DETAILS_ROW;
                    }
                }
                y + settings_scroll + 6.0
            }
            Panel::Settings => {
                let left = 20.0;
                let row_step = 41.0;
                let start = bar + 7.0;
                let mut y = start - settings_scroll;
                for action in SETTINGS_ROWS {
                    if !prefs.shine
                        && matches!(action, Action::MeteorSpeed | Action::MeteorDuration)
                    {
                        continue;
                    }
                    controls.push((action, rect(left, y, width - left * 2.0, 34.0)));
                    y += row_step;
                }
                y + settings_scroll
            }
            Panel::Volume => {
                let top = bar + 8.0 - settings_scroll;
                controls.push((Action::Mute, rect(15.0, top, 34.0, 34.0)));
                controls.push((Action::Level, rect(55.0, top, width - 70.0, 34.0)));
                let mut height = bar + 52.0;
                if let Some(apps) = mixer {
                    if apps.is_empty() {
                        mixer_empty =
                            Some(rect(20.0, height - settings_scroll, width - 40.0, 29.0));
                        height += 36.0;
                    }
                    for app in apps {
                        let y = height - settings_scroll;
                        controls.push((
                            Action::MixerLevel(app.id),
                            rect(15.0, y, width - 70.0, 34.0),
                        ));
                        controls
                            .push((Action::MixerMute(app.id), rect(width - 49.0, y, 34.0, 34.0)));
                        height += 40.0;
                    }
                }
                height
            }
            Panel::Confirm(_) => {
                let wide = width.min(520.0) * 0.39;
                controls.push((
                    Action::Cancel,
                    rect(width - 2.0 * wide - 18.0, bar + 8.0, wide, 34.0),
                ));
                controls.push((
                    Action::Confirm,
                    rect(width - wide - 12.0, bar + 8.0, wide, 34.0),
                ));
                bar + 52.0
            }
            _ => bar,
        };
        Self {
            width,
            bar,
            height,
            clock,
            mixer_empty,
            controls,
        }
    }
    pub fn area(&self, action: Action) -> Option<Rect> {
        self.controls
            .iter()
            .find_map(|&(item, area)| (item == action).then_some(area))
    }
    pub fn hit(&self, x: f32, y: f32) -> Option<Action> {
        self.controls.iter().rev().find_map(|&(a, r)| {
            ((y >= self.bar || self.is_header(a))
                && x >= r.left
                && x < r.right
                && y >= r.top
                && y < r.bottom)
                .then_some(a)
        })
    }
    pub fn is_header(&self, action: Action) -> bool {
        matches!(
            action,
            Action::Search
                | Action::Appearance
                | Action::Volume
                | Action::Power
                | Action::Lock
                | Action::Restart
                | Action::Shutdown
        )
    }
}
pub struct Palette {
    pub base: Color,
    pub ink: Color,
    pub hint: Color,
    pub edge: Color,
    pub hover: Color,
    pub select: Color,
    pub selected_ink: Color,
    pub focus_outline: Option<Color>,
    pub well: Color,
    pub well_edge: Color,
    pub accent: Color,
}
impl Palette {
    pub fn new(theme: &Theme, pref: &Appearance, has_backdrop: bool) -> Self {
        if let Some(colors) = theme.contrast {
            let color =
                |value: u32| rgba(value as u8, (value >> 8) as u8, (value >> 16) as u8, 1.0);
            let background = color(colors.window);
            let ink = color(colors.text);
            return Self {
                base: background,
                ink,
                hint: ink,
                edge: ink,
                hover: background,
                select: color(colors.selection),
                selected_ink: color(colors.selection_text),
                focus_outline: Some(ink),
                well: background,
                well_edge: ink,
                accent: ink,
            };
        }
        let glass = pref.material == Material::Glass;
        let alpha = if theme.transparency {
            tint_opacity(pref, has_backdrop)
        } else {
            1.0
        };
        let edge = pref.rim as f32 / 100.0;
        let light = pref.color_theme.is_light(theme.light);
        match pref.color_theme {
            ColorTheme::MaterialUI => {
                return Self {
                    base: rgba(255, 247, 255, alpha),
                    ink: rgba(32, 26, 44, 1.0),
                    hint: rgba(83, 73, 98, 1.0),
                    edge: rgba(103, 80, 164, edge * 0.42),
                    hover: rgba(109, 76, 177, 0.16),
                    select: rgba(217, 197, 255, 0.94),
                    selected_ink: rgba(44, 14, 88, 1.0),
                    focus_outline: None,
                    well: rgba(236, 228, 247, if glass { 0.63 } else { 0.90 }),
                    well_edge: rgba(103, 80, 164, 0.14),
                    accent: rgba(96, 62, 165, 1.0),
                };
            }
            ColorTheme::Coder => {
                return Self {
                    base: rgba(9, 17, 28, alpha),
                    ink: rgba(224, 241, 249, 1.0),
                    hint: rgba(158, 184, 203, 1.0),
                    edge: rgba(85, 243, 179, edge * 0.60),
                    hover: rgba(107, 184, 251, 0.16),
                    select: rgba(14, 86, 78, 0.86),
                    selected_ink: rgba(183, 255, 225, 1.0),
                    focus_outline: None,
                    well: rgba(4, 12, 23, if glass { 0.42 } else { 0.65 }),
                    well_edge: rgba(119, 227, 201, 0.29),
                    accent: rgba(91, 245, 178, 1.0),
                };
            }
            ColorTheme::GayMode => {
                return Self {
                    base: rgba(31, 16, 48, alpha),
                    ink: rgba(255, 246, 254, 1.0),
                    hint: rgba(226, 203, 244, 1.0),
                    edge: rgba(255, 178, 239, edge * 0.48),
                    hover: rgba(222, 164, 255, 0.18),
                    select: rgba(153, 62, 164, 0.68),
                    selected_ink: rgba(255, 255, 255, 1.0),
                    focus_outline: None,
                    well: rgba(33, 12, 56, if glass { 0.44 } else { 0.55 }),
                    well_edge: rgba(255, 183, 242, 0.29),
                    accent: rgba(255, 161, 219, 1.0),
                };
            }
            _ => {}
        }
        if pref.color_theme == ColorTheme::Pixel {
            let (base, ink, hint, well, accent, select) = if light {
                (
                    rgba(247, 245, 255, alpha),
                    rgba(28, 27, 38, 1.0),
                    rgba(73, 70, 87, 1.0),
                    rgba(225, 221, 247, 0.75),
                    rgba(83, 73, 151, 1.0),
                    rgba(208, 198, 255, 0.8),
                )
            } else {
                (
                    rgba(28, 27, 38, alpha),
                    rgba(233, 228, 249, 1.0),
                    rgba(195, 189, 219, 1.0),
                    rgba(59, 53, 83, 0.71),
                    rgba(202, 191, 255, 1.0),
                    rgba(92, 79, 161, 0.76),
                )
            };
            return Self {
                base,
                ink,
                hint,
                edge: rgba(225, 216, 255, edge * 0.05),
                hover: well,
                select,
                selected_ink: ink,
                focus_outline: None,
                well,
                well_edge: rgba(183, 169, 223, 0.13),
                accent,
            };
        }
        if light {
            let ink = rgba(28, 32, 41, 1.0);
            Self {
                base: match pref.color_theme {
                    ColorTheme::Light => rgba(251, 251, 251, alpha),
                    ColorTheme::Linen => rgba(239, 231, 214, alpha),
                    _ => rgba(244, 246, 250, alpha),
                },
                ink,
                hint: rgba(74, 81, 96, 1.0),
                edge: rgba(255, 255, 255, edge * 0.05),
                hover: rgba(42, 63, 89, 0.09),
                select: rgba(61, 115, 191, 0.16),
                selected_ink: ink,
                focus_outline: None,
                well: rgba(255, 255, 255, if glass { 0.23 } else { 0.36 }),
                well_edge: if glass {
                    rgba(255, 255, 255, 0.37)
                } else {
                    rgba(42, 63, 89, 0.09)
                },
                accent: rgba(51, 97, 158, 1.0),
            }
        } else {
            let ink = rgba(243, 246, 253, 1.0);
            Self {
                base: match pref.color_theme {
                    ColorTheme::Dark => rgba(13, 15, 18, alpha),
                    ColorTheme::Graphite => rgba(25, 26, 28, alpha),
                    _ if glass => rgba(24, 25, 30, alpha),
                    _ => rgba(19, 23, 32, alpha),
                },
                ink,
                hint: rgba(175, 187, 207, 1.0),
                edge: rgba(222, 233, 255, edge * 0.05),
                hover: rgba(218, 232, 255, 0.095),
                select: rgba(133, 180, 251, 0.20),
                selected_ink: ink,
                focus_outline: None,
                well: rgba(236, 244, 255, if glass { 0.085 } else { 0.05 }),
                well_edge: rgba(230, 237, 255, if glass { 0.14 } else { 0.095 }),
                accent: rgba(157, 198, 255, 1.0),
            }
        }
    }
}

fn tint_opacity(pref: &Appearance, has_backdrop: bool) -> f32 {
    let opacity = pref.opacity as f32 / 100.0;
    let floor = match pref.color_theme {
        ColorTheme::Pixel | ColorTheme::Coder | ColorTheme::GayMode => 0.81,
        ColorTheme::MaterialUI => 0.78,
        ColorTheme::Graphite | ColorTheme::Linen => 0.75,
        _ => 0.0,
    };
    let (base, range): (f32, f32) = if !has_backdrop {
        (0.80, 0.19)
    } else if pref.material == Material::Glass {
        (0.46, 0.19)
    } else {
        (0.75, 0.16)
    };
    // Preserve tint control in themes that need a more opaque base.
    let minimum = base.max(floor);
    minimum + opacity * range * (1.0 - minimum) / (1.0 - base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_themes_keep_their_palette_when_windows_changes() {
        for (color_theme, light) in [
            (ColorTheme::Light, true),
            (ColorTheme::Dark, false),
            (ColorTheme::MaterialUI, true),
            (ColorTheme::Coder, false),
            (ColorTheme::GayMode, false),
        ] {
            let pref = Appearance {
                color_theme,
                ..Appearance::default()
            };
            let saved = serde_json::to_vec(&pref).unwrap();
            let reloaded: Appearance = serde_json::from_slice(&saved).unwrap();
            assert_eq!(reloaded.color_theme, color_theme);
            for system_light in [true, false] {
                let theme = Theme {
                    light: system_light,
                    contrast: None,
                    transparency: true,
                    motion: true,
                };
                let palette = Palette::new(&theme, &reloaded, true);
                assert_eq!(palette.base.r > palette.ink.r, light);
                assert_eq!(color_theme.is_light(system_light), light);
            }
        }
    }

    #[test]
    fn tint_does_not_change_with_blur_radius() {
        let theme = Theme {
            light: false,
            contrast: None,
            transparency: true,
            motion: true,
        };
        for material in [Material::Standard, Material::Glass] {
            for color_theme in ColorTheme::ALL {
                let least_tint = Appearance {
                    material,
                    color_theme,
                    opacity: 5,
                    ..Appearance::default()
                };
                let most_tint = Appearance {
                    opacity: 100,
                    ..least_tint.clone()
                };
                assert!(tint_opacity(&least_tint, true) < tint_opacity(&most_tint, true));
                for opacity in [5, 42, 100] {
                    let mut pref = Appearance {
                        material,
                        color_theme,
                        opacity,
                        blur: 0,
                        ..Appearance::default()
                    };
                    let alpha = Palette::new(&theme, &pref, true).base.a;
                    for percent in [1, 25, 50, 75, 100] {
                        pref.blur = percent;
                        assert_eq!(Palette::new(&theme, &pref, true).base.a, alpha);
                    }
                }
            }
        }
    }
}

pub fn icon(action: Action, panel: Panel, muted: bool) -> Option<&'static str> {
    Some(match action {
        Action::Appearance => "\u{e713}",
        Action::Volume | Action::Mute | Action::MixerMute(_) => {
            if muted {
                "\u{e74f}"
            } else {
                "\u{e767}"
            }
        }
        Action::Power => {
            if matches!(panel, Panel::Power | Panel::Confirm(_)) {
                "\u{e711}"
            } else {
                "\u{e7e8}"
            }
        }
        Action::Lock => "\u{e72e}",
        Action::Restart => "\u{e777}",
        Action::Shutdown => "\u{e7e8}",
        _ => return None,
    })
}
pub fn slider(f: &Frame<'_>, area: Rect, radius: f32, fraction: f32, p: &Palette) {
    let y = (area.top + area.bottom) / 2.0;
    let x = area.left + 6.0;
    let width = area.right - x - 6.0;
    let fill = width * fraction.clamp(0.0, 1.0);
    let track_round = radius.min(1.5);
    f.rounded(
        rect(x, y - 1.5, width, 3.0),
        track_round,
        p.hover,
        p.focus_outline,
    );
    if fill > 0.0 {
        f.rounded(rect(x, y - 1.5, fill, 3.0), track_round, p.accent, None);
    }
    f.rounded(
        rect(x + fill - 5.0, y - 5.0, 10.0, 10.0),
        radius.min(5.0),
        p.ink,
        p.focus_outline.map(|_| p.base),
    );
}
pub fn slider_area(area: Rect, action: Action) -> Rect {
    if action == Action::Level {
        return rect(
            area.left,
            area.top,
            area.right - area.left - 64.0,
            area.bottom - area.top,
        );
    }
    if matches!(action, Action::MixerLevel(_)) {
        let width = area.right - area.left;
        return rect(
            area.left + width * 0.46,
            area.top,
            (width * 0.54 - 50.0).max(13.0),
            area.bottom - area.top,
        );
    }
    rect(
        area.left + (area.right - area.left) * 0.46,
        area.top,
        (area.right - area.left) * 0.39,
        area.bottom - area.top,
    )
}
pub fn button(
    f: &Frame<'_>,
    area: Rect,
    label: &str,
    active: bool,
    hover: bool,
    percent: f32,
    p: &Palette,
    symbol: bool,
) {
    let w = area.right - area.left;
    let h = area.bottom - area.top;
    let r = rounding(w, h, percent);
    if active || hover {
        let ink = if active { p.selected_ink } else { p.ink };
        let outline = p.focus_outline.map(|_| ink);
        f.rounded(area, r, if active { p.select } else { p.hover }, outline);
    }
    f.text_center(
        label,
        area,
        if symbol { Font::Symbol } else { Font::Body },
        if active { p.selected_ink } else { p.ink },
    );
}
pub fn decoration(
    f: &mut Frame<'_>,
    bounds: Rect,
    radius: f32,
    palette: &Palette,
    pref: &Appearance,
    theme: &Theme,
) {
    let width = bounds.right - bounds.left;
    let height = bounds.bottom - bounds.top;
    let (rim, rim_radius) = border_rim(bounds, radius);
    f.rounded(bounds, radius, palette.base, None);
    let inner = rect(1.0, 1.0, width - 2.0, height - 2.0);
    let inner_radius = (radius - 1.0).max(0.0);
    if pref.material == Material::Glass && theme.transparency {
        let tint = if pref.color_theme.is_light(theme.light) {
            rgba(255, 255, 255, 0.09)
        } else {
            rgba(232, 239, 255, 0.055)
        };
        f.reflection(inner, inner_radius, tint, false);
        f.reflection(rim, rim_radius, palette.edge, true);
    } else {
        f.rounded(rim, rim_radius, rgba(0, 0, 0, 0.0), Some(palette.edge));
    }
    if pref.color_theme == ColorTheme::GayMode && theme.contrast.is_none() {
        f.pride_rim(inner, inner_radius, pref.rim as f32 / 100.0);
    }
}

pub fn border_rim(bounds: Rect, radius: f32) -> (Rect, f32) {
    let inset = 0.5;
    let rim = Rect {
        left: bounds.left + inset,
        top: bounds.top + inset,
        right: bounds.right - inset,
        bottom: bounds.bottom - inset,
    };
    (rim, (radius - inset).max(0.0))
}

#[cfg(test)]
mod layout_tests {
    use super::*;
    #[test]
    fn scrolling_reaches_the_last_settings_row_and_keeps_the_header_fixed() {
        let prefs = Appearance::default();
        let layout = |scroll| {
            Layout::make(
                535.0,
                &prefs,
                Panel::Settings,
                &[],
                &[],
                None,
                false,
                0.0,
                scroll,
                None,
            )
        };
        let first = layout(0.0);
        for (bottom, work, dpi) in [(768, 720, 1.0), (1080, 1008, 1.5), (1080, 984, 2.0)] {
            let (_, height) = crate::komet::geometry::viewport(0, bottom, work, dpi, first.bar);
            let last = layout(first.height - height);
            assert_eq!(first.area(Action::Search), last.area(Action::Search));
            assert!(first.area(Action::Admin).unwrap().top > height);
            for action in [Action::Autostart, Action::Admin] {
                let row = last.area(action).unwrap();
                assert!(row.top >= last.bar && row.bottom <= height);
                assert_eq!(last.hit(100.0, row.top + 12.0), Some(action));
            }
            assert_eq!(last.hit(100.0, 25.0), Some(Action::Search));
        }
    }

    #[test]
    fn optional_controls_collapse() {
        let mut prefs = Appearance::default();
        let mut apps = [crate::komet::data::App {
            id: "test".into(),
            name: "Test".into(),
            key: "test".into(),
            builtin: true,
        }];
        let layout = |p: &Appearance, panel, apps: &[crate::komet::data::App]| {
            Layout::make(650.0, p, panel, &[0], apps, Some(0), false, 0.0, 0.0, None)
        };
        prefs.shine = true;
        let full = layout(&prefs, Panel::Settings, &apps);
        prefs.shine = false;
        let reduced = layout(&prefs, Panel::Settings, &apps);
        assert_eq!(full.height - reduced.height, 82.0);
        for a in [Action::MeteorSpeed, Action::MeteorDuration] {
            assert!(full.area(a).is_some() && reduced.area(a).is_none());
        }
        let uninstall = Action::AppCommand(AppAction::Uninstall);
        assert!(
            layout(&prefs, Panel::Search, &apps)
                .area(uninstall)
                .is_none()
        );
        apps[0].builtin = false;
        assert!(
            layout(&prefs, Panel::Search, &apps)
                .area(uninstall)
                .is_some()
        );
    }
}
