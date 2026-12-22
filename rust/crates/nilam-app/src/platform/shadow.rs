//! A soft black shadow around whatever was drawn, for text on bare wallpaper.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    /// How far it reaches.
    pub radius: f32,
    pub opacity: f32,
}

impl Shadow {
    pub(super) fn scaled(self, scale: f32) -> Self {
        Self {
            radius: self.radius * scale,
            ..self
        }
    }
}

const BYTES_PER_PIXEL: usize = 4;
const ALPHA: usize = 3;

/// Puts the shadow of what is drawn underneath it.
///
/// `pixels` are premultiplied, `stride` pixels to a row, of which the top left
/// `width` by `height` are used. The shadow is black and what is above it is
/// premultiplied, so only the alpha of a pixel ever changes.
pub(super) fn cast(pixels: &mut [u8], stride: usize, (width, height): (usize, usize), shadow: Shadow) {
    if width == 0 || height == 0 {
        return;
    }
    let at = |x: usize, y: usize| (y * stride + x) * BYTES_PER_PIXEL + ALPHA;
    let mut soft: Vec<f32> = (0..width * height)
        .map(|i| f32::from(pixels[at(i % width, i / width)]))
        .collect();
    blur(&mut soft, width, height, shadow.radius);
    for (i, shade) in soft.into_iter().enumerate() {
        let alpha = &mut pixels[at(i % width, i / width)];
        let above = f32::from(*alpha);
        let below = shade * shadow.opacity * (1.0 - above / 255.0);
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 255")]
        let sum = (above + below).round().clamp(0.0, 255.0) as u8;
        *alpha = sum;
    }
}

/// A Gaussian blur that is as good as gone at `radius`.
fn blur(values: &mut [f32], width: usize, height: usize, radius: f32) {
    /// The standard deviation, as a part of the radius.
    const SPREAD: f32 = 1.0 / 3.0;
    let kernel = kernel(radius, radius * SPREAD);
    let mut turned = vec![0.0; values.len()];
    // Along the rows and then along the columns, each time writing the result
    // on its side, comes to the same as in both directions at once.
    pass(values, &mut turned, width, &kernel);
    pass(&turned, values, height, &kernel);
}

/// The weights from the middle outwards. All of them, counted both ways, add up to one.
fn kernel(radius: f32, deviation: f32) -> Vec<f32> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a few dozen pixels"
    )]
    let reach = radius.ceil().max(0.0) as u16;
    let weight = |d: u16| (-0.5 * (f32::from(d) / deviation).powi(2)).exp();
    let mut weights: Vec<f32> = (0..=reach).map(weight).collect();
    let total = 2.0 * weights.iter().sum::<f32>() - weights[0];
    for w in &mut weights {
        *w /= total;
    }
    weights
}

fn pass(from: &[f32], to: &mut [f32], width: usize, kernel: &[f32]) {
    let height = from.len() / width;
    for (y, row) in from.chunks_exact(width).enumerate() {
        for x in 0..width {
            let mut sum = row[x] * kernel[0];
            for (d, weight) in kernel.iter().enumerate().skip(1) {
                let left = x.checked_sub(d).map_or(0.0, |x| row[x]);
                sum += weight * (left + row.get(x + d).copied().unwrap_or(0.0));
            }
            to[x * height + y] = sum;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dot_casts_a_round_shadow_that_fades_out() {
        const SIDE: usize = 41;
        let mut pixels = vec![0u8; SIDE * SIDE * BYTES_PER_PIXEL];
        for (x, y) in (18..23).flat_map(|x| (18..23).map(move |y| (x, y))) {
            pixels[(y * SIDE + x) * BYTES_PER_PIXEL..][..BYTES_PER_PIXEL].fill(255);
        }
        cast(
            &mut pixels,
            SIDE,
            (SIDE, SIDE),
            Shadow {
                radius: 12.0,
                opacity: 0.5,
            },
        );
        let alpha = |x: usize, y: usize| pixels[(y * SIDE + x) * BYTES_PER_PIXEL + ALPHA];
        assert_eq!(alpha(20, 20), 255);
        assert_eq!([alpha(16, 20), alpha(24, 20), alpha(20, 16)], [alpha(20, 24); 3]);
        assert!(alpha(16, 20) > alpha(13, 20) && alpha(13, 20) > 0);
        assert_eq!(alpha(0, 0), 0);
        // The shadow is black: no pixel outside the dot gained any colour.
        assert_eq!(pixels[(20 * SIDE + 16) * BYTES_PER_PIXEL], 0);
    }

    #[test]
    fn blurring_neither_adds_nor_loses_shade() {
        let mut values = vec![0.0; 41 * 31];
        values[15 * 41 + 20] = 100.0;
        blur(&mut values, 41, 31, 9.0);
        assert!((values.iter().sum::<f32>() - 100.0).abs() < 0.01);
    }
}
