//! Ruled-table detection. Directional contrast plus closing of short gaps
//! extracts lines without eroding one-pixel rules on high-DPI captures.

use super::{is_oversized_detection, spread, Candidate};
use crate::{geometry::Rect, MAX_PIXELS};
use image::{DynamicImage, GrayImage};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, Copy)]
struct Rule {
    position: i32,
    start: i32,
    end: i32,
    last: i32,
}

const RESULT_LIMIT: usize = 384;

/// Same weighting as Qt's qGray, so thresholds behave identically on faint rules.
fn to_gray(image: &DynamicImage) -> GrayImage {
    let rgb = image.to_rgb8();
    GrayImage::from_fn(rgb.width(), rgb.height(), |x, y| {
        let [r, g, b] = rgb.get_pixel(x, y).0;
        image::Luma([((r as u32 * 11 + g as u32 * 16 + b as u32 * 5) / 32) as u8])
    })
}

fn rules(gray: &GrayImage, horizontal: bool) -> Vec<Rule> {
    let (gw, gh) = (gray.width() as i32, gray.height() as i32);
    let (across, lanes) = if horizontal { (gw, gh) } else { (gh, gw) };
    let minimum = if horizontal { 24 } else { 14 };
    let raw = gray.as_raw();
    let pixel = |lane: i32, at: i32| -> i32 {
        let (x, y) = if horizontal { (at, lane) } else { (lane, at) };
        raw[(y * gw + x) as usize] as i32
    };
    let mut found: Vec<Rule> = Vec::new();
    let mut previous: Vec<usize> = Vec::new();
    for lane in 0..lanes {
        let mut current = Vec::new();
        let (mut begin, mut end, mut count) = (-1i32, -1i32, 0i32);
        let mut finish = |begin: &mut i32, end: &mut i32, count: &mut i32, current: &mut Vec<usize>| {
            if *begin >= 0 && *end - *begin + 1 >= minimum && *count * 10 >= (*end - *begin + 1) * 8 {
                let matched = previous.iter().copied().find(|&i| {
                    let r = found[i];
                    lane - r.position <= 6 && (*begin - r.start).abs() <= 6 && (*end - r.end).abs() <= 6
                });
                let index = match matched {
                    Some(i) => {
                        let r = &mut found[i];
                        r.start = r.start.min(*begin);
                        r.end = r.end.max(*end);
                        r.last = lane;
                        Some(i)
                    }
                    None if found.len() < 2048 => {
                        found.push(Rule { position: lane, start: *begin, end: *end, last: lane });
                        Some(found.len() - 1)
                    }
                    None => None,
                };
                if let Some(i) = index {
                    current.push(i);
                }
            }
            *begin = -1;
            *end = -1;
            *count = 0;
        };
        for at in 0..across {
            let center = pixel(lane, at);
            let ink = [1, 3, 5].iter().any(|&radius| {
                if lane < radius || lane + radius >= lanes {
                    return false;
                }
                let a = pixel(lane - radius, at) - center;
                let b = pixel(lane + radius, at) - center;
                (a >= 4 && b >= 4) || (a <= -4 && b <= -4)
            });
            if ink {
                if begin < 0 {
                    begin = at;
                }
                end = at;
                count += 1;
            } else if begin >= 0 && at - end > 3 {
                finish(&mut begin, &mut end, &mut count, &mut current);
            }
        }
        finish(&mut begin, &mut end, &mut count, &mut current);
        previous = current;
    }
    for r in &mut found {
        r.position = (r.position + r.last) / 2;
    }
    found
}

struct UnionFind(Vec<usize>);

impl UnionFind {
    fn new(n: usize) -> Self {
        Self((0..n).collect())
    }
    fn root(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }
    fn join(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.root(a), self.root(b));
        self.0[ra] = rb;
    }
}

fn axes(lines: &[Rule]) -> Vec<i32> {
    let mut values: Vec<i32> = lines.iter().map(|l| l.position).collect();
    values.sort_unstable();
    let mut unique: Vec<i32> = Vec::new();
    for v in values {
        if unique.last().map_or(true, |&u| v - u > 3) {
            unique.push(v);
        }
    }
    unique
}

/// Whether collinear segments near `axis` span start..end (allowing small breaks
/// at intersections).
fn covered(lines: &[Rule], axis: i32, start: i32, end: i32) -> bool {
    let mut matches: Vec<Rule> = lines.iter().copied().filter(|l| (l.position - axis).abs() <= 3).collect();
    matches.sort_by_key(|l| l.start);
    let mut reach = start;
    for l in matches {
        if l.start > reach + 4 {
            break;
        }
        if l.end >= reach {
            reach = l.end;
        }
    }
    reach >= end - 4
}

/// Detects ruled tables and framed boxes: outer frame, rows, columns and cells.
pub fn detect_table_blocks(original: &DynamicImage) -> Vec<Candidate> {
    let (ow, oh) = (original.width(), original.height());
    if ow == 0 || oh == 0 || ow as i64 * oh as i64 > MAX_PIXELS {
        return Vec::new();
    }
    let gray = to_gray(original);
    let horizontal = rules(&gray, true);
    let vertical = rules(&gray, false);
    let nh = horizontal.len();
    let mut lines = UnionFind::new(nh + vertical.len());
    for (hi, a) in horizontal.iter().enumerate() {
        for (vi, b) in vertical.iter().enumerate() {
            if b.position >= a.start - 4
                && b.position <= a.end + 4
                && a.position >= b.start - 4
                && a.position <= b.end + 4
            {
                lines.join(hi, nh + vi);
            }
        }
    }
    #[derive(Default)]
    struct Grid {
        horizontal: Vec<Rule>,
        vertical: Vec<Rule>,
    }
    let mut grids: BTreeMap<usize, Grid> = BTreeMap::new();
    for (i, r) in horizontal.iter().enumerate() {
        grids.entry(lines.root(i)).or_default().horizontal.push(*r);
    }
    for (i, r) in vertical.iter().enumerate() {
        grids.entry(lines.root(nh + i)).or_default().vertical.push(*r);
    }

    let image_rect = Rect::new(0, 0, ow as i32, oh as i32);
    let (mut containers, mut cells) = (Vec::new(), Vec::new());
    let mut seen: HashSet<Rect> = HashSet::new();
    let mut add = |rect: Rect, kind: &str, label: &str, cell: bool| {
        let rect = rect.intersect(&image_rect);
        if rect.w < 12 || rect.h < 10 || is_oversized_detection(rect, ow, oh) || !seen.insert(rect) {
            return;
        }
        let c = Candidate::vision(rect, format!("table-{kind}"), label);
        if cell {
            cells.push(c)
        } else {
            containers.push(c)
        }
    };

    for grid in grids.values() {
        let (xs, ys) = (axes(&grid.vertical), axes(&grid.horizontal));
        let (columns, rows) = (xs.len() as i32 - 1, ys.len() as i32 - 1);
        if columns < 1 || rows < 1 || columns > 128 || rows > 128 || columns * rows > 4096 {
            continue;
        }
        let (cu, ru) = (columns as usize, rows as usize);
        let mut h_edges = vec![false; (ru + 1) * cu];
        let mut v_edges = vec![false; ru * (cu + 1)];
        for y in 0..=ru {
            for x in 0..cu {
                h_edges[y * cu + x] = covered(&grid.horizontal, ys[y], xs[x], xs[x + 1]);
            }
        }
        for y in 0..ru {
            for x in 0..=cu {
                v_edges[y * (cu + 1) + x] = covered(&grid.vertical, xs[x], ys[y], ys[y + 1]);
            }
        }
        let closed = |l: usize, t: usize, r: usize, b: usize| {
            (l..r).all(|x| h_edges[t * cu + x] && h_edges[b * cu + x])
                && (t..b).all(|y| v_edges[y * (cu + 1) + l] && v_edges[y * (cu + 1) + r])
        };
        let rect = |l: usize, t: usize, r: usize, b: usize| Rect::new(xs[l], ys[t], xs[r] - xs[l], ys[b] - ys[t]);

        let mut faces = UnionFind::new(cu * ru);
        for y in 0..ru {
            for x in 0..cu {
                let i = y * cu + x;
                if x + 1 < cu && !v_edges[y * (cu + 1) + x + 1] {
                    faces.join(i, i + 1);
                }
                if y + 1 < ru && !h_edges[(y + 1) * cu + x] {
                    faces.join(i, i + cu);
                }
            }
        }
        let mut bounds: BTreeMap<usize, (Rect, i64)> = BTreeMap::new();
        for y in 0..ru {
            for x in 0..cu {
                let id = faces.root(y * cu + x);
                let e = bounds.entry(id).or_insert((Rect::default(), 0));
                e.0 = e.0.union(&Rect::new(x as i32, y as i32, 1, 1));
                e.1 += 1;
            }
        }
        let valid: Vec<Rect> = bounds
            .values()
            .filter(|(b, n)| {
                *n == b.area()
                    && closed(b.x as usize, b.y as usize, b.right() as usize, b.bottom() as usize)
            })
            .map(|(b, _)| rect(b.x as usize, b.y as usize, b.right() as usize, b.bottom() as usize))
            .collect();
        if valid.is_empty() {
            continue;
        }
        let table = valid.len() > 1;
        if closed(0, 0, cu, ru) {
            if table {
                add(rect(0, 0, cu, ru), "outer", "Whole table", false);
            } else {
                add(rect(0, 0, cu, ru), "frame", "Framed region", false);
            }
        }
        if table {
            for y in 0..ru {
                if closed(0, y, cu, y + 1) {
                    add(rect(0, y, cu, y + 1), "row", "Table row", false);
                }
            }
            for x in 0..cu {
                if closed(x, 0, x + 1, ru) {
                    add(rect(x, 0, x + 1, ru), "column", "Table column", false);
                }
            }
            for b in valid {
                add(b, "cell", "Table cell", true);
            }
        }
    }

    // Keep complete table/row/column ranges before sampling dense cell sets.
    let mut result = spread(&containers, RESULT_LIMIT);
    let rest = RESULT_LIMIT - result.len();
    result.extend(spread(&cells, rest));
    result
}
