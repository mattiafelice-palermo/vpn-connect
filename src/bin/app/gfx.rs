//! Direct2D in software mode: a few MB instead of the ~20 MB a graphics-card device costs.
use crate::config;
use std::{cell::RefCell, collections::HashMap, path::Path};
use vpn_core::wide;
use windows::{core::*, Win32::{Foundation::*, Graphics::{Direct2D::{Common::*, *}, DirectWrite::*, Dxgi::Common::*, Gdi::*, Imaging::*}, System::Com::*}};
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Clone, Copy, PartialEq)]
pub struct C(pub u32, pub f32);
pub const fn rgb(c: u32) -> C { C(c, 1.0) }
pub const fn white(a: f32) -> C { C(0xffffff, a) }

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct R { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }
pub const fn r(x: f32, y: f32, w: f32, h: f32) -> R { R { x, y, w, h } }
impl R {
    pub fn has(&self, x: f32, y: f32) -> bool { x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h }
    fn d(&self) -> D2D_RECT_F { D2D_RECT_F { left: self.x, top: self.y, right: self.x + self.w, bottom: self.y + self.h } }
    pub fn inset(&self, v: f32) -> R { r(self.x + v, self.y + v, self.w - 2.0 * v, self.h - 2.0 * v) }
}
#[derive(Clone, Copy, PartialEq)]
pub enum Al { L, Ce, Ri }
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum F { Reg, Med, Mono }

pub struct Logo { bmp: ID2D1Bitmap, pub w: f32, pub h: f32, plate: bool }
pub struct Gfx {
    pub scale: f32,
    d2: ID2D1Factory,
    dw: IDWriteFactory5,
    loader: IDWriteInMemoryFontFileLoader,
    fonts: IDWriteFontCollection1,
    rt: ID2D1DCRenderTarget,
    br: ID2D1SolidColorBrush,
    round: ID2D1StrokeStyle,
    dash: ID2D1StrokeStyle,
    dot: ID2D1StrokeStyle,
    paths: RefCell<HashMap<&'static str, ID2D1PathGeometry>>,
    fmts: RefCell<HashMap<(u16, F), IDWriteTextFormat>>,
    pub logo: Option<Logo>,
}
impl Drop for Gfx { fn drop(&mut self) { unsafe { let _ = self.dw.UnregisterFontFileLoader(&self.loader); } } }

static REG: &[u8] = include_bytes!("../../../assets/Roboto-Regular.ttf");
static MED: &[u8] = include_bytes!("../../../assets/Roboto-Medium.ttf");

impl Gfx {
    pub fn new(scale: f32) -> Result<Gfx> {
        unsafe {
            let d2: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)?;
            let loader = dw.CreateInMemoryFontFileLoader()?;
            dw.RegisterFontFileLoader(&loader)?;
            let set: IDWriteFontSetBuilder1 = dw.CreateFontSetBuilder()?;
            for f in [REG, MED] { set.AddFontFile(&loader.CreateInMemoryFontFileReference(&dw, f.as_ptr() as _, f.len() as u32, None)?)?; }
            let fonts = dw.cast::<IDWriteFactory3>()?.CreateFontCollectionFromFontSet(&set.CreateFontSet()?)?;
            let p = D2D1_RENDER_TARGET_PROPERTIES { r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE, pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0 * scale, dpiY: 96.0 * scale, ..Default::default() };
            let rt = d2.CreateDCRenderTarget(&p)?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let br = rt.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
            let st = |cap, dash: Option<&[f32]>, ds| d2.CreateStrokeStyle(&D2D1_STROKE_STYLE_PROPERTIES { startCap: cap, endCap: cap, dashCap: cap, lineJoin: D2D1_LINE_JOIN_ROUND, miterLimit: 10.0, dashStyle: ds, dashOffset: 0.0 }, dash);
            let round = st(D2D1_CAP_STYLE_ROUND, None, D2D1_DASH_STYLE_SOLID)?;
            let dash = st(D2D1_CAP_STYLE_FLAT, Some(&[2.0, 1.0]), D2D1_DASH_STYLE_CUSTOM)?;
            let dot = st(D2D1_CAP_STYLE_ROUND, Some(&[0.0, 2.0]), D2D1_DASH_STYLE_CUSTOM)?;
            Ok(Gfx { scale, d2, dw, loader, fonts, rt, br, round, dash, dot, paths: Default::default(), fmts: Default::default(), logo: None })
        }
    }

    /// Draws one frame. The 32-bit bitmap keeps its alpha, so Windows' glass shows through.
    pub fn frame(&self, dc: HDC, w: i32, h: i32, f: impl FnOnce(&Gfx)) -> Result<()> {
        unsafe {
            let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let bm = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let m = CreateCompatibleDC(Some(dc));
            let old = SelectObject(m, bm.into());
            let ok = self.rt.BindDC(m, &RECT { left: 0, top: 0, right: w, bottom: h }).and_then(|_| {
                self.rt.BeginDraw();
                self.rt.Clear(Some(&D2D1_COLOR_F::default()));
                f(self);
                self.rt.EndDraw(None, None)
            }).and_then(|_| BitBlt(dc, 0, 0, w, h, Some(m), 0, 0, SRCCOPY));
            SelectObject(m, old);
            let _ = DeleteDC(m);
            let _ = DeleteObject(bm.into());
            ok
        }
    }

    fn ink(&self, c: C) -> &ID2D1SolidColorBrush {
        let f = |s: u32| ((c.0 >> s) & 255) as f32 / 255.0;
        unsafe { self.br.SetColor(&D2D1_COLOR_F { r: f(16), g: f(8), b: f(0), a: c.1 }) };
        &self.br
    }
    pub fn fill(&self, b: R, rad: f32, c: C) {
        if c.1 == 0.0 { return; }
        unsafe { if rad > 0.0 { self.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: b.d(), radiusX: rad, radiusY: rad }, self.ink(c)) } else { self.rt.FillRectangle(&b.d(), self.ink(c)) } }
    }
    pub fn ring(&self, b: R, rad: f32, w: f32, c: C) { unsafe { self.rt.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: b.inset(w / 2.0).d(), radiusX: rad - w / 2.0, radiusY: rad - w / 2.0 }, self.ink(c), w, None) } }
    /// The design's sky: pale blue to slate with a warm glow, see-through so Windows' blur shows behind it.
    pub fn glass(&self, w: f32, h: f32, a: f32) {
        let col = |c: u32, a: f32| D2D1_COLOR_F { r: (c >> 16 & 255) as f32 / 255.0, g: (c >> 8 & 255) as f32 / 255.0, b: (c & 255) as f32 / 255.0, a };
        let all = D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom: h };
        let go = || -> Result<()> { unsafe {
            let st = |v: &[(f32, u32, f32)]| self.rt.CreateGradientStopCollection(&v.iter().map(|s| D2D1_GRADIENT_STOP { position: s.0, color: col(s.1, s.2) }).collect::<Vec<_>>(), D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP);
            let sky = st(&[(0.0, 0xCBE8F8, a), (0.45, 0xAFDAEE, a), (0.75, 0x9CC6DB, a), (1.0, 0x98B6C5, a)])?;
            let b = self.rt.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: w * 0.45, Y: 0.0 }, endPoint: Vector2 { X: w * 0.55, Y: h } }, None, &sky)?;
            self.rt.FillRectangle(&all, &b);
            let sun = st(&[(0.0, 0xFFEBD3, 0.95), (0.45, 0xFCEAD6, 0.6), (1.0, 0xE6E9E6, 0.0)])?;
            let r = (h * 0.24).min(180.0);
            let b = self.rt.CreateRadialGradientBrush(&D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES { center: Vector2 { X: w * 0.73, Y: h * 0.2 }, gradientOriginOffset: Vector2 { X: 0.0, Y: 0.0 }, radiusX: r, radiusY: r }, None, &sun)?;
            self.rt.FillRectangle(&all, &b);
            Ok(())
        } };
        let _ = go();
    }
    /// Rounds only the chosen corners: left top, right top, right bottom, left bottom.
    pub fn fill_corners(&self, b: R, rad: f32, on: [bool; 4], c: C) {
        let q = |i: usize| if on[i] { rad } else { 0.0 };
        let go = || -> Result<()> { unsafe {
            let g = self.d2.CreatePathGeometry()?;
            let s = g.Open()?;
            let (x, y, x2, y2) = (b.x, b.y, b.x + b.w, b.y + b.h);
            s.BeginFigure(Vector2 { X: x + q(0), Y: y }, D2D1_FIGURE_BEGIN_FILLED);
            for (i, a, z) in [(1, (x2 - q(1), y), (x2, y + q(1))), (2, (x2, y2 - q(2)), (x2 - q(2), y2)), (3, (x + q(3), y2), (x, y2 - q(3))), (0, (x, y + q(0)), (x + q(0), y))] {
                s.AddLine(Vector2 { X: a.0, Y: a.1 });
                if q(i) > 0.0 { s.AddArc(&D2D1_ARC_SEGMENT { point: Vector2 { X: z.0, Y: z.1 }, size: D2D_SIZE_F { width: rad, height: rad }, rotationAngle: 0.0, sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE, arcSize: D2D1_ARC_SIZE_SMALL }); }
            }
            s.EndFigure(D2D1_FIGURE_END_CLOSED);
            s.Close()?;
            self.rt.FillGeometry(&g, self.ink(c), None);
            Ok(())
        } };
        let _ = go();
    }
    /// 0 solid, 1 dashed, 2 dotted
    pub fn hline(&self, x: f32, x2: f32, y: f32, w: f32, style: u8, c: C) {
        let s = match style { 0 => None, 1 => Some(&self.dash), _ => Some(&self.dot) };
        let o = if style == 2 { w / 2.0 } else { 0.0 };
        unsafe { self.rt.DrawLine(Vector2 { X: x + o, Y: y }, Vector2 { X: x2 - o, Y: y }, self.ink(c), w, s) }
    }
    pub fn line(&self, a: (f32, f32), b: (f32, f32), w: f32, c: C) { unsafe { self.rt.DrawLine(Vector2 { X: a.0, Y: a.1 }, Vector2 { X: b.0, Y: b.1 }, self.ink(c), w, &self.round) } }
    pub fn circle(&self, x: f32, y: f32, rad: f32, w: f32, c: C) {
        let e = D2D1_ELLIPSE { point: Vector2 { X: x, Y: y }, radiusX: rad, radiusY: rad };
        unsafe { if w > 0.0 { self.rt.DrawEllipse(&e, self.ink(c), w, None) } else { self.rt.FillEllipse(&e, self.ink(c)) } }
    }
    pub fn poly(&self, pts: &[(f32, f32)], w: f32, c: C) {
        if pts.len() < 2 { return; }
        let go = || -> Result<()> { unsafe {
            let g = self.d2.CreatePathGeometry()?;
            let s = g.Open()?;
            s.BeginFigure(Vector2 { X: pts[0].0, Y: pts[0].1 }, D2D1_FIGURE_BEGIN_HOLLOW);
            for p in &pts[1..] { s.AddLine(Vector2 { X: p.0, Y: p.1 }); }
            s.EndFigure(D2D1_FIGURE_END_OPEN);
            s.Close()?;
            self.rt.DrawGeometry(&g, self.ink(c), w, &self.round);
            Ok(())
        } };
        let _ = go();
    }
    /// Strokes an SVG path (the same path data as the design), scaled by `k` and placed at x, y.
    pub fn svg(&self, d: &'static str, x: f32, y: f32, k: f32, w: f32, c: C) {
        let mut m = self.paths.borrow_mut();
        if !m.contains_key(d) { if let Ok(g) = self.path(d) { m.insert(d, g); } }
        let Some(g) = m.get(d) else { return };
        unsafe {
            self.rt.SetTransform(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: x, M32: y });
            self.rt.DrawGeometry(g, self.ink(c), w, &self.round);
            self.rt.SetTransform(&Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 });
        }
    }
    fn path(&self, d: &str) -> Result<ID2D1PathGeometry> {
        let b = d.as_bytes();
        let mut i = 0;
        let num = |i: &mut usize| -> f32 {
            while *i < b.len() && (b[*i] == b' ' || b[*i] == b',') { *i += 1; }
            let s = *i;
            if *i < b.len() && b[*i] == b'-' { *i += 1; }
            let mut dot = false;
            while *i < b.len() && (b[*i].is_ascii_digit() || (b[*i] == b'.' && !dot)) { dot |= b[*i] == b'.'; *i += 1; }
            d[s..*i].parse().unwrap_or(0.0)
        };
        unsafe {
            let g = self.d2.CreatePathGeometry()?;
            let s = g.Open()?;
            let (mut x, mut y, mut sx, mut sy, mut open, mut cmd) = (0f32, 0f32, 0f32, 0f32, false, b'M');
            while i < b.len() {
                if b[i] == b' ' { i += 1; continue; }
                if b[i].is_ascii_alphabetic() { cmd = b[i]; i += 1; }
                let rel = cmd.is_ascii_lowercase();
                let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
                match cmd.to_ascii_uppercase() {
                    b'M' => {
                        if open { s.EndFigure(D2D1_FIGURE_END_OPEN); }
                        x = ox + num(&mut i); y = oy + num(&mut i); (sx, sy) = (x, y);
                        s.BeginFigure(Vector2 { X: x, Y: y }, D2D1_FIGURE_BEGIN_HOLLOW);
                        open = true;
                        cmd = if rel { b'l' } else { b'L' };
                    }
                    b'Z' => { s.EndFigure(D2D1_FIGURE_END_CLOSED); open = false; (x, y) = (sx, sy); }
                    b'A' => {
                        let (rx, ry, rot, big, sweep) = (num(&mut i), num(&mut i), num(&mut i), num(&mut i), num(&mut i));
                        x = ox + num(&mut i); y = oy + num(&mut i);
                        s.AddArc(&D2D1_ARC_SEGMENT { point: Vector2 { X: x, Y: y }, size: D2D_SIZE_F { width: rx, height: ry }, rotationAngle: rot, sweepDirection: if sweep > 0.0 { D2D1_SWEEP_DIRECTION_CLOCKWISE } else { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE }, arcSize: if big > 0.0 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL } });
                    }
                    c => {
                        if c != b'V' { x = ox + num(&mut i); }
                        if c != b'H' { y = oy + num(&mut i); }
                        s.AddLine(Vector2 { X: x, Y: y });
                    }
                }
            }
            if open { s.EndFigure(D2D1_FIGURE_END_OPEN); }
            s.Close()?;
            Ok(g)
        }
    }

    fn layout(&self, s: &str, size: f32, f: F, w: f32, lh: f32, wrap: bool, al: Al) -> Result<IDWriteTextLayout> {
        unsafe {
            let mut m = self.fmts.borrow_mut();
            let key = ((size * 10.0) as u16, f);
            if !m.contains_key(&key) {
                let (fam, col) = if f == F::Mono { (w!("Cascadia Mono"), None) } else { (w!("Roboto"), Some(self.fonts.cast::<IDWriteFontCollection>()?)) };
                let t = self.dw.CreateTextFormat(fam, col.as_ref(), if f == F::Med { DWRITE_FONT_WEIGHT_MEDIUM } else { DWRITE_FONT_WEIGHT_NORMAL }, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en"))?;
                m.insert(key, t);
            }
            let u: Vec<u16> = s.encode_utf16().collect();
            let l = self.dw.CreateTextLayout(&u, &m[&key], w.max(1.0), 10000.0)?;
            // Same baseline as a browser: line height split evenly around Roboto's ascent and descent
            l.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, lh, (lh - 1.1719 * size) / 2.0 + 0.9277 * size)?;
            l.SetWordWrapping(if wrap { DWRITE_WORD_WRAPPING_EMERGENCY_BREAK } else { DWRITE_WORD_WRAPPING_NO_WRAP })?;
            l.SetTextAlignment(match al { Al::L => DWRITE_TEXT_ALIGNMENT_LEADING, Al::Ce => DWRITE_TEXT_ALIGNMENT_CENTER, Al::Ri => DWRITE_TEXT_ALIGNMENT_TRAILING })?;
            if !wrap {
                let sign = self.dw.CreateEllipsisTrimmingSign(&m[&key])?;
                l.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &sign)?;
            }
            Ok(l)
        }
    }
    /// One line, centred vertically in `b`, shortened with an ellipsis if needed.
    pub fn text(&self, s: &str, b: R, size: f32, f: F, c: C, al: Al) {
        if let Ok(l) = self.layout(s, size, f, b.w, b.h, false, al) { unsafe { self.rt.DrawTextLayout(Vector2 { X: b.x, Y: b.y }, &l, self.ink(c), D2D1_DRAW_TEXT_OPTIONS_NONE) } }
    }
    /// Wrapped text. Returns its height; draws only when `c` is given.
    pub fn para(&self, s: &str, x: f32, y: f32, w: f32, size: f32, lh: f32, f: F, c: Option<C>, al: Al) -> f32 {
        let Ok(l) = self.layout(s, size, f, w, lh, true, al) else { return lh };
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe {
            let _ = l.GetMetrics(&mut m);
            if let Some(c) = c { self.rt.DrawTextLayout(Vector2 { X: x, Y: y }, &l, self.ink(c), D2D1_DRAW_TEXT_OPTIONS_NONE); }
        }
        m.lineCount as f32 * lh
    }
    pub fn width(&self, s: &str, size: f32, f: F) -> f32 {
        let mut m = DWRITE_TEXT_METRICS::default();
        if let Ok(l) = self.layout(s, size, f, 10000.0, 20.0, false, Al::L) { unsafe { let _ = l.GetMetrics(&mut m); } }
        m.widthIncludingTrailingWhitespace
    }
    pub fn push(&self, b: R) { unsafe { self.rt.PushAxisAlignedClip(&b.d(), D2D1_ANTIALIAS_MODE_ALIASED) } }
    pub fn pop(&self) { unsafe { self.rt.PopAxisAlignedClip() } }
    pub fn clip(&self, b: R, f: impl FnOnce()) { unsafe { self.rt.PushAxisAlignedClip(&b.d(), D2D1_ANTIALIAS_MODE_ALIASED); f(); self.rt.PopAxisAlignedClip(); } }

    /// Loads the organisation's logo, trims its transparent border and shrinks it to the size it is shown at.
    pub fn load_logo(&mut self, host: &str) { self.logo = self.read_logo(&config::logo_file(host)).ok(); }
    fn read_logo(&self, p: &Path) -> Result<Logo> {
        unsafe {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let dec = wic.CreateDecoderFromFilename(PCWSTR(wide(&p.display().to_string()).as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
            let conv = |src: &IWICBitmapSource| -> Result<IWICBitmapSource> {
                let c = wic.CreateFormatConverter()?;
                c.Initialize(src, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
                c.cast()
            };
            let full = conv(&dec.GetFrame(0)?.cast()?)?;
            let (mut w, mut h) = (0, 0);
            full.GetSize(&mut w, &mut h)?;
            if w == 0 || h == 0 || w > 6000 || h > 6000 { return Err(E_FAIL.into()); }
            let mut px = vec![0u8; (w * h * 4) as usize];
            full.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
            let (mut x0, mut y0, mut x1, mut y1, mut lum, mut n) = (w, h, 0, 0, 0f64, 0f64);
            for y in 0..h { for x in 0..w {
                let q = &px[((y * w + x) * 4) as usize..][..4];
                if q[3] > 12 { x0 = x0.min(x); y0 = y0.min(y); x1 = x1.max(x + 1); y1 = y1.max(y + 1); }
                if q[3] > 128 { lum += (q[0] as f64 * 0.07 + q[1] as f64 * 0.72 + q[2] as f64 * 0.21) / q[3] as f64; n += 1.0; }
            } }
            drop(px);
            if x1 <= x0 || y1 <= y0 { return Err(E_FAIL.into()); }
            let (cw, ch) = ((x1 - x0) as f32, (y1 - y0) as f32);
            let k = (190.0 / cw).min(76.0 / ch);
            let (dw, dh) = (cw * k, ch * k);
            let clip = wic.CreateBitmapClipper()?;
            clip.Initialize(&full, &WICRect { X: x0 as i32, Y: y0 as i32, Width: cw as i32, Height: ch as i32 })?;
            let (pw, ph) = (((dw * self.scale).round() as u32).max(1), ((dh * self.scale).round() as u32).max(1));
            let sc = wic.CreateBitmapScaler()?;
            sc.Initialize(&clip, pw, ph, WICBitmapInterpolationModeFant)?;
            let bmp = self.rt.CreateBitmapFromWicBitmap(&conv(&sc.cast()?)?, None)?;
            // A near-white logo is meant for a dark background, so it gets one
            Ok(Logo { bmp, w: pw as f32 / self.scale, h: ph as f32 / self.scale, plate: n > 0.0 && lum / n > 0.85 && n < (w * h) as f64 * 0.98 })
        }
    }
    pub fn draw_logo(&self, cx: f32, y: f32) {
        let Some(l) = &self.logo else { return };
        let snap = |v: f32| (v * self.scale).round() / self.scale;
        let b = r(snap(cx - l.w / 2.0), snap(y), l.w, l.h);
        if l.plate { self.fill(b.inset(-10.0), 8.0, rgb(0x174B62)); }
        unsafe { self.rt.DrawBitmap(&l.bmp, Some(&b.d()), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None) }
    }
}
