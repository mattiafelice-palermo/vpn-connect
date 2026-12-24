//! Direct2D in software mode: a few MB instead of the ~20 MB a graphics-card device costs.
use crate::config;
use std::{cell::{Cell, RefCell}, collections::HashMap, path::Path};
use vpn_core::wide;
use windows::{core::*, Win32::{Foundation::*, Graphics::{Direct2D::{Common::*, *}, DirectWrite::*, Dxgi::Common::*, Gdi::*, Imaging::*}, System::Com::*, UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA}}};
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

/// Text, size, face, width, line height, wrapped, alignment
type TextKey = (String, u16, F, u32, u32, bool, u8);
/// The bitmap a frame is drawn into.
struct Buf { dc: HDC, bm: HBITMAP, old: HGDIOBJ, bits: *mut u32, w: i32, h: i32 }
impl Buf {
    fn new(dc: HDC, w: i32, h: i32) -> Result<Buf> {
        unsafe {
            let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let bm = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = CreateCompatibleDC(Some(dc));
            Ok(Buf { dc, bm, old: SelectObject(dc, bm.into()), bits: bits as _, w, h })
        }
    }
}
impl Drop for Buf { fn drop(&mut self) { unsafe { SelectObject(self.dc, self.old); let _ = DeleteDC(self.dc); let _ = DeleteObject(self.bm.into()); } } }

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
    paths: RefCell<HashMap<&'static str, (ID2D1PathGeometry, D2D_RECT_F)>>,
    fmts: RefCell<HashMap<(u16, F), (IDWriteTextFormat, IDWriteInlineObject)>>,
    texts: RefCell<HashMap<TextKey, (IDWriteTextLayout, u32)>>,
    buf: RefCell<Option<Buf>>,
    room: Cell<(i32, i32)>,
    lut: RefCell<Vec<[f32; 4]>>,
    tick: Cell<u32>,
    alpha: Cell<f32>,
    down: Cell<f32>,
    at: Cell<(f32, f32)>,
    dirty: Cell<R>,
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
            Ok(Gfx { scale, d2, dw, loader, fonts, rt, br, round, dash, dot, paths: Default::default(), fmts: Default::default(), texts: Default::default(), buf: Default::default(), room: Default::default(), lut: Default::default(), tick: Cell::new(0), alpha: Cell::new(1.0), down: Cell::new(0.0), at: Cell::new((0.0, 0.0)), dirty: Cell::new(R::default()), logo: None })
        }
    }

    /// Draws the part `(x, y, w, h)` (in pixels) of a window that is `size` large
    /// and whose glow is placed for the width `glow`. The 32-bit bitmap keeps
    /// its alpha, so Windows' glass shows through.
    pub fn frame(&self, dc: HDC, (x, y, w, h): (i32, i32, i32, i32), size: (f32, f32), glow: f32, a: f32, f: impl FnOnce(&Gfx)) -> Result<()> {
        unsafe {
            let mut b = self.buf.borrow_mut();
            if b.as_ref().is_none_or(|b| b.w < w || b.h < h) { *b = None; let m = self.room.get(); *b = Some(Buf::new(dc, w.max(m.0), h.max(m.1))?); }
            let b = b.as_ref().unwrap();
            let _ = GdiFlush();
            self.sky(b, (x, y, w, h), (glow, size.1), a);
            self.at.set((-x as f32 / self.scale, -y as f32 / self.scale));
            self.dirty.set(r(x as f32 / self.scale, y as f32 / self.scale, w as f32 / self.scale, h as f32 / self.scale));
            self.tick.set(self.tick.get().wrapping_add(1));
            self.rt.BindDC(b.dc, &RECT { left: 0, top: 0, right: w, bottom: h })?;
            self.rt.BeginDraw();
            self.enter(1.0, 0.0);
            f(self);
            self.enter(1.0, 0.0);
            self.rt.EndDraw(None, None)?;
            let ok = BitBlt(dc, x, y, w, h, Some(b.dc), 0, 0, SRCCOPY);
            let t = self.tick.get();
            if self.dirty.get().w >= size.0 && self.dirty.get().h >= size.1 { self.texts.borrow_mut().retain(|_, v| v.1 == t); }
            ok
        }
    }
    /// Draws a whole window of its own shape: what is not drawn stays see-through. Place and size are in pixels.
    pub fn layer(&self, win: HWND, (x, y, w, h): (i32, i32, i32, i32), f: impl FnOnce(&Gfx)) -> Result<()> {
        unsafe {
            let mut b = self.buf.borrow_mut();
            if b.as_ref().is_none_or(|b| b.w != w || b.h != h) { *b = None; let dc = GetDC(None); let n = Buf::new(dc, w, h); ReleaseDC(None, dc); *b = Some(n?); }
            let b = b.as_ref().unwrap();
            let _ = GdiFlush();
            std::ptr::write_bytes(b.bits, 0, (w * h) as usize);
            self.at.set((0.0, 0.0));
            self.dirty.set(r(0.0, 0.0, w as f32 / self.scale, h as f32 / self.scale));
            self.tick.set(self.tick.get().wrapping_add(1));
            self.rt.BindDC(b.dc, &RECT { left: 0, top: 0, right: w, bottom: h })?;
            self.rt.BeginDraw();
            self.enter(1.0, 0.0);
            f(self);
            self.enter(1.0, 0.0);
            self.rt.EndDraw(None, None)?;
            let t = self.tick.get();
            self.texts.borrow_mut().retain(|_, v| v.1 == t);
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            UpdateLayeredWindow(win, None, Some(&POINT { x, y }), Some(&SIZE { cx: w, cy: h }), Some(b.dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA)
        }
    }
    /// The last frame's pixels, for test pictures: width, height, then four bytes each.
    #[cfg(feature = "demo")]
    pub fn dump(&self, to: &Path) {
        if std::env::var_os("VPN_CONNECT_DUMP").is_none() { return; }
        if let Some(b) = &*self.buf.borrow() { unsafe {
            let mut v = [b.w.to_le_bytes(), b.h.to_le_bytes()].concat();
            v.extend_from_slice(std::slice::from_raw_parts(b.bits as *const u8, (b.w * b.h * 4) as usize));
            let _ = std::fs::write(to, v);
        } }
    }
    /// A raised card: soft shadow, slanted blue and, if wanted, the warm glow in its corner.
    pub fn sheet(&self, b: R, rad: f32, top: u32, bottom: u32, sun: bool) {
        for i in -5..15 { let k = 1.0 - (i + 5) as f32 / 20.0; self.ring(r(b.x - i as f32, b.y - i as f32 + 4.0, b.w + 2.0 * i as f32, b.h + 2.0 * i as f32), rad + i as f32, 2.0, C(0x04202F, 0.09 * k * k)); }
        let stops = |v: &[(f32, u32, f32)]| {
            let v: Vec<_> = v.iter().map(|(p, c, a)| { let f = |s: u32| (c >> s & 255) as f32 / 255.0; D2D1_GRADIENT_STOP { position: *p, color: D2D1_COLOR_F { r: f(16), g: f(8), b: f(0), a: *a } } }).collect();
            unsafe { self.rt.CreateGradientStopCollection(&v, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) }
        };
        let look = D2D1_BRUSH_PROPERTIES { opacity: self.alpha.get(), transform: Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 } };
        let shape = D2D1_ROUNDED_RECT { rect: b.d(), radiusX: rad, radiusY: rad };
        let go = || -> Result<()> { unsafe {
            let p = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: b.x + b.w * 0.45, Y: b.y }, endPoint: Vector2 { X: b.x + b.w * 0.55, Y: b.y + b.h } };
            self.rt.FillRoundedRectangle(&shape, &self.rt.CreateLinearGradientBrush(&p, Some(&look), &stops(&[(0.0, top, 1.0), (1.0, bottom, 1.0)])?)?);
            if sun {
                let p = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES { center: Vector2 { X: b.x + b.w * 0.88, Y: b.y }, gradientOriginOffset: Vector2 { X: 0.0, Y: 0.0 }, radiusX: 110.0, radiusY: 110.0 };
                self.rt.FillRoundedRectangle(&shape, &self.rt.CreateRadialGradientBrush(&p, Some(&look), &stops(&[(0.0, 0xFFEBD3, 0.95), (1.0, 0xFFEBD3, 0.0)])?)?);
            }
            Ok(())
        } };
        let _ = go();
        self.ring(b, rad, 1.0, white(0.45));
    }
    /// Gives the frame's memory back once nothing moves.
    pub fn rest(&self) { *self.buf.borrow_mut() = None; self.room.set((0, 0)); }
    /// The window is about to grow to this size: one bitmap serves all of its frames.
    pub fn reserve(&self, w: i32, h: i32) { *self.buf.borrow_mut() = None; self.room.set((w, h)); }
    /// Everything drawn from here on is this visible and this much lower.
    pub fn enter(&self, alpha: f32, down: f32) {
        self.alpha.set(alpha);
        self.down.set(self.snap(down));
        self.place(0.0, 0.0, 1.0);
    }
    pub fn snap(&self, v: f32) -> f32 { (v * self.scale).round() / self.scale }
    fn place(&self, x: f32, y: f32, k: f32) {
        let o = self.at.get();
        unsafe { self.rt.SetTransform(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: x + o.0, M32: y + o.1 + self.down.get() }); }
    }
    /// Whether any of `b` lies in the part being drawn.
    fn seen(&self, b: R) -> bool {
        let (d, y) = (self.dirty.get(), b.y + self.down.get());
        b.x < d.x + d.w + 2.0 && b.x + b.w > d.x - 2.0 && y < d.y + d.h + 2.0 && y + b.h > d.y - 2.0
    }
    /// The design's sky: pale blue to slate with a warm glow, see-through so Windows' blur shows behind it.
    /// Written straight into the bitmap, which takes a fraction of the time two gradient brushes need.
    fn sky(&self, b: &Buf, (x0, y0, w, h): (i32, i32, i32, i32), (fw, fh): (f32, f32), a: f32) {
        const N: usize = 2048;
        type S<'a> = &'a [(f32, u32, f32)];
        let at = |v: S, p: f32| -> [f32; 4] {
            let i = v.iter().position(|s| s.0 >= p).unwrap_or(v.len() - 1).max(1);
            let (l, r) = (v[i - 1], v[i]);
            let k = ((p - l.0) / (r.0 - l.0)).clamp(0.0, 1.0);
            let c = |s: u32| { let f = |c: u32| (c >> s & 255) as f32; f(l.1) + (f(r.1) - f(l.1)) * k };
            [c(16), c(8), c(0), l.2 + (r.2 - l.2) * k]
        };
        let mut t = self.lut.borrow_mut();
        if t.is_empty() {
            let blue: S = &[(0.0, 0xCBE8F8, a), (0.45, 0xAFDAEE, a), (0.75, 0x9CC6DB, a), (1.0, 0x98B6C5, a)];
            let sun: S = &[(0.0, 0xFFEBD3, 0.95), (0.45, 0xFCEAD6, 0.6), (1.0, 0xE6E9E6, 0.0)];
            for i in 0..N { t.push(at(blue, (i as f32 + 0.5) / N as f32)); }
            // Looked up by the square of the distance, which saves a root per pixel
            for i in 0..N { t.push(at(sun, ((i as f32 + 0.5) / N as f32).sqrt())); }
            for v in t.iter_mut() { for i in 0..3 { v[i] *= v[3]; } v[3] *= 255.0; }
        }
        let pack = |v: &[f32; 4]| ((v[3] + 0.5) as u32) << 24 | ((v[0] + 0.5) as u32) << 16 | ((v[1] + 0.5) as u32) << 8 | (v[2] + 0.5) as u32;
        let px = 1.0 / self.scale;
        let (dx, dy) = ((fw * 0.1).max(1.0), fh);
        let len = dx * dx + dy * dy;
        // The blue runs in slanted lines, so each row is the one above it, moved sideways: one strip holds them all
        let lean = dy / dx;
        let strip: Vec<u32> = (0..w as usize + (h as f32 * lean) as usize + 2).map(|i| {
            let p = (((x0 as f32 + i as f32 + 0.5) * px - fw * 0.45) * dx + (y0 as f32 + 0.5) * px * dy) / len;
            pack(&t[((p * N as f32) as i32).clamp(0, N as i32 - 1) as usize])
        }).collect();
        // The glow and how much of the blue it lets through, in 256ths
        let sun: Vec<(u32, u32)> = t[N..].iter().map(|v| (pack(v), 256 - (v[3] * 256.0 / 255.0 + 0.5) as u32)).collect();
        let (sx, sy, rad) = (fw * 0.73, fh * 0.2, (fh * 0.24).min(180.0));
        let q = N as f32 / (rad * rad);
        for row in 0..h {
            let line = unsafe { std::slice::from_raw_parts_mut(b.bits.add((row * b.w) as usize), w as usize) };
            line.copy_from_slice(&strip[(row as f32 * lean + 0.5) as usize..][..w as usize]);
            let v = (y0 + row) as f32 * px + px / 2.0 - sy;
            if v.abs() >= rad { continue; }
            let half = (rad * rad - v * v).sqrt();
            let lo = (((sx - half) * self.scale) as i32 - x0).clamp(0, w);
            let hi = (((sx + half) * self.scale) as i32 + 1 - x0).clamp(0, w);
            let mut u = (x0 + lo) as f32 * px + px / 2.0 - sx;
            for o in &mut line[lo as usize..hi.max(lo) as usize] {
                if let Some(&(s, k)) = sun.get(((u * u + v * v) * q) as usize) {
                    // Two colours at a time
                    *o = s + (((*o & 0xff00ff) * k + 0x800080) >> 8 & 0xff00ff) + (((*o >> 8 & 0xff00ff) * k + 0x800080) & 0xff00ff00);
                }
                u += px;
            }
        }
    }
    fn ink(&self, c: C) -> &ID2D1SolidColorBrush {
        let f = |s: u32| ((c.0 >> s) & 255) as f32 / 255.0;
        unsafe { self.br.SetColor(&D2D1_COLOR_F { r: f(16), g: f(8), b: f(0), a: c.1 * self.alpha.get() }) };
        &self.br
    }
    pub fn fill(&self, b: R, rad: f32, c: C) {
        if c.1 == 0.0 || !self.seen(b) { return; }
        unsafe { if rad > 0.0 { self.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: b.d(), radiusX: rad, radiusY: rad }, self.ink(c)) } else { self.rt.FillRectangle(&b.d(), self.ink(c)) } }
    }
    pub fn ring(&self, b: R, rad: f32, w: f32, c: C) { if c.1 > 0.0 && self.seen(b) { unsafe { self.rt.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: b.inset(w / 2.0).d(), radiusX: rad - w / 2.0, radiusY: rad - w / 2.0 }, self.ink(c), w, None) } } }
    /// Rounds only the chosen corners: left top, right top, right bottom, left bottom.
    pub fn fill_corners(&self, b: R, rad: f32, on: [bool; 4], c: C) {
        if !self.seen(b) { return; }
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
    /// 0 solid, 1 dashed, 2 dotted. `flow` moves the dashes along, in line widths.
    pub fn hline(&self, x: f32, x2: f32, y: f32, w: f32, style: u8, flow: f32, c: C) {
        if x2 <= x || !self.seen(r(x, y - w, x2 - x, w * 2.0)) { return; }
        let moved = (style == 1 && flow != 0.0).then(|| unsafe { self.d2.CreateStrokeStyle(&D2D1_STROKE_STYLE_PROPERTIES { startCap: D2D1_CAP_STYLE_FLAT, endCap: D2D1_CAP_STYLE_FLAT, dashCap: D2D1_CAP_STYLE_FLAT, lineJoin: D2D1_LINE_JOIN_ROUND, miterLimit: 10.0, dashStyle: D2D1_DASH_STYLE_CUSTOM, dashOffset: 3.0 - flow % 3.0 }, Some(&[2.0, 1.0])).ok() }).flatten();
        let s = match style { 0 => None, 1 => moved.as_ref().or(Some(&self.dash)), _ => Some(&self.dot) };
        let o = if style == 2 { w / 2.0 } else { 0.0 };
        unsafe { self.rt.DrawLine(Vector2 { X: x + o, Y: y }, Vector2 { X: x2 - o, Y: y }, self.ink(c), w, s) }
    }
    pub fn line(&self, a: (f32, f32), b: (f32, f32), w: f32, c: C) {
        if !self.seen(r(a.0.min(b.0) - w, a.1.min(b.1) - w, (a.0 - b.0).abs() + 2.0 * w, (a.1 - b.1).abs() + 2.0 * w)) { return; }
        unsafe { self.rt.DrawLine(Vector2 { X: a.0, Y: a.1 }, Vector2 { X: b.0, Y: b.1 }, self.ink(c), w, &self.round) }
    }
    pub fn circle(&self, x: f32, y: f32, rad: f32, w: f32, c: C) {
        if !self.seen(r(x - rad - w, y - rad - w, 2.0 * (rad + w), 2.0 * (rad + w))) { return; }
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
        if !m.contains_key(d) { if let Ok(g) = self.path(d) { // Open outlines have no bounds of their own, only as strokes
            let b = unsafe { g.GetWidenedBounds(w, &self.round, None, 0.25) }.unwrap_or(D2D_RECT_F { left: -99.0, top: -99.0, right: 199.0, bottom: 199.0 }); m.insert(d, (g, b)); } }
        let Some((g, b)) = m.get(d) else { return };
        if !self.seen(r(x + b.left * k - w, y + b.top * k - w, (b.right - b.left) * k + 2.0 * w, (b.bottom - b.top) * k + 2.0 * w)) { return; }
        unsafe {
            self.place(x, y, k);
            self.rt.DrawGeometry(g, self.ink(c), w, &self.round);
            self.place(0.0, 0.0, 1.0);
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
        // The same words are drawn many times while something moves
        let id = (s.to_string(), (size * 10.0) as u16, f, w.to_bits(), lh.to_bits(), wrap, al as u8);
        if let Some(t) = self.texts.borrow_mut().get_mut(&id) { t.1 = self.tick.get(); return Ok(t.0.clone()); }
        unsafe {
            let mut m = self.fmts.borrow_mut();
            let key = ((size * 10.0) as u16, f);
            if !m.contains_key(&key) {
                let (fam, col) = if f == F::Mono { (w!("Cascadia Mono"), None) } else { (w!("Roboto"), Some(self.fonts.cast::<IDWriteFontCollection>()?)) };
                let t = self.dw.CreateTextFormat(fam, col.as_ref(), if f == F::Med { DWRITE_FONT_WEIGHT_MEDIUM } else { DWRITE_FONT_WEIGHT_NORMAL }, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en"))?;
                let sign = self.dw.CreateEllipsisTrimmingSign(&t)?;
                m.insert(key, (t, sign));
            }
            let u: Vec<u16> = s.encode_utf16().collect();
            let l = self.dw.CreateTextLayout(&u, &m[&key].0, w.max(1.0), 10000.0)?;
            // Same baseline as a browser: line height split evenly around Roboto's ascent and descent
            l.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, lh, (lh - 1.1719 * size) / 2.0 + 0.9277 * size)?;
            l.SetWordWrapping(if wrap { DWRITE_WORD_WRAPPING_EMERGENCY_BREAK } else { DWRITE_WORD_WRAPPING_NO_WRAP })?;
            l.SetTextAlignment(match al { Al::L => DWRITE_TEXT_ALIGNMENT_LEADING, Al::Ce => DWRITE_TEXT_ALIGNMENT_CENTER, Al::Ri => DWRITE_TEXT_ALIGNMENT_TRAILING })?;
            if !wrap {
                l.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &m[&key].1)?;
            }
            self.texts.borrow_mut().insert(id, (l.clone(), self.tick.get()));
            Ok(l)
        }
    }
    /// One line, centred vertically in `b`, shortened with an ellipsis if needed.
    pub fn text(&self, s: &str, b: R, size: f32, f: F, c: C, al: Al) {
        if !self.seen(b) { return; }
        if let Ok(l) = self.layout(s, size, f, b.w, b.h, false, al) { unsafe { self.rt.DrawTextLayout(Vector2 { X: b.x, Y: b.y }, &l, self.ink(c), D2D1_DRAW_TEXT_OPTIONS_NONE) } }
    }
    /// Wrapped text. Returns its height; draws only when `c` is given.
    pub fn para(&self, s: &str, x: f32, y: f32, w: f32, size: f32, lh: f32, f: F, c: Option<C>, al: Al) -> f32 {
        let Ok(l) = self.layout(s, size, f, w, lh, true, al) else { return lh };
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe {
            let _ = l.GetMetrics(&mut m);
            if let Some(c) = c.filter(|_| self.seen(r(x, y, w, m.lineCount as f32 * lh))) { self.rt.DrawTextLayout(Vector2 { X: x, Y: y }, &l, self.ink(c), D2D1_DRAW_TEXT_OPTIONS_NONE); }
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
        let b = r(self.snap(cx - l.w / 2.0), self.snap(y), l.w, l.h);
        if !self.seen(b.inset(-10.0)) { return; }
        if l.plate { self.fill(b.inset(-10.0), 8.0, rgb(0x174B62)); }
        unsafe { self.rt.DrawBitmap(&l.bmp, Some(&b.d()), self.alpha.get(), D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None) }
    }
}
