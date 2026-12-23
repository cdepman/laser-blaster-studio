//! Import a 3D model (STL or OBJ) of a turned object and recover its outline.

use crate::{profile::Profile, Result};
use std::collections::HashMap;
use std::path::Path;

type V3 = [f64; 3];

pub fn load(path: &Path) -> Result<Vec<[V3; 3]>> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let tris = match ext.as_str() {
        "stl" => parse_stl(&bytes)?,
        "obj" => parse_obj(std::str::from_utf8(&bytes)?)?,
        "step" | "stp" => return Err("STEP is not supported yet; export the model as STL or OBJ".into()),
        _ => return Err(format!("unknown model type '.{ext}'; use STL or OBJ").into()),
    };
    if tris.is_empty() {
        return Err("the model has no triangles".into());
    }
    if tris.iter().flatten().flatten().any(|c| !c.is_finite()) {
        return Err("the model has invalid coordinates".into());
    }
    Ok(tris)
}

pub fn parse_stl(b: &[u8]) -> Result<Vec<[V3; 3]>> {
    if b.len() >= 84 {
        let n = u32::from_le_bytes(b[80..84].try_into()?) as usize;
        if n.checked_mul(50).and_then(|k| k.checked_add(84)) == Some(b.len()) {
            let f = |o: usize| f32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) as f64;
            return Ok((0..n)
                .map(|i| {
                    let base = 84 + i * 50 + 12;
                    std::array::from_fn(|v| std::array::from_fn(|c| f(base + v * 12 + c * 4)))
                })
                .collect());
        }
    }
    let text = std::str::from_utf8(b).map_err(|_| "not a valid STL file")?;
    let mut verts: Vec<V3> = vec![];
    for line in text.lines() {
        if let Some(("vertex", rest)) = line.trim().split_once(char::is_whitespace) {
            verts.push(parse_v3(rest)?);
        }
    }
    if verts.len() % 3 != 0 {
        return Err("the STL file is cut off part-way through a triangle".into());
    }
    Ok(verts.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect())
}

pub fn parse_obj(text: &str) -> Result<Vec<[V3; 3]>> {
    let (mut verts, mut tris): (Vec<V3>, Vec<[V3; 3]>) = (vec![], vec![]);
    for line in text.lines() {
        let Some((kind, rest)) = line.trim().split_once(char::is_whitespace) else { continue };
        if kind == "v" {
            verts.push(parse_v3(rest)?);
        } else if kind == "f" {
            let mut face = vec![];
            for t in rest.split_whitespace() {
                let i: i64 = t.split('/').next().unwrap_or("").parse()?;
                let k = if i > 0 { i - 1 } else { verts.len() as i64 + i };
                let v = usize::try_from(k).ok().and_then(|k| verts.get(k));
                face.push(*v.ok_or("a face points at a missing vertex")?);
            }
            for k in 2..face.len() {
                tris.push([face[0], face[k - 1], face[k]]);
            }
        }
    }
    Ok(tris)
}

fn parse_v3(s: &str) -> Result<V3> {
    let mut it = s.split_whitespace().map(str::parse::<f64>);
    let mut next = || -> Result<f64> { Ok(it.next().ok_or("a vertex needs three numbers")??) };
    Ok([next()?, next()?, next()?])
}

#[derive(Debug)]
pub struct Import {
    pub profile: Profile,
    /// How far the model is from perfectly round, in mm of radius.
    pub out_of_round: f64,
}

/// Find the long axis, stand the model on its head end, and trace its outer outline.
/// `scale` converts model units to mm.
pub fn to_profile(name: &str, tris: &[[V3; 3]], scale: f64) -> Result<Import> {
    if !(scale > 0.0 && scale.is_finite()) {
        return Err("the model scale must be greater than zero".into());
    }
    let (centre, axis) = long_axis(tris);
    let u = normalise(cross(axis, if axis[0].abs() < 0.8 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] }));
    let v = cross(axis, u);
    let mut local: Vec<[V3; 3]> = tris
        .iter()
        .map(|t| t.map(|p| {
            let d = sub(p, centre);
            [dot(d, u) * scale, dot(d, v) * scale, dot(d, axis) * scale]
        }))
        .collect();
    let zs = || local.iter().flatten().map(|p| p[2]);
    let (lo, hi) = (zs().fold(f64::MAX, f64::min), zs().fold(f64::MIN, f64::max));
    let len = hi - lo;
    if !(1.0..=1000.0).contains(&len) {
        return Err(format!("the model is {len:.3} mm long; check its units and --scale").into());
    }

    // The head is the wider end.
    let near = |end: f64| {
        local.iter().flatten().filter(|p| (p[2] - end).abs() < len * 0.05).map(|p| p[0].hypot(p[1])).fold(0.0, f64::max)
    };
    let flip = near(hi) > near(lo);
    for p in local.iter_mut().flatten() {
        p[2] = if flip { hi - p[2] } else { p[2] - lo };
    }

    // Slice every 0.1 mm, plus just inside each ring of vertices so corners stay sharp.
    let mut cuts: Vec<f64> = (0..=(len / 0.1) as usize).map(|i| i as f64 * 0.1).collect();
    let mut rings: HashMap<i64, usize> = HashMap::new();
    for p in local.iter().flatten() {
        *rings.entry((p[2] * 1000.0).round() as i64).or_default() += 1;
    }
    if rings.len() < 2000 {
        for k in rings.keys() {
            let z = *k as f64 / 1000.0;
            cuts.extend([z - 0.002, z + 0.002]);
        }
    }
    cuts.retain(|z| *z > 0.0015 && *z < len - 0.0015);
    cuts.sort_by(f64::total_cmp);
    cuts.dedup_by(|a, b| (*a - *b).abs() < 1e-6);

    const SECTORS: usize = 24;
    let (mut raw, mut out_of_round) = (Vec::with_capacity(cuts.len()), 0f64);
    let mut order: Vec<(f64, f64, usize)> = local
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let z = t.map(|p| p[2]);
            (z[0].min(z[1]).min(z[2]), z[0].max(z[1]).max(z[2]), i)
        })
        .collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut next, mut active): (usize, Vec<usize>) = (0, vec![]);
    for z in cuts {
        while next < order.len() && order[next].0 <= z {
            active.push(next);
            next += 1;
        }
        active.retain(|&k| order[k].1 >= z);
        let mut sector = [0f64; SECTORS];
        for &k in &active {
            let t = &local[order[k].2];
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                if (a[2] - z) * (b[2] - z) < 0.0 {
                    let f = (z - a[2]) / (b[2] - a[2]);
                    let (x, y) = (a[0] + f * (b[0] - a[0]), a[1] + f * (b[1] - a[1]));
                    let s = ((y.atan2(x) / std::f64::consts::TAU).rem_euclid(1.0) * SECTORS as f64) as usize % SECTORS;
                    sector[s] = sector[s].max(x.hypot(y));
                }
            }
        }
        let max = sector.iter().copied().fold(0.0, f64::max);
        if max > 0.0 {
            let filled = sector.iter().copied().filter(|r| *r > 0.0);
            out_of_round = out_of_round.max(max - filled.fold(f64::MAX, f64::min));
            raw.push((z, max));
        }
    }
    if raw.len() < 2 {
        return Err("could not trace an outline from this model".into());
    }
    raw[0].0 = 0.0;
    let last = raw.len() - 1;
    raw[last].0 = len;
    Ok(Import { profile: Profile::new(name, simplify(&raw, 0.004))?, out_of_round })
}

/// Area-weighted centre and direction of greatest spread.
fn long_axis(tris: &[[V3; 3]]) -> (V3, V3) {
    let area = |t: &[V3; 3]| dot(cross(sub(t[1], t[0]), sub(t[2], t[0])), cross(sub(t[1], t[0]), sub(t[2], t[0]))).sqrt() / 2.0;
    let mid = |t: &[V3; 3]| -> V3 { std::array::from_fn(|i| (t[0][i] + t[1][i] + t[2][i]) / 3.0) };
    let total: f64 = tris.iter().map(area).sum::<f64>().max(1e-12);
    let c: V3 = std::array::from_fn(|i| tris.iter().map(|t| area(t) * mid(t)[i]).sum::<f64>() / total);
    let mut m = [[0.0; 3]; 3];
    for t in tris {
        // Exact second moment of a triangle about c.
        let (a, d) = (area(t), t.map(|p| sub(p, c)));
        let s: V3 = std::array::from_fn(|i| d[0][i] + d[1][i] + d[2][i]);
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += a / 12.0 * (d.iter().map(|p| p[i] * p[j]).sum::<f64>() + s[i] * s[j]);
            }
        }
    }
    let mut v = normalise([0.577, 0.578, 0.576]);
    for _ in 0..500 {
        v = normalise(std::array::from_fn(|i| dot(m[i], v)));
    }
    (c, v)
}

/// Ramer-Douglas-Peucker on an outline.
fn simplify(p: &[(f64, f64)], tol: f64) -> Vec<(f64, f64)> {
    let mut keep = vec![false; p.len()];
    keep[0] = true;
    keep[p.len() - 1] = true;
    let mut stack = vec![(0, p.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        let (dx, dy) = (p[b].0 - p[a].0, p[b].1 - p[a].1);
        let l = dx.hypot(dy).max(1e-12);
        let far = (a + 1..b)
            .map(|i| (((p[i].0 - p[a].0) * dy - (p[i].1 - p[a].1) * dx).abs() / l, i))
            .max_by(|x, y| x.0.total_cmp(&y.0));
        if let Some((d, i)) = far {
            if d > tol {
                keep[i] = true;
                stack.extend([(a, i), (i, b)]);
            }
        }
    }
    p.iter().zip(keep).filter(|(_, k)| *k).map(|(q, _)| *q).collect()
}

fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn normalise(a: V3) -> V3 {
    let l = dot(a, a).sqrt().max(1e-30);
    a.map(|c| c / l)
}
