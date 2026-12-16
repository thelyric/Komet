use crate::komet::{
    gaussian_blur,
    geometry::{Border, MeteorFrame},
    shell::Icon,
};
use std::collections::HashMap;
use windows::Foundation::Numerics::{Matrix3x2, Vector2};
use windows::{
    System::{DispatcherQueue, DispatcherQueueController},
    UI::Composition::{
        CompositionPropertySet, CompositionRoundedRectangleGeometry, Compositor,
        Desktop::DesktopWindowTarget, SpriteVisual,
    },
    Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP},
            Direct3D11::*,
            DirectComposition::*,
            DirectWrite::*,
            Dxgi::{Common::*, IDXGIDevice},
        },
        System::WinRT::{
            Composition::ICompositorDesktopInterop, CreateDispatcherQueueController,
            DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
        },
        UI::Shell::SHCreateMemStream,
    },
    core::{HSTRING, Interface, Result, w},
};

pub type Color = D2D1_COLOR_F;
pub type Rect = D2D_RECT_F;
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}
pub fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}
fn point(x: f32, y: f32) -> Vector2 {
    Vector2 { x: x, y: y }
}

const CHEVRON_SIZE: f32 = 12.0;
type SvgIcon = (ID2D1SvgDocument, ID2D1SvgPaint);

fn load_svg(ctx: &ID2D1DeviceContext5, bytes: &[u8], size: f32) -> Option<SvgIcon> {
    unsafe {
        let stream = SHCreateMemStream(Some(bytes))?;
        let svg = ctx
            .CreateSvgDocument(
                &stream,
                D2D_SIZE_F {
                    width: size,
                    height: size,
                },
            )
            .ok()?;
        let paint = svg
            .CreatePaint(
                D2D1_SVG_PAINT_TYPE_COLOR,
                Some(&rgba(255, 255, 255, 1.0)),
                None,
            )
            .ok()?;
        svg.GetRoot()
            .ok()?
            .SetAttributeValue(w!("stroke"), &paint)
            .ok()?;
        Some((svg, paint))
    }
}

#[derive(Clone, Copy, Hash, Eq, PartialEq)]
pub enum Font {
    Query,
    Code,
    Body,
    Small,
    ClockTime,
    ClockDate,
    Symbol,
}
pub struct Renderer {
    comp: IDCompositionDesktopDevice,
    _target: IDCompositionTarget,
    visual: IDCompositionVisual2,
    surface: Option<IDCompositionSurface>,
    size: (i32, i32),
    painted: (i32, i32),
    factory: IDWriteFactory,
    fonts: HashMap<Font, IDWriteTextFormat>,
    _d2d: ID2D1Device,
    brush: ID2D1SolidColorBrush,
    selection_brush: ID2D1SolidColorBrush,
    search_svg: Option<SvgIcon>,
    chevron_svg: Option<SvgIcon>,
    icons: HashMap<String, ID2D1Bitmap>,
    sheen: Option<([f32; 4], ID2D1LinearGradientBrush)>,
    rim: Option<([f32; 4], ID2D1LinearGradientBrush)>,
    pride: Option<ID2D1LinearGradientBrush>,
    backdrop: Option<Backdrop>,
}

struct Backdrop {
    visual: SpriteVisual,
    shape: CompositionRoundedRectangleGeometry,
    effect_properties: CompositionPropertySet,
    radius_property: HSTRING,
    _target: DesktopWindowTarget,
    _queue: Option<DispatcherQueueController>,
    clip: Option<(i32, i32, i32)>,
    visible: bool,
    opacity: f32,
    radius: f32,
}

impl Backdrop {
    fn attach(hwnd: HWND) -> Result<Self> {
        unsafe {
            let queue = if DispatcherQueue::GetForCurrentThread().is_ok() {
                None
            } else {
                Some(CreateDispatcherQueueController(DispatcherQueueOptions {
                    dwSize: size_of::<DispatcherQueueOptions>() as u32,
                    threadType: DQTYPE_THREAD_CURRENT,
                    apartmentType: DQTAT_COM_NONE,
                })?)
            };
            let compositor = Compositor::new()?;
            // This target sits beneath the Direct2D content and owns the only desktop blur.
            let target = compositor
                .cast::<ICompositorDesktopInterop>()?
                .CreateDesktopWindowTarget(hwnd, false)?;
            let visual = compositor.CreateSpriteVisual()?;
            let shape = compositor.CreateRoundedRectangleGeometry()?;
            let clip = compositor.CreateGeometricClipWithGeometry(&shape)?;
            visual.SetClip(&clip)?;
            let brush = gaussian_blur::brush(&compositor)?;
            visual.SetBrush(&brush)?;
            visual.SetIsVisible(false)?;
            target.SetRoot(&visual)?;
            Ok(Self {
                visual,
                shape,
                effect_properties: brush.Properties()?,
                radius_property: gaussian_blur::radius_property(),
                _target: target,
                _queue: queue,
                clip: None,
                visible: false,
                opacity: 1.0,
                radius: 0.0,
            })
        }
    }

    fn update(&mut self, clip: (i32, i32, i32), opacity: f32, radius: f32) -> Result<()> {
        let visible = opacity > 0.0 && radius > 0.0;
        if visible && self.clip != Some(clip) {
            let (w, h, r) = clip;
            let size = point(w as f32, h as f32);
            self.shape.SetOffset(point(1.0, 1.0))?;
            self.shape.SetSize(point(size.x - 2.0, size.y - 2.0))?;
            let radius = (r - 1).max(0) as f32;
            self.shape.SetCornerRadius(point(radius, radius))?;
            self.visual.SetSize(size)?;
            self.clip = Some(clip);
        }
        if visible && self.radius != radius {
            self.effect_properties
                .InsertScalar(&self.radius_property, radius)?;
            self.radius = radius;
        }
        if visible && self.opacity != opacity {
            self.visual.SetOpacity(opacity)?;
            self.opacity = opacity;
        }
        if self.visible != visible {
            self.visual.SetIsVisible(visible)?;
            self.visible = visible;
        }
        Ok(())
    }
}

pub struct Prepared {
    gpu: ID3D11Device,
    factory: IDWriteFactory,
    fonts: HashMap<Font, IDWriteTextFormat>,
}

impl Prepared {
    pub fn load() -> Result<Self> {
        unsafe {
            let mut gpu = None;
            let make = |driver, gpu: &mut Option<ID3D11Device>| {
                D3D11CreateDevice(
                    None,
                    driver,
                    Default::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(gpu),
                    None,
                    None,
                )
            };
            if make(D3D_DRIVER_TYPE_HARDWARE, &mut gpu).is_err() {
                make(D3D_DRIVER_TYPE_WARP, &mut gpu)?;
            }
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let text = crate::ui::fonts::text(&factory);
            let mut fonts = HashMap::new();
            for (key, name, size) in [
                (Font::Query, text, 20.0),
                (Font::Code, w!("Consolas"), 18.0),
                (Font::Body, text, 14.0),
                (Font::Small, text, 12.0),
                (Font::ClockTime, text, 17.0),
                (Font::ClockDate, text, 13.0),
                (Font::Symbol, w!("Segoe MDL2 Assets"), 16.0),
            ] {
                let f = factory.CreateTextFormat(
                    name,
                    None,
                    if key == Font::ClockTime {
                        DWRITE_FONT_WEIGHT_SEMI_BOLD
                    } else {
                        DWRITE_FONT_WEIGHT_NORMAL
                    },
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!(""),
                )?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                if matches!(key, Font::Query | Font::Code) {
                    fonts.insert(key, f);
                    continue;
                }
                let sign = factory.CreateEllipsisTrimmingSign(&f)?;
                f.SetTrimming(
                    &DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        delimiter: 0,
                        delimiterCount: 0,
                    },
                    &sign,
                )?;
                fonts.insert(key, f);
            }
            Ok(Self {
                gpu: gpu.ok_or_else(windows::core::Error::from_thread)?,
                factory,
                fonts,
            })
        }
    }
}

impl Renderer {
    pub fn attach(hwnd: HWND, prepared: Prepared) -> Result<Self> {
        let Prepared {
            gpu,
            factory,
            fonts,
        } = prepared;
        unsafe {
            let dxgi: IDXGIDevice = gpu.cast()?;
            let d2d = D2D1CreateDevice(&dxgi, None)?;
            let ctx = d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let brush = ctx.CreateSolidColorBrush(&rgba(0, 0, 0, 1.0), None)?;
            let selection_brush = ctx.CreateSolidColorBrush(&rgba(0, 0, 0, 1.0), None)?;
            let svg_context = ctx.cast::<ID2D1DeviceContext5>().ok();
            let search_svg = svg_context
                .as_ref()
                .and_then(|ctx| load_svg(ctx, include_bytes!("assets/search.svg"), 20.0));
            let chevron_svg = svg_context
                .as_ref()
                .and_then(|ctx| load_svg(ctx, include_bytes!("assets/chevron.svg"), CHEVRON_SIZE));
            let comp: IDCompositionDesktopDevice = DCompositionCreateDevice2(&d2d)?;
            let target = comp.CreateTargetForHwnd(hwnd, true)?;
            let visual = comp.CreateVisual()?;
            target.SetRoot(&visual)?;
            Ok(Self {
                comp,
                _target: target,
                visual,
                surface: None,
                size: (0, 0),
                painted: (0, 0),
                factory,
                fonts,
                _d2d: d2d,
                brush,
                selection_brush,
                search_svg,
                chevron_svg,
                icons: HashMap::new(),
                sheen: None,
                rim: None,
                pride: None,
                backdrop: Backdrop::attach(hwnd)
                    .inspect_err(|err| eprintln!("Desktop backdrop: {err}"))
                    .ok(),
            })
        }
    }

    pub fn update_backdrop(&mut self, clip: (i32, i32, i32), opacity: f32, radius: f32) -> bool {
        if let Some(backdrop) = &mut self.backdrop
            && let Err(err) = backdrop.update(clip, opacity, radius)
        {
            eprintln!("Desktop backdrop: {err}");
            self.backdrop = None;
        }
        self.backdrop.is_some()
    }

    pub fn hit_query(&self, text: &[u16], active: u32, x: f32, w: f32, font: Font) -> Option<u32> {
        unsafe {
            if text.is_empty() {
                return Some(0);
            }
            let layout = self
                .factory
                .CreateTextLayout(text, &self.fonts[&font], w, 24.0)
                .ok()?;
            let offset = (caret(&layout, active).unwrap_or(0.0) - w + 2.0).max(0.0);
            let mut tail = windows::core::BOOL(0);
            let mut inside = windows::core::BOOL(0);
            let mut hit = DWRITE_HIT_TEST_METRICS::default();
            layout
                .HitTestPoint(
                    (x + offset).max(0.0),
                    12.0,
                    &mut tail,
                    &mut inside,
                    &mut hit,
                )
                .ok()?;
            Some(
                (hit.textPosition + if tail.as_bool() { hit.length } else { 0 })
                    .min(text.len() as u32),
            )
        }
    }
    pub fn frame(
        &mut self,
        pixels: (i32, i32),
        visible: (i32, i32),
        dpi: f32,
        alpha: f32,
        draw: impl FnOnce(&mut Frame<'_>),
    ) -> Result<()> {
        unsafe {
            let new_surface = self.size != pixels;
            if new_surface {
                let s = self.comp.CreateSurface(
                    pixels.0 as u32,
                    pixels.1 as u32,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_ALPHA_MODE_PREMULTIPLIED,
                )?;
                self.visual.SetContent(&s)?;
                self.surface = Some(s);
                self.size = pixels;
            }
            let surface = self.surface.as_ref().unwrap();
            let update = RECT {
                left: 0,
                top: 0,
                // Clear the previous footprint on shrink before another expansion uses it.
                right: visible.0.max(self.painted.0),
                bottom: visible.1.max(self.painted.1),
            };
            let mut offset = POINT::default();
            let ctx: ID2D1DeviceContext =
                surface.BeginDraw((!new_surface).then_some(&update), &mut offset)?;
            ctx.SetDpi(96.0, 96.0);
            ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            ctx.SetTransform(&Matrix3x2 {
                m11: dpi,
                m22: dpi,
                m31: offset.x as f32,
                m32: offset.y as f32,
                ..Default::default()
            });
            ctx.Clear(None);
            ctx.PushAxisAlignedClip(
                &rect(0.0, 0.0, visible.0 as f32 / dpi, visible.1 as f32 / dpi),
                D2D1_ANTIALIAS_MODE_ALIASED,
            );
            draw(&mut Frame {
                ctx: &ctx,
                factory: &self.factory,
                fonts: &self.fonts,
                brush: &self.brush,
                selection_brush: &self.selection_brush,
                search_svg: self.search_svg.as_ref(),
                chevron_svg: self.chevron_svg.as_ref(),
                icons: &mut self.icons,
                sheen: &mut self.sheen,
                rim: &mut self.rim,
                pride: &mut self.pride,
                alpha,
            });
            ctx.PopAxisAlignedClip();
            surface.EndDraw()?;
            self.painted = visible;
            self.comp.Commit()
        }
    }
}

pub struct Frame<'a> {
    ctx: &'a ID2D1DeviceContext,
    factory: &'a IDWriteFactory,
    fonts: &'a HashMap<Font, IDWriteTextFormat>,
    brush: &'a ID2D1SolidColorBrush,
    selection_brush: &'a ID2D1SolidColorBrush,
    search_svg: Option<&'a SvgIcon>,
    chevron_svg: Option<&'a SvgIcon>,
    icons: &'a mut HashMap<String, ID2D1Bitmap>,
    sheen: &'a mut Option<([f32; 4], ID2D1LinearGradientBrush)>,
    rim: &'a mut Option<([f32; 4], ID2D1LinearGradientBrush)>,
    pride: &'a mut Option<ID2D1LinearGradientBrush>,
    alpha: f32,
}
impl Frame<'_> {
    pub fn push_clip(&self, area: Rect) {
        unsafe {
            self.ctx
                .PushAxisAlignedClip(&area, D2D1_ANTIALIAS_MODE_ALIASED)
        }
    }
    pub fn pop_clip(&self) {
        unsafe { self.ctx.PopAxisAlignedClip() }
    }
    fn svg(&self, asset: Option<&SvgIcon>, local: Matrix3x2, mut color: Color) -> bool {
        let Some((svg, paint)) = asset else {
            return false;
        };
        let Ok(ctx) = self.ctx.cast::<ID2D1DeviceContext5>() else {
            return false;
        };
        unsafe {
            color.a *= self.alpha;
            let _ = paint.SetColor(&color);
            let mut transform = Matrix3x2::default();
            self.ctx.GetTransform(&mut transform);
            ctx.SetTransform(&(local * transform));
            ctx.DrawSvgDocument(svg);
            ctx.SetTransform(&transform);
        }
        true
    }
    pub fn search_icon(&self, x: f32, y: f32, color: Color) {
        if self.svg(self.search_svg, Matrix3x2::translation(x, y), color) {
            return;
        }
        unsafe {
            self.color(color);
            self.ctx.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: point(x + 8.65, y + 8.65),
                    radiusX: 5.35,
                    radiusY: 5.35,
                },
                self.brush,
                1.7,
                None,
            );
            self.line((x + 12.45, y + 12.45), (x + 16.35, y + 16.35), color, 1.7);
        }
    }
    pub fn chevron(&self, area: Rect, degrees: f32, color: Color) {
        let half = CHEVRON_SIZE / 2.0;
        let x = (area.left + area.right) / 2.0;
        let y = (area.top + area.bottom) / 2.0;
        let local = Matrix3x2::rotation_around(degrees, point(half, half))
            * Matrix3x2::translation(x - half, y - half);
        if self.svg(self.chevron_svg, local, color) {
            return;
        }
        let position = |x: f32, y: f32| {
            (
                x * local.m11 + y * local.m21 + local.m31,
                x * local.m12 + y * local.m22 + local.m32,
            )
        };
        let [left, middle, right] = [position(2.0, 4.0), position(6.0, 8.0), position(10.0, 4.0)];
        self.line(left, middle, color, 1.6);
        self.line(middle, right, color, 1.6);
        for (x, y) in [left, middle, right] {
            self.circle(x, y, 0.8, color);
        }
    }
    fn color(&self, mut c: Color) {
        c.a *= self.alpha;
        unsafe {
            self.brush.SetColor(&c);
        }
    }
    pub fn rounded(&self, area: Rect, radius: f32, fill: Color, stroke: Option<Color>) {
        let r = D2D1_ROUNDED_RECT {
            rect: area,
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.color(fill);
            self.ctx.FillRoundedRectangle(&r, self.brush);
            if let Some(stroke) = stroke {
                self.color(stroke);
                self.ctx.DrawRoundedRectangle(&r, self.brush, 1.0, None);
            }
        }
    }
    pub fn line(&self, from: (f32, f32), to: (f32, f32), color: Color, width: f32) {
        self.color(color);
        unsafe {
            self.ctx.DrawLine(
                point(from.0, from.1),
                point(to.0, to.1),
                self.brush,
                width,
                None,
            );
        }
    }
    pub fn circle(&self, x: f32, y: f32, r: f32, color: Color) {
        self.color(color);
        unsafe {
            self.ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: point(x, y),
                    radiusX: r,
                    radiusY: r,
                },
                self.brush,
            );
        }
    }
    pub fn text(&self, s: &str, area: Rect, font: Font, color: Color) {
        let s: Vec<u16> = s.encode_utf16().collect();
        self.text_wide(&s, area, font, color);
    }
    pub fn placeholder(&self, s: &str, area: Rect, color: Color, font: Font) {
        let text: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let Ok(layout) = self.factory.CreateTextLayout(
                &text,
                &self.fonts[&font],
                area.right - area.left,
                area.bottom - area.top,
            ) else {
                return;
            };
            // Center the visible letterforms, then lower them slightly for optical alignment.
            let offset = layout
                .GetOverhangMetrics()
                .map_or(0.0, |ink| (ink.top - ink.bottom) / 2.0)
                + 1.0;
            self.color(color);
            self.ctx
                .PushAxisAlignedClip(&area, D2D1_ANTIALIAS_MODE_ALIASED);
            self.ctx.DrawTextLayout(
                point(area.left, area.top + offset),
                &layout,
                self.brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            self.ctx.PopAxisAlignedClip();
        }
    }
    pub fn text_wide(&self, s: &[u16], area: Rect, font: Font, color: Color) {
        self.color(color);
        unsafe {
            self.ctx.DrawText(
                s,
                &self.fonts[&font],
                &area,
                self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
    pub fn text_center(&self, s: &str, area: Rect, font: Font, color: Color) {
        self.aligned(s, area, font, color, DWRITE_TEXT_ALIGNMENT_CENTER);
    }
    pub fn text_right(&self, s: &str, area: Rect, font: Font, color: Color) {
        self.aligned(s, area, font, color, DWRITE_TEXT_ALIGNMENT_TRAILING);
    }
    fn aligned(&self, s: &str, area: Rect, font: Font, color: Color, align: DWRITE_TEXT_ALIGNMENT) {
        unsafe {
            let fmt = &self.fonts[&font];
            let _ = fmt.SetTextAlignment(align);
            self.text(s, area, font, color);
            let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
        }
    }
    pub fn with_opacity(&mut self, opacity: f32, paint: impl FnOnce(&Self)) {
        let previous = self.alpha;
        self.alpha *= opacity;
        paint(self);
        self.alpha = previous;
    }
    pub fn reflection(&mut self, area: Rect, radius: f32, color: Color, rim: bool) {
        unsafe {
            let cache = if rim { &mut self.rim } else { &mut self.sheen };
            let key = [color.r, color.g, color.b, color.a];
            let start = point(area.left, area.top);
            let end = point(area.left + (area.right - area.left) * 0.13, area.bottom);
            if cache.as_ref().is_none_or(|(cached, _)| *cached != key) {
                let stops = if rim {
                    [(0.0, 0.80), (0.34, 0.35), (0.64, 0.22), (1.0, 0.32)]
                } else {
                    [(0.0, 1.0), (0.41, 0.20), (0.77, 0.0), (1.0, 0.0)]
                };
                let colors = stops.map(|(position, opacity)| D2D1_GRADIENT_STOP {
                    position,
                    color: Color {
                        a: opacity * color.a,
                        ..color
                    },
                });
                let Ok(stops) = ID2D1RenderTarget::CreateGradientStopCollection(
                    self.ctx,
                    &colors,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                ) else {
                    return;
                };
                let Ok(brush) = self.ctx.CreateLinearGradientBrush(
                    &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: start,
                        endPoint: end,
                    },
                    None,
                    &stops,
                ) else {
                    return;
                };
                **cache = Some((key, brush));
            }
            let brush = &cache.as_ref().unwrap().1;
            brush.SetStartPoint(start);
            brush.SetEndPoint(end);
            brush.SetOpacity(self.alpha);
            let shape = D2D1_ROUNDED_RECT {
                rect: area,
                radiusX: radius,
                radiusY: radius,
            };
            if rim {
                self.ctx.DrawRoundedRectangle(&shape, brush, 1.0, None);
            } else {
                self.ctx.FillRoundedRectangle(&shape, brush);
            }
        }
    }
    pub fn pride_rim(&mut self, area: Rect, radius: f32, edge: f32) {
        let start = point(area.left, 0.0);
        let end = point(area.right, 0.0);
        unsafe {
            if self.pride.is_none() {
                let colors = [
                    (0.00, 255, 76, 111),
                    (0.19, 255, 152, 64),
                    (0.37, 255, 222, 84),
                    (0.56, 57, 230, 158),
                    (0.76, 77, 158, 255),
                    (1.00, 208, 103, 255),
                ]
                .map(|(position, r, g, b)| D2D1_GRADIENT_STOP {
                    position,
                    color: rgba(r, g, b, 1.0),
                });
                let Ok(stops) = ID2D1RenderTarget::CreateGradientStopCollection(
                    self.ctx,
                    &colors,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                ) else {
                    return;
                };
                *self.pride = self
                    .ctx
                    .CreateLinearGradientBrush(
                        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: start,
                            endPoint: end,
                        },
                        None,
                        &stops,
                    )
                    .ok();
            }
            let Some(brush) = self.pride.as_ref() else {
                return;
            };
            brush.SetStartPoint(start);
            brush.SetEndPoint(end);
            let shape = D2D1_ROUNDED_RECT {
                rect: area,
                radiusX: radius,
                radiusY: radius,
            };
            brush.SetOpacity(self.alpha * 0.10);
            self.ctx.FillRoundedRectangle(&shape, brush);
            brush.SetOpacity(self.alpha * (0.66 + 0.34 * edge));
            self.ctx.DrawRoundedRectangle(&shape, brush, 2.0, None);
        }
    }
    pub fn query(
        &self,
        text: &[u16],
        composing: &[u16],
        selection: (u32, u32),
        area: Rect,
        palette: &crate::komet::ui::Palette,
        focused: bool,
        font: Font,
    ) {
        let mut combined = Vec::new();
        let (start, end) = selection;
        let text = if composing.is_empty() {
            text
        } else {
            let at = (start as usize).min(text.len());
            combined.extend_from_slice(&text[..at]);
            combined.extend_from_slice(composing);
            combined.extend_from_slice(&text[(end as usize).min(text.len())..]);
            &combined
        };
        let width = area.right - area.left;
        let height = area.bottom - area.top;
        unsafe {
            let Ok(layout) = self
                .factory
                .CreateTextLayout(text, &self.fonts[&font], width, height)
            else {
                return;
            };
            if !composing.is_empty() {
                let _ = layout.SetUnderline(
                    true,
                    DWRITE_TEXT_RANGE {
                        startPosition: start,
                        length: composing.len() as u32,
                    },
                );
            }
            let cursor = if composing.is_empty() {
                end
            } else {
                start + composing.len() as u32
            };
            let lead = caret(&layout, start).unwrap_or(0.0);
            let current = caret(&layout, cursor).unwrap_or(lead);
            let offset = if focused {
                (current - width + 2.0).max(0.0)
            } else {
                0.0
            };
            let x = area.left - offset;
            let y = (area.top + area.bottom) / 2.0 - 11.0;
            self.ctx
                .PushAxisAlignedClip(&area, D2D1_ANTIALIAS_MODE_ALIASED);
            if focused {
                if end > start && composing.is_empty() {
                    let _ = self.query_selection(
                        &layout,
                        DWRITE_TEXT_RANGE {
                            startPosition: start,
                            length: end - start,
                        },
                        (x, area.top),
                        palette,
                    );
                } else {
                    self.line(
                        (x + current, y),
                        (x + current, y + 22.0),
                        palette.accent,
                        1.1,
                    );
                }
            }
            self.color(palette.ink);
            self.ctx.DrawTextLayout(
                point(x, area.top),
                &layout,
                self.brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            self.ctx.PopAxisAlignedClip();
        }
    }
    fn query_selection(
        &self,
        layout: &IDWriteTextLayout,
        range: DWRITE_TEXT_RANGE,
        origin: (f32, f32),
        palette: &crate::komet::ui::Palette,
    ) -> Result<()> {
        unsafe {
            let (x, y) = origin;
            let mut count = 0;
            let mut local = [DWRITE_HIT_TEST_METRICS::default(); 8];
            let overflow;
            let hit = layout.HitTestTextRange(
                range.startPosition,
                range.length,
                x,
                y,
                Some(&mut local),
                &mut count,
            );
            let segments = if count as usize > local.len() {
                let mut buffer = vec![DWRITE_HIT_TEST_METRICS::default(); count as usize];
                layout.HitTestTextRange(
                    range.startPosition,
                    range.length,
                    x,
                    y,
                    Some(&mut buffer),
                    &mut count,
                )?;
                overflow = buffer;
                &overflow[..count as usize]
            } else {
                hit?;
                &local[..count as usize]
            };
            if palette.focus_outline.is_some() {
                let mut ink = palette.selected_ink;
                ink.a *= self.alpha;
                self.selection_brush.SetColor(&ink);
                layout.SetDrawingEffect(self.selection_brush, range)?;
            }
            for segment in segments {
                self.rounded(
                    rect(segment.left, segment.top, segment.width, segment.height),
                    0.0,
                    palette.select,
                    None,
                );
            }
        }
        Ok(())
    }
    pub fn icon(&mut self, id: &str, icon: &Icon, area: Rect) {
        unsafe {
            if !self.icons.contains_key(id) {
                let props = D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                };
                if let Ok(bmp) = ID2D1RenderTarget::CreateBitmap(
                    self.ctx,
                    D2D_SIZE_U {
                        width: icon.width,
                        height: icon.height,
                    },
                    Some(icon.bytes.as_ptr().cast()),
                    icon.width * 4,
                    &props,
                ) {
                    self.icons.insert(id.into(), bmp);
                }
            }
            if let Some(bmp) = self.icons.get(id) {
                ID2D1RenderTarget::DrawBitmap(
                    self.ctx,
                    bmp,
                    Some(&area),
                    self.alpha,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
        }
    }

    pub fn border_meteors(&self, rim: Rect, radius: f32, frame: MeteorFrame) {
        let b = Border::new(rim.right - rim.left, rim.bottom - rim.top, radius);
        let length = b.length();
        let first = frame.distance_fraction * length;
        let tail_len = (length * 0.035).clamp(24.0, 84.0);
        let sample = |s| {
            let (x, y) = b.point(s);
            (rim.left + x, rim.top + y)
        };
        let segments = (tail_len / 0.95).ceil() as usize;
        for head in [first, first + length / 2.0] {
            for n in (0..segments).rev() {
                let f = n as f32 / segments as f32;
                let next = (n + 1) as f32 / segments as f32;
                let a = (1.0 - f).powi(2) * frame.opacity;
                self.line(
                    sample(head - tail_len * next),
                    sample(head - tail_len * f),
                    rgba(161, 211, 255, a * 0.86),
                    1.0 - f * 0.7,
                );
            }
            let (x, y) = sample(head);
            self.circle(x, y, 0.55, rgba(246, 252, 255, frame.opacity));
        }
    }
}

fn caret(layout: &IDWriteTextLayout, index: u32) -> Option<f32> {
    let mut x = 0.0;
    let mut y = 0.0;
    let mut metrics = DWRITE_HIT_TEST_METRICS::default();
    unsafe {
        layout
            .HitTestTextPosition(index, false, &mut x, &mut y, &mut metrics)
            .ok()?;
    }
    Some(x)
}
