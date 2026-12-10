pub fn build_mirrored_spectrum(
    track_key: &str,
    phase: u32,
    width: usize,
    height: usize,
    unicode: bool,
) -> Vec<String> {
    let half_height = (height / 2).max(1);
    let bar_count = width.div_ceil(2).max(1);
    let glyph = if unicode { "▮" } else { "|" };
    let amplitudes = amplitudes(track_key, phase, bar_count, half_height);
    (0..half_height * 2)
        .map(|row_index| {
            let distance = if row_index < half_height {
                half_height - row_index
            } else {
                row_index - half_height + 1
            };
            let mut row = String::new();
            for (index, amplitude) in amplitudes.iter().enumerate() {
                if index > 0 {
                    row.push(' ');
                }
                row.push_str(if *amplitude >= distance { glyph } else { " " });
            }
            let mut chars: Vec<char> = row.chars().collect();
            chars.resize(width, ' ');
            chars.truncate(width);
            chars.into_iter().collect()
        })
        .collect()
}

fn amplitudes(track_key: &str, phase: u32, bar_count: usize, half_height: usize) -> Vec<usize> {
    let seed = hash_track_key(track_key);
    let seed_a = (seed % 31) as f64 * 0.17;
    let seed_b = (seed % 17) as f64 * 0.23;
    let phase = f64::from(phase);
    (0..bar_count)
        .map(|index| {
            let position = if bar_count <= 1 {
                0.0
            } else {
                index as f64 / (bar_count - 1) as f64
            };
            let primary = (f64::sin(index as f64 * 0.83 + phase * 0.91 + seed_a) + 1.0) / 2.0;
            let harmonic = (f64::sin(index as f64 * 1.57 - phase * 1.19 + seed_b) + 1.0) / 2.0;
            let pulse = (f64::sin(phase * 0.61 + position * 5.4 + seed_a) + 1.0) / 2.0;
            let envelope = 0.58 + 0.42 * f64::sin(std::f64::consts::PI * position.max(0.08));
            let signal = (primary * 0.5 + harmonic * 0.32 + pulse * 0.18) * envelope;
            let minimum = usize::from(half_height != 1);
            half_height.min((signal * half_height as f64).round().max(minimum as f64) as usize)
        })
        .collect()
}

fn hash_track_key(value: &str) -> u32 {
    let mut hash: u32 = 2_166_136_261;
    for character in value.chars() {
        hash ^= u32::from(character);
        hash = hash.wrapping_mul(16_777_619);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spectrum_is_mirrored_and_stable_for_a_track() {
        let rows = build_mirrored_spectrum("track:one", 0, 11, 4, false);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0], rows[3]);
        assert!(rows[0].chars().count() <= 11);
    }
}
