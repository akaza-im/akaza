//! 値を 2^bits 個の代表値に丸める

/// 1 次元の k-means で代表値を決め、代表値の表と、各値に対応する番号を返す。乱数は使わない。
pub fn quantize(values: &[f32], bits: u32) -> (Vec<f32>, Vec<u8>) {
    assert!((1..=8).contains(&bits));
    let centers = centers(values, 1 << bits);
    let codes = values.iter().map(|&v| nearest(&centers, v)).collect();
    (centers, codes)
}

fn nearest(centers: &[f32], v: f32) -> u8 {
    let i = centers.partition_point(|&c| c < v);
    if i == 0 {
        0
    } else if i == centers.len() || v - centers[i - 1] <= centers[i] - v {
        (i - 1) as u8
    } else {
        i as u8
    }
}

fn centers(values: &[f32], k: usize) -> Vec<f32> {
    // 値ごとの個数。昇順
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    let mut hist: Vec<(f32, f64)> = Vec::new();
    for v in sorted {
        match hist.last_mut() {
            Some(last) if last.0 == v => last.1 += 1.0,
            _ => hist.push((v, 1.0)),
        }
    }
    if hist.len() <= k {
        return hist.into_iter().map(|(v, _)| v).collect();
    }

    // 初期値は個数の平方根で均等に分ける。個数そのもので分けるより、珍しい値にも代表値が割り当たる
    let total: f64 = hist.iter().map(|h| h.1.sqrt()).sum();
    let mut centers = Vec::with_capacity(k);
    let mut acc = 0.0;
    for &(v, n) in &hist {
        acc += n.sqrt();
        while centers.len() < k && acc >= (centers.len() as f64 + 0.5) * total / k as f64 {
            centers.push(v);
        }
    }
    centers.resize(k, hist.last().unwrap().0);

    for _ in 0..60 {
        let mut sums = vec![(0f64, 0f64); k];
        let mut j = 0;
        for &(v, n) in &hist {
            while j + 1 < k && (centers[j + 1] - v).abs() <= (centers[j] - v).abs() {
                j += 1;
            }
            sums[j].0 += v as f64 * n;
            sums[j].1 += n;
        }
        for (c, (sum, n)) in centers.iter_mut().zip(sums) {
            if n > 0.0 {
                *c = (sum / n) as f32;
            }
        }
        centers.sort_by(f32::total_cmp);
    }
    centers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_values_when_few() {
        let v = [-1.5, -0.25, -1.5, -3.0];
        let (table, codes) = quantize(&v, 2);
        let back: Vec<f32> = codes.iter().map(|&c| table[c as usize]).collect();
        assert_eq!(back, v);
    }

    #[test]
    fn rounds_to_nearest_center() {
        let v: Vec<f32> = (0..1000).map(|i| -(i as f32) / 100.0).collect();
        let (table, codes) = quantize(&v, 4);
        assert_eq!(table.len(), 16);
        for (&x, &c) in v.iter().zip(&codes) {
            let err = (table[c as usize] - x).abs();
            assert!(table.iter().all(|t| err <= (t - x).abs() + 1e-6));
            assert!(err < 0.7);
        }
    }

    #[test]
    fn empty() {
        assert_eq!(quantize(&[], 3), (vec![], vec![]));
    }
}
