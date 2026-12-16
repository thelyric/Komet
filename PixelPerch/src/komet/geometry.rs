pub const DEFAULT_METEOR_DURATION_MS: u32 = 1300;

// Preserve the normal launch position while reserving the taskbar and a 10 DIP gap.
pub fn viewport(top: i32, bottom: i32, work_bottom: i32, dpi: f32, bar: f32) -> (i32, f32) {
    let desired = top + ((bottom - top) as f32 * 0.30).round() as i32;
    let limit = work_bottom.min(bottom) - (10.0 * dpi).ceil() as i32;
    let y = desired
        .min(limit - ((bar + 48.0) * dpi).ceil() as i32)
        .max(top);
    (y, ((limit - y) as f32 / dpi).max(bar))
}

#[derive(Clone, Copy)]
pub struct Border {
    width: f32,
    height: f32,
    radius: f32,
}
impl Border {
    pub fn new(width: f32, height: f32, radius: f32) -> Self {
        Self {
            width,
            height,
            radius: radius.clamp(0.0, width.min(height) / 2.0),
        }
    }
    pub fn length(self) -> f32 {
        2.0 * (self.width + self.height - 4.0 * self.radius) + std::f32::consts::TAU * self.radius
    }
    // Start at the end of the top-left curve and walk clockwise in logical pixels.
    pub fn point(self, distance: f32) -> (f32, f32) {
        let Self {
            width: w,
            height: h,
            radius: r,
        } = self;
        let mut distance = distance.rem_euclid(self.length());
        let quarter = std::f32::consts::FRAC_PI_2;
        let arc = quarter * r;
        for side in 0..4 {
            let straight = if side % 2 == 0 {
                w - 2.0 * r
            } else {
                h - 2.0 * r
            };
            if distance <= straight {
                return match side {
                    0 => (r + distance, 0.0),
                    1 => (w, r + distance),
                    2 => (w - r - distance, h),
                    _ => (0.0, h - r - distance),
                };
            }
            distance -= straight;
            if distance < arc {
                let center = [(w - r, r), (w - r, h - r), (r, h - r), (r, r)][side];
                let angle = (side as f32 - 1.0) * quarter + distance / r;
                return (center.0 + r * angle.cos(), center.1 + r * angle.sin());
            }
            distance -= arc;
        }
        (r, 0.0)
    }
}
pub fn rounding(width: f32, height: f32, percent: f32) -> f32 {
    width.min(height) * percent.clamp(0.0, 100.0) / 200.0
}
#[derive(Clone, Copy)]
pub struct MeteorFrame {
    pub distance_fraction: f32,
    pub opacity: f32,
}

pub fn meteors(elapsed: f32, speed: u32, duration_ms: u32) -> Option<MeteorFrame> {
    let duration = duration_ms as f32 / 1000.0;
    if !(0.0..duration).contains(&elapsed) {
        return None;
    }
    let default_seconds = DEFAULT_METEOR_DURATION_MS as f32 / 1000.0;
    let speed = speed as f32 / 100.0;
    Some(MeteorFrame {
        distance_fraction: 0.14 + 0.40 * speed * elapsed / default_seconds,
        opacity: ((duration - elapsed) / (duration * 0.35)).min(1.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn panel_stays_above_taskbars_on_short_and_scaled_monitors() {
        for (top, bottom, taskbar, dpi) in [
            (0, 768, 48, 1.0),
            (-1080, 0, 72, 1.5),
            (0, 1080, 96, 2.0),
            (0, 1440, 0, 1.0),
        ] {
            let (y, height) = viewport(top, bottom, bottom - taskbar, dpi, 62.0);
            assert_eq!(y, top + ((bottom - top) as f32 * 0.3).round() as i32);
            assert!(y + (height * dpi).round() as i32 <= bottom - taskbar - (10.0 * dpi) as i32);
            assert_eq!(height < 643.0, bottom - top < 1440);
        }
    }
    #[test]
    fn border_tracks_the_rounded_outline() {
        let b = Border::new(620.0, 64.0, 28.0);
        assert_eq!(b.point(0.0), (28.0, 0.0));
        assert_eq!(b.point(b.length()), b.point(0.0));
        assert!((b.point(b.length() / 2.0).1 - 64.0).abs() < 0.01);
        let p = b.point(564.0 + std::f32::consts::FRAC_PI_4 * 28.0);
        assert!((p.0 - 611.799).abs() < 0.01 && (p.1 - 8.201).abs() < 0.01);
    }

    #[test]
    fn meteor_speed_controls_travel_and_duration_controls_fade() {
        let start = meteors(0.0, 100, 1300).unwrap();
        let normal = meteors(0.65, 100, 1300).unwrap();
        let fast = meteors(0.65, 200, 1300).unwrap();
        let long = meteors(0.65, 100, 2600).unwrap();
        let fade = meteors(1.299, 100, 1300).unwrap();
        assert!((normal.distance_fraction - start.distance_fraction - 0.2).abs() < 0.00001);
        assert!((fast.distance_fraction - start.distance_fraction - 0.4).abs() < 0.00001);
        assert_eq!(normal.distance_fraction, long.distance_fraction);
        assert!(fade.opacity < 0.003 && meteors(1.3, 100, 1300).is_none());
        assert_eq!(meteors(1.3, 100, 2600).unwrap().opacity, 1.0);
    }
}
