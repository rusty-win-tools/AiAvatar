type Segment = (i16, i16, i16, i16);

pub(super) fn design(_name: &str) -> ([u8; 3], &'static [Segment]) {
    let color = [255, 148, 207];
    let lines: &[Segment] = &[
        (14, 52, 15, 46),
        (15, 46, 21, 41),
        (21, 41, 29, 39),
        (29, 39, 37, 41),
        (37, 41, 43, 46),
        (43, 46, 44, 52),
        (17, 25, 20, 17),
        (20, 17, 28, 14),
        (28, 14, 36, 17),
        (36, 17, 40, 25),
        (40, 25, 37, 33),
        (37, 33, 29, 36),
        (29, 36, 21, 33),
        (21, 33, 17, 25),
        (48, 9, 50, 15),
        (50, 15, 56, 17),
        (56, 17, 50, 19),
        (50, 19, 48, 25),
        (48, 25, 46, 19),
        (46, 19, 40, 17),
        (40, 17, 46, 15),
        (46, 15, 48, 9),
    ];
    (color, lines)
}

pub fn pixels(name: &str) -> Vec<u8> {
    let (color, lines) = design(name);
    let mut pixels = Vec::with_capacity(64 * 64 * 4);
    for y in 0..64 {
        for x in 0..64 {
            let (x, y) = (x as f32, y as f32);
            let outside = (x - x.clamp(14., 49.)).hypot(y - y.clamp(14., 49.)) > 14.;
            let distance = lines
                .iter()
                .map(|&(x1, y1, x2, y2)| {
                    let (a, b) = (x - x1 as f32, y - y1 as f32);
                    let (dx, dy) = ((x2 - x1) as f32, (y2 - y1) as f32);
                    let p = ((a * dx + b * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
                    (a - dx * p).hypot(b - dy * p)
                })
                .fold(64., f32::min);
            let coverage = (2.65 - distance).clamp(0., 1.);
            for (bg, fg) in [17u8, 26, 40].iter().zip(color) {
                pixels.push((*bg as f32 * (1. - coverage) + fg as f32 * coverage) as u8);
            }
            pixels.push(if outside { 0 } else { 255 });
        }
    }
    pixels
}
