pub fn network_icon_rgba() -> Vec<u8> {
    let mut rgba = Vec::with_capacity(32 * 32 * 4);
    let nodes = [(16.0_f32, 7.0_f32), (7.0, 24.0), (25.0, 24.0)];
    for y in 0..32 {
        for x in 0..32 {
            let (x, y) = (x as f32, y as f32);
            let node = nodes
                .iter()
                .any(|&(nx, ny)| (x - nx).powi(2) + (y - ny).powi(2) <= 16.0);
            let line = [
                (nodes[0], nodes[1]),
                (nodes[0], nodes[2]),
                (nodes[1], nodes[2]),
            ]
            .iter()
            .any(|&((ax, ay), (bx, by))| {
                let t = (((x - ax) * (bx - ax) + (y - ay) * (by - ay))
                    / ((bx - ax).powi(2) + (by - ay).powi(2)))
                .clamp(0.0, 1.0);
                (x - (ax + t * (bx - ax))).powi(2) + (y - (ay + t * (by - ay))).powi(2) <= 2.25
            });
            rgba.extend_from_slice(if node {
                &[111, 226, 255, 255]
            } else if line {
                &[38, 160, 205, 255]
            } else {
                &[20, 42, 64, 255]
            });
        }
    }
    rgba
}