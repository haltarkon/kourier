//! Pixels: the rectangle of every group, the dividers between them, and dragging a divider.

use super::{Axis, GroupId, Layout, Node};

/// A rectangle in pixels.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rect {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Width.
    pub w: f64,
    /// Height.
    pub h: f64,
}

/// The smallest a group may be, in pixels (QML hands the numbers in).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Mins {
    /// Narrowest group.
    pub group_w: f64,
    /// Lowest group.
    pub group_h: f64,
}

/// Names one divider of a tree: the path of child indexes to its split and the index of the part
/// before the divider. Stable for a given tree.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct DividerId {
    /// Child indexes from the root to the split.
    pub path: Vec<u32>,
    /// The index of the part before the divider.
    pub before: u32,
}

/// A zero-thickness line on the edge two parts share.
#[derive(Clone, PartialEq, Debug)]
pub struct Divider {
    /// Its id.
    pub id: DividerId,
    /// The axis of the split it belongs to: `Row` means the line is vertical and the drag is
    /// along x; `Column` means a horizontal line and a drag along y.
    pub axis: Axis,
    /// The line: `w` is 0 for a vertical line, `h` is 0 for a horizontal one.
    pub rect: Rect,
}

/// The result of [`Layout::geometry`].
#[derive(Clone, PartialEq, Debug)]
pub struct Geometry {
    /// The rectangle of every group; they tile the area exactly.
    pub groups: Vec<(GroupId, Rect)>,
    /// The dividers.
    pub dividers: Vec<Divider>,
    /// False when the area cannot hold every group at its minimum (the tiling is then a best
    /// effort, every group scaled down in proportion to its minimum).
    pub fits: bool,
}

impl Geometry {
    /// The rectangle of a group.
    pub fn rect_of(&self, g: GroupId) -> Option<Rect> {
        self.groups.iter().find(|(id, _)| *id == g).map(|(_, r)| *r)
    }
}

/// Internal record of one split: its path and the pixel boundaries of its parts
/// (`parts + 1` values along its axis).
struct SplitInfo {
    path: Vec<u32>,
    bounds: Vec<f64>,
    min_before: Vec<f64>,
}

fn min_extent(node: &Node, along: Axis, mins: Mins) -> f64 {
    match node {
        Node::Leaf(_) => match along {
            Axis::Row => mins.group_w,
            Axis::Column => mins.group_h,
        },
        Node::Split { axis, parts } => {
            let each = parts.iter().map(|(n, _)| min_extent(n, along, mins));
            if *axis == along {
                each.sum()
            } else {
                each.fold(0.0, f64::max)
            }
        }
    }
}

/// Splits `total` among parts by `shares`, none under its minimum. The second value is false
/// when the minimums alone exceed the total.
fn distribute(shares: &[f64], mins: &[f64], total: f64) -> (Vec<f64>, bool) {
    let n = shares.len();
    let sum_min: f64 = mins.iter().sum();
    if sum_min > total + 1e-9 {
        let k = if sum_min > 0.0 { total / sum_min } else { 0.0 };
        return (mins.iter().map(|m| m * k).collect(), false);
    }
    let mut locked = vec![false; n];
    let mut ext = vec![0.0; n];
    loop {
        let locked_min: f64 = (0..n).filter(|i| locked[*i]).map(|i| mins[i]).sum();
        let free_total = total - locked_min;
        let free_share: f64 = (0..n).filter(|i| !locked[*i]).map(|i| shares[i]).sum();
        let free_count = locked.iter().filter(|l| !**l).count();
        let mut changed = false;
        for i in 0..n {
            if locked[i] {
                continue;
            }
            let d = if free_share > 0.0 {
                shares[i] / free_share * free_total
            } else {
                free_total / free_count as f64
            };
            if d < mins[i] - 1e-9 {
                locked[i] = true;
                changed = true;
            } else {
                ext[i] = d;
            }
        }
        if !changed {
            break;
        }
    }
    for i in 0..n {
        if locked[i] {
            ext[i] = mins[i];
        }
    }
    (ext, true)
}

fn tile(
    node: &Node,
    rect: Rect,
    mins: Mins,
    path: &mut Vec<u32>,
    out: &mut Geometry,
    infos: &mut Vec<SplitInfo>,
) {
    let (axis, parts) = match node {
        Node::Leaf(g) => {
            out.groups.push((*g, rect));
            // Rounding may take a pixel from either neighbour.
            if rect.w < mins.group_w - 1.0 || rect.h < mins.group_h - 1.0 {
                out.fits = false;
            }
            return;
        }
        Node::Split { axis, parts } => (*axis, parts),
    };
    let (start, total) = match axis {
        Axis::Row => (rect.x, rect.w),
        Axis::Column => (rect.y, rect.h),
    };
    let end = start + total;
    let shares: Vec<f64> = parts.iter().map(|(_, s)| *s).collect();
    let min_parts: Vec<f64> = parts
        .iter()
        .map(|(n, _)| min_extent(n, axis, mins))
        .collect();
    let (ext, fits) = distribute(&shares, &min_parts, total);
    if !fits {
        out.fits = false;
    }
    let mut bounds = vec![start];
    let mut cum = 0.0;
    for (i, e) in ext.iter().enumerate() {
        cum += e;
        let prev = bounds[i];
        let next = if i + 1 == ext.len() {
            end
        } else {
            (start + cum).round().clamp(prev, end)
        };
        bounds.push(next);
    }
    for (i, (child, _)) in parts.iter().enumerate() {
        let (a, b) = (bounds[i], bounds[i + 1]);
        let r = match axis {
            Axis::Row => Rect {
                x: a,
                w: b - a,
                ..rect
            },
            Axis::Column => Rect {
                y: a,
                h: b - a,
                ..rect
            },
        };
        path.push(i as u32);
        tile(child, r, mins, path, out, infos);
        path.pop();
        if i + 1 < parts.len() {
            let rect = match axis {
                Axis::Row => Rect {
                    x: b,
                    w: 0.0,
                    ..rect
                },
                Axis::Column => Rect {
                    y: b,
                    h: 0.0,
                    ..rect
                },
            };
            out.dividers.push(Divider {
                id: DividerId {
                    path: path.clone(),
                    before: i as u32,
                },
                axis,
                rect,
            });
        }
    }
    infos.push(SplitInfo {
        path: path.clone(),
        bounds,
        min_before: min_parts,
    });
}

impl Layout {
    fn tiled(&self, area: Rect, mins: Mins) -> (Geometry, Vec<SplitInfo>) {
        let mut out = Geometry {
            groups: Vec::new(),
            dividers: Vec::new(),
            fits: true,
        };
        let mut infos = Vec::new();
        tile(
            &self.root,
            area,
            mins,
            &mut Vec::new(),
            &mut out,
            &mut infos,
        );
        (out, infos)
    }

    /// The rectangle of every group (whole pixels, neighbours share an edge, together exactly
    /// the area), the dividers and whether every group holds its minimum. A share that would put
    /// a group under its minimum is clamped where the area allows.
    pub fn geometry(&self, area: Rect, mins: Mins) -> Geometry {
        self.tiled(area, mins).0
    }

    /// Sets the divider so the part before it gets `share_of_first` of the two parts' shares
    /// together (clamped to 1%..99%). Nothing happens for a divider that does not exist.
    pub fn resize(&mut self, divider: &DividerId, share_of_first: f64) {
        let Some(parts) = self.root.split_at_mut(&divider.path) else {
            return;
        };
        let i = divider.before as usize;
        if i + 1 >= parts.len() || !share_of_first.is_finite() {
            return;
        }
        let pair = parts[i].1 + parts[i + 1].1;
        let first = (pair * share_of_first.clamp(0.01, 0.99)).clamp(pair * 0.01, pair * 0.99);
        parts[i].1 = first;
        parts[i + 1].1 = pair - first;
    }

    /// Drags a divider to `pos_px` (x for a row split, y for a column split) in the geometry of
    /// `area`: neither side drops under its minimum when the two parts' span allows.
    pub fn drag_divider(&mut self, divider: &DividerId, pos_px: f64, area: Rect, mins: Mins) {
        let (_, infos) = self.tiled(area, mins);
        let Some(info) = infos.iter().find(|s| s.path == divider.path) else {
            return;
        };
        let i = divider.before as usize;
        if i + 2 >= info.bounds.len() || !pos_px.is_finite() {
            return;
        }
        let (a, b) = (info.bounds[i], info.bounds[i + 2]);
        if b - a <= 0.0 {
            return;
        }
        let lo = a + info.min_before[i];
        let hi = b - info.min_before[i + 1];
        let pos = if lo <= hi {
            pos_px.clamp(lo, hi)
        } else {
            pos_px.clamp(a, b)
        };
        self.resize(divider, (pos - a) / (b - a));
    }
}
