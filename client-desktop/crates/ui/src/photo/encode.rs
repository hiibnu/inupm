//! Writes a small square as a JPEG. GPUI reads pictures but writes none. The
//! file holds only what a decoder needs: no name, no time, no place.

/// Pixels along a block.
const BLOCK: usize = 8;
/// Every coefficient of a block, from coarse to fine.
const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];
/// How coarse each coefficient becomes, from table K.1 of the standard, at a
/// quality of 88. Colour uses it too, which keeps faces clean.
const STEPS: [u8; 64] = [
    4, 3, 2, 4, 6, 10, 12, 15, 3, 3, 3, 5, 6, 14, 14, 13, 3, 3, 4, 6, 10, 14, 17, 13, 3, 4, 5, 7,
    12, 21, 19, 15, 4, 5, 9, 13, 16, 26, 25, 18, 6, 8, 13, 15, 19, 25, 27, 22, 12, 15, 19, 21, 25,
    29, 29, 24, 17, 22, 23, 24, 27, 24, 25, 24,
];

/// Symbols by the length of their code: how many there are of each length,
/// then the symbols. These are the tables K.3 and K.5 of the standard.
struct Codes {
    lengths: [u8; 16],
    symbols: &'static [u8],
}

const FLAT: Codes = Codes {
    lengths: [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0],
    symbols: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
};
const FINE: Codes = Codes {
    lengths: [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 125],
    symbols: &[
        0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61,
        0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xA1, 0x08, 0x23, 0x42, 0xB1, 0xC1, 0x15, 0x52,
        0xD1, 0xF0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0A, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x25,
        0x26, 0x27, 0x28, 0x29, 0x2A, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x43, 0x44, 0x45,
        0x46, 0x47, 0x48, 0x49, 0x4A, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x63, 0x64,
        0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x83,
        0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8A, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99,
        0x9A, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6,
        0xB7, 0xB8, 0xB9, 0xBA, 0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xD2, 0xD3,
        0xD4, 0xD5, 0xD6, 0xD7, 0xD8, 0xD9, 0xDA, 0xE1, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8,
        0xE9, 0xEA, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0xFA,
    ],
};

impl Codes {
    /// The code of every symbol and its length, by symbol.
    fn table(&self) -> [(u32, u32); 256] {
        let mut table = [(0, 0); 256];
        let mut symbols = self.symbols.iter();
        let mut code = 0;
        for (length, count) in (1..).zip(self.lengths) {
            for symbol in symbols.by_ref().take(count.into()) {
                table[usize::from(*symbol)] = (code, length);
                code += 1;
            }
            code <<= 1;
        }
        table
    }
}

/// Bits, the first one highest, as a JPEG has them.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    waiting: u32,
    count: u32,
}

impl Bits {
    /// At most 16 at once.
    fn push(&mut self, bits: u32, count: u32) {
        self.waiting = self.waiting << count | bits & ((1 << count) - 1);
        self.count += count;
        while self.count >= 8 {
            self.count -= 8;
            let [byte, ..] = (self.waiting >> self.count).to_le_bytes();
            self.bytes.push(byte);
            // Otherwise it would begin a segment.
            if byte == 0xFF {
                self.bytes.push(0);
            }
        }
    }
}

/// How many bits a number needs, and those bits: a negative one is counted from
/// the lowest of its length.
fn sized(number: i32) -> (u8, u32) {
    let size = u8::try_from(32 - number.unsigned_abs().leading_zeros()).unwrap_or(0);
    let shifted = if number < 0 {
        number + (1 << size) - 1
    } else {
        number
    };
    (size, shifted.cast_unsigned())
}

/// `cos(n * pi / 16)` times 4096.
fn cosine(n: usize) -> i32 {
    const QUARTER: [i32; 9] = [4096, 4017, 3784, 3406, 2896, 2276, 1567, 799, 0];
    match n % 32 {
        n @ 0..=8 => QUARTER[n],
        n @ 9..=16 => -QUARTER[16 - n],
        n @ 17..=24 => -QUARTER[n - 16],
        n => QUARTER[32 - n],
    }
}

/// How much of each wave is in a line of eight, times 4096 and the square root
/// of eight.
fn waves(line: [i32; BLOCK]) -> [i32; BLOCK] {
    std::array::from_fn(|wave| {
        if wave == 0 {
            return line.iter().sum::<i32>() * 4096;
        }
        let parts = line.iter().enumerate();
        let sum: i32 = parts
            .map(|(x, value)| value * cosine((2 * x + 1) * wave))
            .sum();
        // The square root of two.
        i32::try_from(i64::from(sum) * 5793 / 4096).unwrap_or(0)
    })
}

/// The coefficients of a block, coarse ones first, each in its steps.
fn coefficients(block: &[i32; 64]) -> [i32; 64] {
    let mut rows = [0; 64];
    for (y, line) in block.as_chunks::<BLOCK>().0.iter().enumerate() {
        for (x, value) in waves(*line).into_iter().enumerate() {
            // Room for the second round.
            rows[y * BLOCK + x] = value / 256;
        }
    }
    let mut all = [0; 64];
    for x in 0..BLOCK {
        let column = std::array::from_fn(|y| rows[y * BLOCK + x]);
        for (y, value) in waves(column).into_iter().enumerate() {
            all[y * BLOCK + x] = value;
        }
    }
    ZIGZAG.map(|at| {
        // 4096 and 4096 / 256 from the two rounds, and eight for the block.
        let step = i32::from(STEPS[at]) * 4096 * 16 * 8;
        (all[at] + all[at].signum() * step / 2) / step
    })
}

/// Brightness, blueness, and redness of a pixel, around zero.
fn tones([red, green, blue]: [u8; 3]) -> [i32; 3] {
    let [red, green, blue] = [red, green, blue].map(i32::from);
    [
        (299 * red + 587 * green + 114 * blue) / 1000 - 128,
        (-168_736 * red - 331_264 * green + 500_000 * blue) / 1_000_000,
        (500_000 * red - 418_688 * green - 81_312 * blue) / 1_000_000,
    ]
}

fn segment(file: &mut Vec<u8>, kind: u8, content: &[u8]) {
    file.extend([0xFF, kind]);
    let length = u16::try_from(content.len() + 2).unwrap_or(u16::MAX);
    file.extend(length.to_be_bytes());
    file.extend(content);
}

/// A JPEG of a square, whose side is a multiple of eight.
pub fn jpeg(side: u16, pixels: &[[u8; 3]]) -> Vec<u8> {
    let width = usize::from(side);
    let mut file = vec![0xFF, 0xD8];
    segment(&mut file, 0xE0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    let mut steps = vec![0];
    steps.extend(ZIGZAG.map(|at| STEPS[at]));
    segment(&mut file, 0xDB, &steps);
    let [high, low] = side.to_be_bytes();
    // Three components of the same size with the same table of steps.
    let frame = [
        8, high, low, high, low, 3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0,
    ];
    segment(&mut file, 0xC0, &frame);
    for (kind, codes) in [(0x00, &FLAT), (0x10, &FINE)] {
        let content = [&[kind], &codes.lengths[..], codes.symbols].concat();
        segment(&mut file, 0xC4, &content);
    }
    segment(&mut file, 0xDA, &[3, 1, 0, 2, 0, 3, 0, 0, 63, 0]);

    let codes = [FLAT.table(), FINE.table()];
    let mut bits = Bits::default();
    let mut last = [0; 3];
    for top in (0..width).step_by(BLOCK) {
        for left in (0..width).step_by(BLOCK) {
            let block: [_; 64] = std::array::from_fn(|ix| {
                tones(pixels[(top + ix / BLOCK) * width + left + ix % BLOCK])
            });
            for (tone, last) in last.iter_mut().enumerate() {
                let all = coefficients(&block.map(|pixel| pixel[tone]));
                write_block(&mut bits, &all, last, &codes);
            }
        }
    }
    // Ones fill the last byte.
    bits.push(0x7F, 7);
    file.extend(bits.bytes);
    file.extend([0xFF, 0xD9]);
    file
}

fn write_block(
    bits: &mut Bits,
    all: &[i32; 64],
    last: &mut i32,
    [flat, fine]: &[[(u32, u32); 256]; 2],
) {
    let mut push = |table: &[(u32, u32); 256], symbol: u8, value: u32, size: u8| {
        let (code, length) = table[usize::from(symbol)];
        bits.push(code, length);
        bits.push(value, size.into());
    };
    let (size, value) = sized(all[0] - *last);
    *last = all[0];
    push(flat, size, value, size);
    let mut zeros = 0;
    for number in &all[1..] {
        if *number == 0 {
            zeros += 1;
            continue;
        }
        while zeros > 15 {
            push(fine, 0xF0, 0, 0);
            zeros -= 16;
        }
        let (size, value) = sized(*number);
        push(fine, zeros << 4 | size, value, size);
        zeros = 0;
    }
    if zeros > 0 {
        push(fine, 0, 0, 0);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui_kit::{Image, ImageFormat, SvgRenderer};

    use super::*;

    /// How far each channel is off at most, after a picture went through a file.
    fn worst(side: u16, pixels: &[[u8; 3]]) -> (u8, usize) {
        let file = jpeg(side, pixels);
        let weight = file.len();
        let image = Image::from_bytes(ImageFormat::Jpeg, file);
        let image = image.to_image_data(SvgRenderer::new(Arc::new(())));
        let image = image.expect("a picture that others can read");
        let shape = image.size(0);
        assert_eq!((shape.width.0, shape.height.0), (side.into(), side.into()));
        let shown = image.as_bytes(0).expect("a frame").as_chunks::<4>().0;
        let off = pixels.iter().zip(shown).flat_map(|(pixel, shown)| {
            let [blue, green, red, _] = *shown;
            [(pixel[0], red), (pixel[1], green), (pixel[2], blue)]
        });
        (off.map(|(a, b)| a.abs_diff(b)).max().unwrap_or(0), weight)
    }

    fn drawn(side: u16, colour: impl Fn(u16, u16) -> [u8; 3]) -> Vec<[u8; 3]> {
        let places = (0..side).flat_map(|y| (0..side).map(move |x| (x, y)));
        places.map(|(x, y)| colour(x, y)).collect()
    }

    fn byte(number: u16) -> u8 {
        u8::try_from(number).unwrap_or(u8::MAX)
    }

    #[test]
    fn plain_colours_come_back_as_they_were() {
        for colour in [
            [0, 0, 0],
            [255, 255, 255],
            [255, 0, 0],
            [0, 255, 0],
            [0, 0, 255],
            [201, 154, 120],
        ] {
            let (off, size) = worst(256, &drawn(256, |_, _| colour));
            assert!(off <= 4, "{colour:?} is {off} off");
            assert!(size < 6_000);
        }
    }

    #[test]
    fn soft_shades_stay_close_and_small() {
        let photo = drawn(256, |x, y| [byte(x), byte(y), byte(u16::midpoint(x, y))]);
        let (off, size) = worst(256, &photo);
        assert!(off <= 8, "{off} off");
        assert!(size < 16_000, "{size} bytes");
    }

    #[test]
    fn the_hardest_picture_still_can_be_read() {
        // Every pixel differs from the next as much as it can, so all sizes of
        // codes and long runs of bits appear.
        let mut random = 7_u32;
        let mut next = || {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            if random >> 31 == 0 { 0 } else { 255 }
        };
        let noise: Vec<_> = (0..256 * 256).map(|_| [next(), next(), next()]).collect();
        let (_, size) = worst(256, &noise);
        assert!(size < 256 * 1024, "{size} bytes");
        let board = drawn(256, |x, y| [byte((x + y) % 2 * 255); 3]);
        assert!(worst(256, &board).0 <= 40);
    }

    #[test]
    fn a_file_says_nothing_but_the_picture() {
        let file = jpeg(8, &drawn(8, |_, _| [90, 90, 90]));
        let marks = file.windows(2).filter(|it| it[0] == 0xFF && it[1] != 0);
        let marks: Vec<_> = marks.map(|it| it[1]).collect();
        assert_eq!(marks, [0xD8, 0xE0, 0xDB, 0xC0, 0xC4, 0xC4, 0xDA, 0xD9]);
    }
}
