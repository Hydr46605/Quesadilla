const WIDTH: usize = 540;
const HEIGHT: usize = 144;
const GLYPHS: &[(u8, [u8; 7])] = &[
    (b'A', [14, 17, 17, 31, 17, 17, 17]),
    (b'C', [15, 16, 16, 16, 16, 16, 15]),
    (b'D', [30, 17, 17, 17, 17, 17, 30]),
    (b'E', [31, 16, 16, 30, 16, 16, 31]),
    (b'F', [31, 16, 16, 30, 16, 16, 16]),
    (b'H', [17, 17, 17, 31, 17, 17, 17]),
    (b'J', [31, 2, 2, 2, 2, 18, 12]),
    (b'K', [17, 18, 20, 24, 20, 18, 17]),
    (b'M', [17, 27, 21, 21, 17, 17, 17]),
    (b'N', [17, 25, 25, 21, 19, 19, 17]),
    (b'P', [30, 17, 17, 30, 16, 16, 16]),
    (b'R', [30, 17, 17, 30, 20, 18, 17]),
    (b'T', [31, 4, 4, 4, 4, 4, 4]),
    (b'U', [17, 17, 17, 17, 17, 17, 14]),
    (b'W', [17, 17, 17, 21, 21, 21, 10]),
    (b'X', [17, 17, 10, 4, 10, 17, 17]),
    (b'Y', [17, 17, 10, 4, 4, 4, 4]),
    (b'3', [30, 1, 1, 14, 1, 1, 30]),
    (b'4', [2, 6, 10, 18, 31, 2, 2]),
    (b'6', [14, 16, 16, 30, 17, 17, 14]),
    (b'7', [31, 1, 2, 4, 8, 8, 8]),
    (b'9', [14, 17, 17, 15, 1, 1, 14]),
];

pub(super) fn generate() -> Result<(String, Vec<u8>), png::EncodingError> {
    let mut pixels = vec![18u8; WIDTH * HEIGHT];
    for _ in 0..1300 {
        let p = rand::random_range(0..pixels.len());
        pixels[p] = rand::random_range(50..155);
    }
    for _ in 0..5 {
        let phase = rand::random_range(0.0..6.3_f32);
        let y = rand::random_range(28..112);
        for x in 0..WIDTH {
            let row = (y as f32 + 24.0 * (phase + x as f32 / 55.).sin()) as usize;
            pixels[row * WIDTH + x] = 98;
        }
    }
    let mut answer = String::with_capacity(6);
    for i in 0..6 {
        let (letter, shape) = GLYPHS[rand::random_range(0..GLYPHS.len())];
        answer.push(letter as char);
        let top = rand::random_range(18..47);
        let left: usize = rand::random_range(36..47) + i * 81;
        let slope = rand::random_range(-12..13);
        for y in 0..77 {
            let offset = (slope * (y as i32 - 38) / 77) as isize;
            for x in 0..55 {
                if shape[y / 11] & (16 >> (x / 11)) != 0 {
                    let col = (left + x).saturating_add_signed(offset);
                    pixels[(top + y) * WIDTH + col] = 242;
                }
            }
        }
    }
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, WIDTH as u32, HEIGHT as u32);
    encoder.set_color(png::ColorType::Grayscale);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&pixels)?;
    writer.finish()?;
    Ok((answer, bytes))
}
