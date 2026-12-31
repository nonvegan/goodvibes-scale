//! The line through the wobble. Water and meals move a weigh-in by a kilo or more, so the chart leads
//! with this and not with the single readings.

const DAY: f64 = 86_400.0;
/// How far apart weigh-ins still influence each other.
const REACH: f64 = 7.0 * DAY;

/// Smoothed value at each point: a local straight-line fit, so it doesn't lag behind a steady change.
/// Points are (seconds, value) and in order.
pub fn trend(pts: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let near = |x: f64| {
        let from = pts.partition_point(|p| p[0] < x - 4.0 * REACH);
        let to = pts.partition_point(|p| p[0] <= x + 4.0 * REACH);
        &pts[from..to]
    };
    pts.iter()
        .map(|&[x, _]| {
            let (mut w, mut wt, mut wy, mut wtt, mut wty) = (0.0, 0.0, 0.0, 0.0, 0.0);
            for &[px, y] in near(x) {
                let t = (px - x) / REACH;
                let k = (-0.5 * t * t).exp();
                w += k;
                wt += k * t;
                wy += k * y;
                wtt += k * t * t;
                wty += k * t * y;
            }
            // The added term pulls the slope to zero when there are too few days to tell one.
            let (mt, my) = (wt / w, wy / w);
            let slope = (wty / w - mt * my) / (wtt / w - mt * mt + 0.05);
            [x, my - slope * mt]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_a_steady_change_and_ignores_the_wobble() {
        let pts: Vec<_> =
            (0..90).map(|d| [d as f64 * DAY, 80.0 - 0.05 * d as f64 + if d % 2 == 0 { 0.6 } else { -0.6 }]).collect();
        for (d, t) in trend(&pts).iter().enumerate() {
            assert!((t[1] - (80.0 - 0.05 * d as f64)).abs() < 0.25, "day {d}: {t:?}");
        }
    }

    #[test]
    fn copes_with_few_or_simultaneous_points() {
        assert!(trend(&[]).is_empty());
        assert_eq!(trend(&[[5.0, 70.0]]), [[5.0, 70.0]]);
        let same = trend(&[[5.0, 70.0], [5.0, 72.0]]);
        assert!(same.iter().all(|p| (p[1] - 71.0).abs() < 1e-9), "{same:?}");
        let apart = trend(&[[0.0, 70.0], [400.0 * DAY, 75.0]]);
        assert!((apart[1][1] - 75.0).abs() < 1e-9, "{apart:?}");
    }
}
