use crate::design::{Backdrop, Badge, Crown, Design, Eyes, Mouth, Noise, Palette, Shell};
use std::{
    f32::consts::{PI, TAU},
    fs::{self, OpenOptions},
    io::Write,
    path::{Component, Path as FilePath, Prefix},
};
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, Path, PathBuilder,
    Pixmap, Point, Rect, SpreadMode, Stroke, Transform,
};

pub const SIZES: [u32; 5] = [128, 256, 512, 1024, 2048];
pub const PREVIEW: u32 = 512;

pub fn colors(palette: Palette) -> [u32; 6] {
    match palette {
        Palette::Lagoon => [0x78f1cf, 0x2daba8, 0xffbc58, 0x1b2646, 0x3b80a3, 0x14274d],
        Palette::Berry => [0xddadff, 0x9862cf, 0xff879d, 0x2d194c, 0xf78aab, 0x632c89],
        Palette::Honey => [0xffdf7d, 0xe47c32, 0x9ff3cc, 0x402137, 0xf9a04e, 0x9c3970],
        Palette::Fern => [0xb9ee89, 0x46ad76, 0xff9257, 0x163543, 0x85cab4, 0x186273],
        Palette::Moon => [0xe1f5ff, 0x81abd8, 0x98efff, 0x22294c, 0x8f8ad3, 0x293163],
        Palette::Ember => [0xff9c82, 0xd84452, 0xffe48d, 0x3c213a, 0xe86764, 0x501c4e],
    }
}

fn tint(rgb: u32, alpha: u8) -> Color {
    Color::from_rgba8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, alpha)
}

fn rgb(hex: u32) -> Color {
    tint(hex, 255)
}

#[derive(Clone, Copy)]
struct Inks {
    enamel: Color,
    shadow: Color,
    accent: Color,
    line: Color,
    sky: Color,
    deep: Color,
    light: Color,
}

impl From<Palette> for Inks {
    fn from(palette: Palette) -> Self {
        let [enamel, shadow, accent, line, sky, deep] = colors(palette).map(rgb);
        Self {
            enamel,
            shadow,
            accent,
            line,
            sky,
            deep,
            light: rgb(0xfff7da),
        }
    }
}

fn path(draw: impl FnOnce(&mut PathBuilder)) -> Path {
    let mut p = PathBuilder::new();
    draw(&mut p);
    p.finish().expect("nonempty vector primitive")
}

fn polygon(points: &[(f32, f32)]) -> Path {
    path(|p| {
        p.move_to(points[0].0, points[0].1);
        for &(x, y) in &points[1..] {
            p.line_to(x, y);
        }
        p.close();
    })
}

fn round_box([x, y, w, h]: [f32; 4], r: f32) -> Path {
    let r = r.min(w * 0.5).min(h * 0.5);
    path(|p| {
        p.move_to(x + r, y);
        p.line_to(x + w - r, y);
        p.quad_to(x + w, y, x + w, y + r);
        p.line_to(x + w, y + h - r);
        p.quad_to(x + w, y + h, x + w - r, y + h);
        p.line_to(x + r, y + h);
        p.quad_to(x, y + h, x, y + h - r);
        p.line_to(x, y + r);
        p.quad_to(x, y, x + r, y);
        p.close();
    })
}

fn oval(x: f32, y: f32, rx: f32, ry: f32) -> Path {
    path(|p| p.push_oval(Rect::from_xywh(x - rx, y - ry, rx * 2., ry * 2.).unwrap()))
}

fn star(x: f32, y: f32, radius: f32, tips: usize) -> Path {
    let points: Vec<_> = (0..2 * tips)
        .map(|i| {
            let angle = -PI / 2. + i as f32 * PI / tips as f32;
            let r = if i % 2 == 0 {
                radius
            } else if tips == 4 {
                radius * 0.38
            } else {
                radius * 0.55
            };
            (x + r * angle.cos(), y + r * angle.sin())
        })
        .collect();
    polygon(&points)
}

struct Canvas {
    map: Pixmap,
    transform: Transform,
    inks: Inks,
}

impl Canvas {
    fn fill(&mut self, shape: &Path, color: Color) {
        let mut paint = Paint::default();
        paint.set_color(color);
        self.map
            .fill_path(shape, &paint, FillRule::Winding, self.transform, None);
    }

    fn gradient(&mut self, shape: &Path, top: Color, bottom: Color) {
        let b = shape.bounds();
        let paint = Paint {
            shader: LinearGradient::new(
                Point::from_xy(b.left(), b.top()),
                Point::from_xy(b.left() + b.width() * 0.32, b.bottom()),
                vec![GradientStop::new(0., top), GradientStop::new(1., bottom)],
                SpreadMode::Pad,
                Transform::identity(),
            )
            .unwrap(),
            ..Default::default()
        };
        self.map
            .fill_path(shape, &paint, FillRule::Winding, self.transform, None);
    }

    fn stroke(&mut self, shape: &Path, color: Color, width: f32) {
        let mut paint = Paint::default();
        paint.set_color(color);
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        self.map
            .stroke_path(shape, &paint, &stroke, self.transform, None);
    }

    fn plate(&mut self, shape: &Path, color: Color, width: f32) {
        self.fill(shape, color);
        self.stroke(shape, self.inks.line, width);
    }

    fn line(&mut self, start: (f32, f32), end: (f32, f32), color: Color, width: f32) {
        self.stroke(
            &path(|p| {
                p.move_to(start.0, start.1);
                p.line_to(end.0, end.1);
            }),
            color,
            width,
        );
    }

    fn dot(&mut self, x: f32, y: f32, radius: f32, color: Color) {
        self.fill(&oval(x, y, radius, radius), color);
    }

    fn background(&mut self, style: Backdrop, mut noise: Noise) {
        let c = self.inks;
        match style {
            Backdrop::Clear => return,
            Backdrop::Solid => self.map.fill(c.sky),
            _ => self.gradient(&round_box([-1., -1., 514., 514.], 0.), c.sky, c.deep),
        }
        let pearl = tint(0xffffff, 46);
        match style {
            Backdrop::Orbit => {
                self.fill(&oval(256., 250., 199., 199.), tint(0xffffff, 24));
                self.stroke(&oval(256., 250., 200., 200.), pearl, 3.);
                self.stroke(&oval(256., 250., 222., 222.), pearl, 2.);
                for i in 0..25 {
                    let a = i as f32 / 25. * TAU + noise.range(-0.08, 0.08);
                    let r = noise.range(196., 246.);
                    let x = 256. + a.cos() * r;
                    let y = 256. + a.sin() * r;
                    if i % 3 == 0 {
                        self.fill(&star(x, y, noise.range(6., 14.), 4), c.light);
                    } else {
                        self.dot(x, y, noise.range(1.8, 4.), tint(0xffffff, 160));
                    }
                }
            }
            Backdrop::Bubbles => {
                for i in 0..27 {
                    let x = noise.range(-10., 522.);
                    let y = noise.range(-10., 522.);
                    let r = noise.range(9., 65.);
                    let bubble = oval(x, y, r, r);
                    if i % 3 == 1 {
                        self.fill(&bubble, tint(0xffffff, 24));
                    }
                    self.stroke(&bubble, pearl, 2.5);
                    self.dot(x - r * 0.45, y - r * 0.45, r * 0.13, tint(0xffffff, 110));
                }
            }
            Backdrop::Stripes => {
                for i in -8..10 {
                    let x = i as f32 * 72.;
                    self.line((x, -24.), (x + 395., 536.), tint(0xffffff, 28), 29.);
                }
                self.stroke(&oval(256., 256., 211., 211.), pearl, 7.);
            }
            _ => {}
        }
        self.fill(&oval(256., 459., 104., 11.), tint(0x181735, 60));
        self.fill(&oval(256., 459., 68., 6.), tint(0x181735, 40));
    }

    fn arms(&mut self, lift: f32) {
        let c = self.inks;
        for s in [-1., 1.] {
            let x = 256. + 144. * s;
            let y = 365. + s * lift;
            let elbow = path(|p| {
                p.move_to(256. + 76. * s, 350.);
                p.quad_to(256. + 106. * s, 400. + s * lift, x, y);
            });
            self.stroke(&elbow, c.line, 31.);
            self.stroke(&elbow, c.shadow, 16.);
            self.plate(&oval(x, y, 26., 28.), c.enamel, 8.);
            self.dot(x, y, 14., c.line);
            self.dot(x, y, 8., c.accent);
            self.line((x - 10., y - 14.), (x - 5., y - 17.), c.light, 4.);
        }
    }

    fn body(&mut self, badge: Badge) {
        let c = self.inks;
        let shell = path(|p| {
            p.move_to(190., 299.);
            p.line_to(322., 299.);
            p.quad_to(354., 319., 344., 381.);
            p.quad_to(340., 433., 290., 433.);
            p.line_to(222., 433.);
            p.quad_to(172., 433., 168., 381.);
            p.quad_to(158., 319., 190., 299.);
            p.close();
        });
        self.plate(&shell, c.shadow, 9.);
        self.fill(&round_box([178., 309., 156., 104.], 45.), c.enamel);
        self.fill(&round_box([183., 313., 146., 32.], 15.), c.shadow);
        for side in [-1., 1.] {
            let x = 256. + side * 62.;
            self.line((x - 4., 373.), (x + 4., 373.), c.line, 5.);
            self.line((x - 4., 386.), (x + 4., 386.), c.line, 5.);
        }
        self.dot(256., 377., 41., c.line);
        self.dot(256., 377., 34., c.accent);
        self.dot(256., 377., 28., c.line);
        let (x, y) = (256., 377.);
        match badge {
            Badge::Star => self.fill(&star(x, y, 20., 5), c.light),
            Badge::Bolt => self.fill(
                &polygon(&[
                    (256., 357.),
                    (269., 357.),
                    (260., 373.),
                    (273., 373.),
                    (249., 398.),
                    (253., 381.),
                    (240., 381.),
                ]),
                c.accent,
            ),
            Badge::Leaf => {
                let leaf = path(|p| {
                    p.move_to(244., 389.);
                    p.quad_to(230., 363., 271., 361.);
                    p.quad_to(272., 395., 244., 389.);
                    p.close();
                });
                self.fill(&leaf, c.enamel);
                self.line((242., 391.), (260., 373.), c.line, 3.);
            }
            Badge::Gem => {
                self.fill(
                    &polygon(&[(x, y - 21.), (x + 18., y), (x, y + 21.), (x - 18., y)]),
                    c.accent,
                );
                self.fill(
                    &polygon(&[(x, y - 21.), (x, y + 21.), (x - 18., y)]),
                    c.light,
                );
            }
            Badge::Dots => {
                for dx in [-14., 0., 14.] {
                    self.dot(x + dx, y, 5., c.light);
                }
            }
        }
    }

    fn crown(&mut self, style: Crown, lean: f32) {
        let c = self.inks;
        match style {
            Crown::Plain => {}
            Crown::Sprout => {
                let x = 256. + lean;
                let stem = path(|p| {
                    p.move_to(256., 131.);
                    p.quad_to(251., 101., x, 88.);
                });
                self.stroke(&stem, c.line, 17.);
                self.stroke(&stem, c.accent, 6.);
                for side in [-1., 1.] {
                    let tip = x + side * 61.;
                    let top = if side < 0. { 52. } else { 34. };
                    let leaf = path(|p| {
                        p.move_to(x, 91.);
                        p.quad_to(x - side * 2., top, tip, top);
                        p.quad_to(tip - side * 4., 99., x, 91.);
                        p.close();
                    });
                    self.plate(&leaf, if side < 0. { c.enamel } else { c.accent }, 7.);
                    self.line(
                        (x, 91.),
                        (x + side * 31., (top + 91.) * 0.5 + 3.),
                        c.line,
                        4.,
                    );
                }
            }
            Crown::Beacon | Crown::Twin => {
                let sides: &[f32] = if style == Crown::Twin {
                    &[-1., 1.]
                } else {
                    &[0.]
                };
                for &s in sides {
                    let x = 256. + 87. * s + lean;
                    let y = 61. + s.abs() * 10.;
                    let r = 24. - s.abs() * 5.;
                    let base = (256. + 54. * s, 137.);
                    self.line(base, (x, y), c.line, 19.);
                    self.line(base, (x, y), c.light, 6.);
                    self.plate(&oval(x, y, r, r), c.accent, 8.);
                    self.dot(x - 6., y - 6., r / 4., c.light);
                }
            }
            Crown::Fins => {
                for s in [-1., 1.] {
                    let x = 256. + s * 151.;
                    let tip = x + s * 20.;
                    let top = 74. + s * lean;
                    let fin = path(|p| {
                        p.move_to(x, 209.);
                        p.quad_to(tip + s * 30., 145., tip, top);
                        p.quad_to(x - s * 48., 100., x - s * 69., 151.);
                        p.close();
                    });
                    self.plate(&fin, c.enamel, 9.);
                    self.fill(
                        &polygon(&[(x, 164.), (tip - s * 8., top + 33.), (x - s * 39., 156.)]),
                        c.accent,
                    );
                }
            }
        }
    }

    fn pods(&mut self) {
        let c = self.inks;
        for s in [-1., 1.] {
            let x = 256. + s * 152.;
            self.plate(&round_box([x - 25., 185., 50., 86.], 23.), c.shadow, 8.);
            self.plate(
                &round_box([x - 26. + s * 8., 194., 44., 63.], 19.),
                c.accent,
                7.,
            );
            self.line((x + s * 7., 216.), (x + s * 7., 234.), c.line, 6.);
        }
    }

    fn head(&mut self, shell: Shell) {
        let c = self.inks;
        let shape = |dy: f32| match shell {
            Shell::Bubble => round_box([106., 112. + dy, 300., 202.], 101.),
            Shell::Boxy => round_box([111., 110. + dy, 290., 204.], 47.),
            Shell::Facet => polygon(&[
                (157., 110. + dy),
                (355., 110. + dy),
                (404., 159. + dy),
                (404., 264. + dy),
                (355., 314. + dy),
                (157., 314. + dy),
                (108., 264. + dy),
                (108., 159. + dy),
            ]),
            Shell::Dome => path(|p| {
                p.move_to(108., 231. + dy);
                p.cubic_to(108., 42. + dy, 404., 42. + dy, 404., 231. + dy);
                p.quad_to(404., 314. + dy, 327., 314. + dy);
                p.line_to(185., 314. + dy);
                p.quad_to(108., 314. + dy, 108., 231. + dy);
                p.close();
            }),
        };
        self.plate(&shape(16.), c.shadow, 9.);
        self.plate(&shape(0.), c.enamel, 9.);
        if shell == Shell::Dome {
            self.stroke(
                &path(|p| {
                    p.move_to(162., 141.);
                    p.quad_to(202., 102., 254., 105.);
                }),
                tint(0xffffff, 175),
                9.,
            );
        } else {
            self.line((184., 130.), (226., 130.), tint(0xffffff, 190), 8.);
            self.dot(240., 130., 4., tint(0xffffff, 190));
        }
        for dx in [-12., 0., 12.] {
            self.line((304. + dx, 135.), (306. + dx, 142.), c.shadow, 5.);
        }
    }

    fn face(&mut self, eyes: Eyes, mouth: Mouth, shift: f32, distance: f32) {
        let c = self.inks;
        let x = 256. + shift;
        self.fill(&round_box([x - 123., 157., 246., 137.], 66.), c.shadow);
        let visor = round_box([x - 119., 160., 238., 128.], 61.);
        self.gradient(&visor, rgb(0x323a62), c.line);
        self.stroke(&visor, c.line, 7.);
        self.stroke(
            &path(|p| {
                p.move_to(x - 97., 197.);
                p.quad_to(x - 89., 176., x - 62., 176.);
            }),
            tint(0xffffff, 62),
            6.,
        );
        for side in [-1., 1.] {
            let eye = x + side * distance;
            let y = 215.;
            let style = if eyes == Eyes::Wink && side < 0. {
                Eyes::Round
            } else {
                eyes
            };
            match style {
                Eyes::Round => {
                    self.fill(&oval(eye, y, 17., 21.), c.light);
                    self.fill(&oval(eye + shift * 0.3, y + 1., 9., 13.), c.line);
                    self.dot(eye - 3., y - 6., 4., c.light);
                }
                Eyes::Joy | Eyes::Wink => {
                    self.stroke(
                        &path(|p| {
                            p.move_to(eye - 16., 222.);
                            p.quad_to(eye, 196., eye + 16., 222.);
                        }),
                        c.light,
                        9.,
                    );
                }
                Eyes::Spark => self.fill(&star(eye, y, 24., 4), c.light),
                Eyes::Pixel => {
                    self.fill(&round_box([eye - 10., 198., 20., 34.], 4.), c.light);
                    self.fill(&round_box([eye - 5., 203., 9., 9.], 1.), c.accent);
                }
            }
            let cheek = x + side * 76.;
            for dx in [-5., 5.] {
                self.line(
                    (cheek + dx - 2., 249.),
                    (cheek + dx + 2., 241.),
                    c.accent,
                    5.,
                );
            }
        }
        match mouth {
            Mouth::Smile => self.stroke(
                &path(|p| {
                    p.move_to(x - 22., 246.);
                    p.quad_to(x, 270., x + 22., 246.);
                }),
                c.light,
                7.,
            ),
            Mouth::Wave => self.stroke(
                &path(|p| {
                    p.move_to(x - 24., 247.);
                    p.quad_to(x - 13., 262., x, 246.);
                    p.quad_to(x + 13., 262., x + 24., 247.);
                }),
                c.light,
                6.,
            ),
            Mouth::Calm => self.line((x - 13., 250.), (x + 13., 250.), c.light, 6.),
            Mouth::Ooh => self.stroke(&oval(x, 249., 9., 11.), c.light, 6.),
        }
    }
}

pub fn render(design: Design, side: u32) -> Result<Pixmap, String> {
    if !SIZES.contains(&side) {
        return Err("Choose an available PNG size.".into());
    }
    let scale = side as f32 / 512.;
    let f = design.features;
    let mut canvas = Canvas {
        map: Pixmap::new(side, side).ok_or("Cannot allocate the preview.")?,
        transform: Transform::from_scale(scale, scale),
        inks: f.palette.into(),
    };
    // Keep the pose independent of the backdrop's decorative details.
    canvas.background(f.background, Noise::new(design.seed ^ 0x4433));
    let mut noise = Noise::new(design.seed);
    let bob = noise.range(-8., 8.);
    canvas.transform = Transform::from_row(scale, 0., 0., scale, 0., bob * scale);
    canvas.arms(noise.range(-30., 30.));
    canvas.body(f.badge);
    canvas.crown(f.crown, noise.range(-20., 20.));
    canvas.pods();
    canvas.head(f.shell);
    canvas.face(
        f.eyes,
        f.mouth,
        noise.range(-11., 11.),
        noise.range(43., 55.),
    );
    Ok(canvas.map)
}

pub fn export(path: &FilePath, design: Design, side: u32) -> Result<(), String> {
    if matches!(path.components().next(), Some(Component::Prefix(p)) if !matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        || path
            .file_name()
            .is_some_and(|s| s.to_string_lossy().contains(':'))
    {
        return Err("Choose a local file on a Windows drive.".into());
    }
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
    {
        return Err("Choose a filename ending in .png.".into());
    }
    let bytes = render(design, side)?
        .encode_png()
        .map_err(|e| format!("Could not encode PNG: {e}"))?;
    let pending = path.with_added_extension(format!("{}-writing", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&pending)
        .map_err(|e| format!("Cannot start PNG export: {e}"))?;
    let result = file.write_all(&bytes).and_then(|()| file.sync_all());
    drop(file);
    result
        .and_then(|()| fs::rename(&pending, path))
        .map_err(|e| {
            let _ = fs::remove_file(&pending);
            format!("Could not save PNG: {e}")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawing_is_reproducible_and_every_control_changes_pixels() {
        let design = Design::default();
        let image = render(design, 128).unwrap();
        assert_eq!(image.data(), render(design, 128).unwrap().data());
        assert_ne!(
            image.data(),
            render(design.variation(), 128).unwrap().data()
        );
        let differs = |d: Design| render(d, 128).unwrap().data() != image.data();
        macro_rules! check {
            ($field:ident, $kind:ident) => {
                for &v in $kind::ALL {
                    let mut alt = design;
                    alt.features.$field = v;
                    assert_eq!(differs(alt), v != design.features.$field, "{v:?}");
                }
            };
        }
        check!(palette, Palette);
        check!(shell, Shell);
        check!(crown, Crown);
        check!(eyes, Eyes);
        check!(mouth, Mouth);
        check!(badge, Badge);
        check!(background, Backdrop);
        assert!(render(design, 8192).is_err());
    }

    #[test]
    fn transparent_png_has_real_alpha_and_matches_the_preview_renderer() {
        let mut design = Design::default();
        design.features.background = Backdrop::Clear;
        let path = std::path::PathBuf::from("src")
            .join(format!(".avatar-test-{}.png", std::process::id()));
        assert!(export(&path.with_extension("txt"), design, 128).is_err());
        export(&path, design, 256).unwrap();
        let bytes = fs::read(&path).unwrap();
        fs::remove_file(path).unwrap();
        let png = Pixmap::decode_png(&bytes).unwrap();
        assert_eq!((png.width(), png.height()), (256, 256));
        assert_eq!(png.pixel(0, 0).unwrap().alpha(), 0);
        assert_eq!(png.pixel(128, 128).unwrap().alpha(), 255);
        let preview = render(design, 256).unwrap();
        assert_eq!(png.pixel(128, 128), preview.pixel(128, 128));
        assert!(png.pixels().iter().any(|p| (1..255).contains(&p.alpha())));
    }
}
