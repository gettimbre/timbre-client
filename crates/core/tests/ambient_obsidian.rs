use timbre_client_core::{AMBIENT_HEIGHT, AMBIENT_WIDTH, AmbientField};
use timbre_client_kernel::ThemeMode;

fn block_mean(rgba: &[u8], col0: usize, row0: usize, side: usize) -> [f32; 3] {
    let mut sum = [0.0f32; 3];
    let mut n = 0.0f32;
    for row in row0..row0 + side {
        for col in col0..col0 + side {
            let at = (row * AMBIENT_WIDTH + col) * 4;
            if let Some(px) = rgba.get(at..at + 3) {
                for (acc, &ch) in sum.iter_mut().zip(px) {
                    *acc += f32::from(ch);
                }
                n += 1.0;
            }
        }
    }
    sum.map(|v| v / n.max(1.0))
}

#[test]
fn mono_shell_glows_cool_top_left_and_sinks_to_obsidian_bottom_right() {
    let mut field = AmbientField::new();
    let rgba = field.render_rgba(ThemeMode::Mono, None, 0.0, 0.0).to_vec();
    let side = 20;
    let top_left = block_mean(&rgba, 24, 8, side);
    let bottom_right = block_mean(&rgba, AMBIENT_WIDTH - side, AMBIENT_HEIGHT - side, side);
    let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];

    assert!(
        luma(top_left) > luma(bottom_right) + 18.0,
        "top-left {top_left:?} must be clearly lighter than bottom-right {bottom_right:?}"
    );
    assert!(
        top_left[2] > top_left[0] + 8.0,
        "top-left light must read cool/violet: {top_left:?}"
    );
    assert!(
        luma(bottom_right) < 16.0,
        "bottom-right must stay deep: {bottom_right:?}"
    );
    assert!(
        luma(top_left) < 70.0,
        "glow must stay tasteful: {top_left:?}"
    );
}
